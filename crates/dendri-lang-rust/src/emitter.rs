//! Canonical lossless Wave 3 Rust Dendri HAL emitter (`docs/lbc/rust.md`).
//!
//! Guarantees:
//! - Emits 100% `#![forbid(unsafe_code)]`, Edition 2024, `-D warnings`-clean Rust!
//! - Zero banned machine magic comments (`ADR-020`).
//! - Never emits `ASL_ANALOG_FULL_SCALE` (`M = 10^9`); cross-board conversions emit via
//!   [`dendri_frontend_core::ReducedRationalPlan::emit_rust`].
//! - Full `ADR-027` comment conservation (`C1–C5`), nested `/* ... */`, `///`, `//!`, and
//!   cross-language `Foreign` export gating (`ERR_FOREIGN_EXPORT_BLOCKED` / `--allow-foreign`).

use crate::board_pins::{
    default_adc_codec_id, default_pwm_codec_id, port_to_pin_id_variant, resolve_codec,
};
use dendri_ast::{
    AccessModifier, BinaryOp, CallArg, CasePattern, Comment, CommentAnchor,
    CommentPlacement as AstCommentPlacement, DataDecl, Expr, ExprKind, FbKind, ForeignFidelity,
    HardwareBinding, HardwareKind, InterruptEdge, LValue, Literal, NodeId, ObKind, ParamDecl,
    ParamDirection, Pou, PouBody, PouKind, PullMode, ScalarType, Stmt, StmtKind, StorageScope,
    TypeDecl, TypeRef, UnaryOp,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, CommentPlacement, ForeignExportDecision, ForeignLevel,
    ForeignSite, LanguageId, ReducedRationalPlan, check_foreign_export,
    check_program_foreign_export, relocate_inner_comments, render_comment_for_language,
    restore_eol,
};
use dendri_span::{Diagnostic, ErrorCode, Span};
use std::collections::{BTreeMap, BTreeSet};

/// Emits canonical zero-`unsafe` Edition 2024 Rust source text + non-fatal diagnostics.
pub(crate) fn emit_rust(
    bundle: &BoardProgramBundle,
    ctx: &BoardContext,
) -> Result<(String, Vec<Diagnostic>), Vec<Diagnostic>> {
    dendri_frontend_core::check_template_export(&bundle.program, LanguageId::Rust, ctx)?;
    check_program_foreign_export(&bundle.program, LanguageId::Rust, ctx)?;

    let mut projected =
        dendri_lang_sfc::lower_charts_for_text_export(bundle, ctx, LanguageId::Rust)?.into_owned();
    for (original, lowered) in bundle.program.pous.iter().zip(projected.program.pous.iter_mut()) {
        if matches!(original.body, PouBody::Chart(_)) {
            let state = lowered.locals.split_off(original.locals.len());
            projected.program.data.extend(state);
        }
    }

    let (projected_comments, mut diags) =
        relocate_inner_comments(&projected.comments, LanguageId::Rust, Some(&ctx.board_id));

    let mut emitter = RustEmitter::new(&projected, projected_comments, ctx);
    let raw = emitter.emit_program()?;
    diags.extend(emitter.diagnostics);

    let final_code = restore_eol(&raw, projected.presentation.eol_style);
    Ok((final_code, diags))
}

struct RustEmitter<'a> {
    bundle: &'a BoardProgramBundle,
    ctx: &'a BoardContext,
    diagnostics: Vec<Diagnostic>,
    leading_by_node: BTreeMap<NodeId, Vec<Comment>>,
    trailing_by_node: BTreeMap<NodeId, Vec<Comment>>,
    board_headers: Vec<Comment>,
    board_footers: Vec<Comment>,
    program_fields: BTreeSet<String>,
    hw_labels: BTreeSet<String>,
    hw_kinds: BTreeMap<String, HardwareKind>,
    extends_map: BTreeMap<String, String>,
    fc_params: BTreeMap<String, Vec<ParamDecl>>,
    fb_param_names: BTreeMap<String, Vec<String>>,
    fb_method_params: BTreeMap<(String, String), Vec<ParamDecl>>,
    fb_const_owners: BTreeMap<(String, String), String>,
    fb_field_types: BTreeMap<(String, String), String>,
    global_types: BTreeMap<String, TypeRef>,
    /// `Some(fb_name)` when emitting inside an FB `impl`; `None` when emitting inside `impl Program` or top-level FC.
    in_fb_owner: Option<String>,
    /// `true` when emitting inside `impl Program` (globals/hardware prefixed with `self.`).
    in_program_impl: bool,
    /// Local variable & parameter names shadowing `self.` fields inside the active function.
    active_locals: BTreeSet<String>,
    /// `IN_OUT`/`OUT` parameter names currently passed by `&mut T`.
    active_inout_params: BTreeSet<String>,
}

impl<'a> RustEmitter<'a> {
    fn new(bundle: &'a BoardProgramBundle, comments: Vec<Comment>, ctx: &'a BoardContext) -> Self {
        let mut leading_by_node: BTreeMap<NodeId, Vec<Comment>> = BTreeMap::new();
        let mut trailing_by_node: BTreeMap<NodeId, Vec<Comment>> = BTreeMap::new();
        let mut board_headers = Vec::new();
        let mut board_footers = Vec::new();

        for c in comments {
            match (&c.anchor, c.placement) {
                (CommentAnchor::Node { id }, AstCommentPlacement::Trailing) => {
                    trailing_by_node.entry(id.clone()).or_default().push(c);
                }
                (CommentAnchor::Node { id }, _) => {
                    leading_by_node.entry(id.clone()).or_default().push(c);
                }
                (_, AstCommentPlacement::Header) => board_headers.push(c),
                _ => board_footers.push(c),
            }
        }

        let mut program_fields = BTreeSet::new();
        for hw in &bundle.program.hardware {
            program_fields.insert(hw.label.clone());
        }
        for d in &bundle.program.data {
            if d.scope != StorageScope::Const {
                program_fields.insert(d.name.clone());
            }
        }
        let hw_labels: BTreeSet<String> = bundle
            .program
            .hardware
            .iter()
            .map(|h| h.label.clone())
            .collect();
        let hw_kinds: BTreeMap<String, HardwareKind> = bundle
            .program
            .hardware
            .iter()
            .map(|h| (h.label.clone(), h.kind))
            .collect();

        let mut extends_map: BTreeMap<String, String> = BTreeMap::new();
        for td in bundle
            .program
            .types
            .iter()
            .chain(bundle.program.modules.iter().flat_map(|m| m.types.iter()))
        {
            if let TypeDecl::Extends {
                fb_name, base_fb, ..
            } = td
            {
                extends_map.insert(fb_name.clone(), base_fb.clone());
            }
        }
        for sib in &ctx.sibling_modules {
            for (fb_name, base_fb) in &sib.fb_extends {
                extends_map
                    .entry(fb_name.clone())
                    .or_insert_with(|| base_fb.clone());
            }
        }
        let mut fc_params: BTreeMap<String, Vec<ParamDecl>> = BTreeMap::new();
        let mut fb_param_names: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut fb_method_params: BTreeMap<(String, String), Vec<ParamDecl>> = BTreeMap::new();
        let mut fb_const_owners: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut fb_field_types: BTreeMap<(String, String), String> = BTreeMap::new();
        for pou in bundle
            .program
            .pous
            .iter()
            .chain(bundle.program.modules.iter().flat_map(|m| m.pous.iter()))
        {
            match &pou.kind {
                PouKind::Fc { .. } => {
                    fc_params.insert(pou.name.clone(), pou.params.clone());
                }
                PouKind::Method { owner_fb, .. } => {
                    fb_method_params
                        .insert((owner_fb.clone(), pou.name.clone()), pou.params.clone());
                }
                PouKind::Fb => {
                    fb_param_names.insert(
                        pou.name.clone(),
                        pou.params.iter().map(|p| p.name.clone()).collect(),
                    );
                    for l in &pou.locals {
                        if l.scope == StorageScope::Const {
                            fb_const_owners
                                .insert((pou.name.clone(), l.name.clone()), pou.name.clone());
                        }
                        if let TypeRef::Fb {
                            fb_kind: FbKind::User { fb_name },
                        } = &l.ty
                        {
                            fb_field_types
                                .insert((pou.name.clone(), l.name.clone()), fb_name.clone());
                        }
                    }
                }
                PouKind::Ob { .. } => {}
            }
        }
        for sib in &ctx.sibling_modules {
            for (fname, fparams, _) in &sib.functions {
                fc_params
                    .entry(fname.clone())
                    .or_insert_with(|| fparams.clone());
            }
            for fb in &sib.fbs {
                for (lname, lty, lscope) in &fb.fields {
                    if *lscope == StorageScope::Const {
                        fb_const_owners
                            .entry((fb.name.clone(), lname.clone()))
                            .or_insert_with(|| fb.name.clone());
                    }
                    if let TypeRef::Fb {
                        fb_kind: FbKind::User { fb_name },
                    } = lty
                    {
                        fb_field_types
                            .entry((fb.name.clone(), lname.clone()))
                            .or_insert_with(|| fb_name.clone());
                    }
                }
                for (mname, _, mparams, _) in &fb.methods {
                    fb_method_params
                        .entry((fb.name.clone(), mname.clone()))
                        .or_insert_with(|| mparams.clone());
                }
            }
        }
        let derived_fbs: Vec<String> = extends_map.keys().cloned().collect();
        for fb_name in &derived_fbs {
            let mut visited = BTreeSet::new();
            visited.insert(fb_name.clone());
            let mut cur = fb_name.as_str();
            while let Some(base) = extends_map.get(cur) {
                if !visited.insert(base.clone()) {
                    break;
                }
                let anc_methods: Vec<(String, Vec<ParamDecl>)> = fb_method_params
                    .iter()
                    .filter(|((owner, _), _)| owner == base)
                    .map(|((_, m), ps)| (m.clone(), ps.clone()))
                    .collect();
                for (m, ps) in anc_methods {
                    fb_method_params.entry((fb_name.clone(), m)).or_insert(ps);
                }
                let anc_consts: Vec<(String, String)> = fb_const_owners
                    .iter()
                    .filter(|((owner, _), _)| owner == base)
                    .map(|((_, cname), def_owner)| (cname.clone(), def_owner.clone()))
                    .collect();
                for (cname, def_owner) in anc_consts {
                    fb_const_owners
                        .entry((fb_name.clone(), cname))
                        .or_insert(def_owner);
                }
                let anc_fields: Vec<(String, String)> = fb_field_types
                    .iter()
                    .filter(|((owner, _), _)| owner == base)
                    .map(|((_, fname), sub_fb)| (fname.clone(), sub_fb.clone()))
                    .collect();
                for (fname, sub_fb) in anc_fields {
                    fb_field_types
                        .entry((fb_name.clone(), fname))
                        .or_insert(sub_fb);
                }
                cur = base.as_str();
            }
        }
        let mut global_types: BTreeMap<String, TypeRef> = BTreeMap::new();
        for d in bundle
            .program
            .data
            .iter()
            .chain(bundle.program.modules.iter().flat_map(|m| m.data.iter()))
        {
            global_types.insert(d.name.clone(), d.ty.clone());
        }
        for sib in &ctx.sibling_modules {
            for (gname, gty, _) in &sib.globals {
                global_types
                    .entry(gname.clone())
                    .or_insert_with(|| gty.clone());
            }
        }

        Self {
            bundle,
            ctx,
            diagnostics: Vec::new(),
            leading_by_node,
            trailing_by_node,
            board_headers,
            board_footers,
            program_fields,
            hw_labels,
            hw_kinds,
            extends_map,
            fc_params,
            fb_param_names,
            fb_method_params,
            fb_const_owners,
            fb_field_types,
            global_types,
            in_fb_owner: None,
            in_program_impl: false,
            active_locals: BTreeSet::new(),
            active_inout_params: BTreeSet::new(),
        }
    }

    fn render_comment_lines(&mut self, c: &Comment, indent: &str, out: &mut String) {
        let placement = CommentPlacement::from_comment(c).unwrap_or(CommentPlacement::Leading);
        let rendered = render_comment_for_language(
            LanguageId::Rust,
            &c.text,
            c.origin.style,
            placement,
            self.ctx,
        );
        self.diagnostics.extend(rendered.diagnostics);
        for line in rendered.rendered.split('\n') {
            out.push_str(indent);
            out.push_str(line);
            out.push('\n');
        }
    }

    fn emit_leading(&mut self, id: &NodeId, indent: &str, out: &mut String) {
        if let Some(list) = self.leading_by_node.remove(id) {
            for (idx, c) in list.iter().enumerate() {
                if idx > 0 {
                    out.push('\n');
                }
                self.render_comment_lines(c, indent, out);
            }
        }
    }

    fn format_trailing(&mut self, id: &NodeId) -> String {
        let Some(list) = self.trailing_by_node.remove(id) else {
            return String::new();
        };
        let mut out = String::new();
        for c in list {
            let rendered = render_comment_for_language(
                LanguageId::Rust,
                &c.text,
                c.origin.style,
                CommentPlacement::Trailing,
                self.ctx,
            );
            self.diagnostics.extend(rendered.diagnostics);
            out.push_str(" //");
            if let Some(stripped) = rendered.rendered.strip_prefix("//") {
                out.push_str(stripped.lines().next().unwrap_or(""));
            } else {
                out.push(' ');
                out.push_str(rendered.rendered.lines().next().unwrap_or(""));
            }
        }
        out
    }

    fn emit_program(&mut self) -> Result<String, Vec<Diagnostic>> {
        let prog = &self.bundle.program;
        let mut out = String::new();

        // 1. Header comments
        let headers = std::mem::take(&mut self.board_headers);
        for (idx, c) in headers.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            self.render_comment_lines(c, "", &mut out);
        }

        let non_const_data: Vec<&DataDecl> = prog
            .data
            .iter()
            .filter(|d| d.scope != StorageScope::Const)
            .collect();
        let has_obs = prog
            .pous
            .iter()
            .any(|p| matches!(p.kind, PouKind::Ob { .. }));
        let needs_program_struct = !prog.hardware.is_empty()
            || !non_const_data.is_empty()
            || has_obs
            || (prog.types.is_empty() && prog.data.is_empty() && prog.pous.is_empty());

        // 2. Canonical Dendri HAL prelude + local crate module imports
        let mut emitted_use = false;
        if needs_program_struct || prog.imports.iter().any(|i| i == "std.rust.*") {
            out.push_str("use dendri_hal::prelude::*;\n");
            emitted_use = true;
        }
        for imp in &prog.imports {
            if let Some(local_mod) = imp.strip_prefix("project.") {
                let rust_path = local_mod.replace('.', "::");
                out.push_str(&format!("use crate::{rust_path}::*;\n"));
                emitted_use = true;
            }
        }
        if emitted_use {
            out.push('\n');
        }

        // 3. Top-level constants (`const LIMIT: i32 = 10;`)
        let mut emitted_consts = false;
        for decl in &prog.data {
            if decl.scope == StorageScope::Const {
                self.emit_leading(&decl.id, "", &mut out);
                let string_const = matches!(
                    &decl.ty,
                    TypeRef::Scalar {
                        ty: ScalarType::String { .. }
                    }
                );
                let ty = if string_const {
                    "&'static str".to_owned()
                } else {
                    format_type_ref(&decl.ty)
                };
                let val = if let Some(init) = &decl.initial {
                    self.format_expr(init)?
                } else if string_const {
                    "\"\"".to_owned()
                } else {
                    default_value_for_type(&decl.ty)
                };
                let trail = self.format_trailing(&decl.id);
                out.push_str(&format!(
                    "pub const {}: {ty} = {val};{trail}\n",
                    escape_rust_ident(&decl.name)
                ));
                emitted_consts = true;
            }
        }
        if emitted_consts {
            out.push('\n');
        }

        // 4. Types (Interfaces -> traits, Structs, Enums, Foreign)
        let mut implements_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for td in &prog.types {
            if let TypeDecl::Implements {
                fb_name,
                interfaces,
                ..
            } = td
            {
                implements_map
                    .entry(fb_name.clone())
                    .or_default()
                    .extend(interfaces.iter().cloned());
            }
        }
        for td in &prog.types {
            self.emit_type_decl(td, &mut out)?;
        }

        // 5. Function Blocks (`pub struct Motor` + `impl Default` + `impl Trait for Motor` + `impl Motor`)
        let mut methods_by_fb: BTreeMap<String, Vec<&Pou>> = BTreeMap::new();
        for pou in &prog.pous {
            if let PouKind::Method { owner_fb, .. } = &pou.kind {
                methods_by_fb.entry(owner_fb.clone()).or_default().push(pou);
            }
        }
        for pou in &prog.pous {
            if matches!(pou.kind, PouKind::Fb) {
                let base_fb = self.extends_map.get(&pou.name).cloned();
                let ifaces = implements_map.get(&pou.name).cloned().unwrap_or_default();
                let methods = methods_by_fb.get(&pou.name).cloned().unwrap_or_default();
                self.emit_fb_struct(pou, base_fb.as_deref(), &ifaces, &methods, &mut out)?;
            }
        }

        // 6. Standalone pure functions (`PouKind::Fc`)
        for pou in &prog.pous {
            if matches!(pou.kind, PouKind::Fc { .. }) {
                self.emit_standalone_fc(pou, &mut out)?;
            }
        }

        // 7 & 8. `pub struct Program` + `impl Program` (emitted for entry / stateful boards,
        // omitted on pure library modules containing only consts/traits/FBs/FCs)
        if needs_program_struct {
            out.push_str("pub struct Program {\n");
            for hw in &prog.hardware {
                self.emit_leading(&hw.id, "    ", &mut out);
                let ty = hardware_rust_type(hw.kind);
                let trail = self.format_trailing(&hw.id);
                out.push_str(&format!(
                    "    pub {}: {ty},{trail}\n",
                    escape_rust_ident(&hw.label)
                ));
            }
            for decl in &non_const_data {
                self.emit_leading(&decl.id, "    ", &mut out);
                let ty = format_type_ref(&decl.ty);
                let trail = self.format_trailing(&decl.id);
                out.push_str(&format!(
                    "    pub {}: {ty},{trail}\n",
                    escape_rust_ident(&decl.name)
                ));
            }
            out.push_str("}\n\n");

            out.push_str("impl Program {\n");
            out.push_str("    pub fn new() -> Self {\n");
            out.push_str("        Self {\n");
            for hw in &prog.hardware {
                let ctor = format_hardware_ctor(hw);
                out.push_str(&format!(
                    "            {}: {ctor},\n",
                    escape_rust_ident(&hw.label)
                ));
            }
            for decl in &non_const_data {
                let val = if let Some(init) = &decl.initial {
                    let value = self.format_expr(init)?;
                    if matches!(
                        &decl.ty,
                        TypeRef::Scalar {
                            ty: ScalarType::String { .. }
                        }
                    ) && matches!(&init.kind, ExprKind::Literal(Literal::String(_)))
                    {
                        format!("String::from({value})")
                    } else {
                        value
                    }
                } else {
                    default_value_for_type(&decl.ty)
                };
                out.push_str(&format!(
                    "            {}: {val},\n",
                    escape_rust_ident(&decl.name)
                ));
            }
            out.push_str("        }\n");
            out.push_str("    }\n");

            for pou in &prog.pous {
                if let PouKind::Ob { ob } = &pou.kind {
                    out.push('\n');
                    self.emit_ob_method(pou, ob, &mut out)?;
                }
            }

            out.push_str("}\n");
        }

        // 9. Remaining comments (footers / orphaned)
        let footers = std::mem::take(&mut self.board_footers);
        for c in footers {
            self.render_comment_lines(&c, "", &mut out);
        }
        let leftover_leading: Vec<Vec<Comment>> = std::mem::take(&mut self.leading_by_node)
            .into_values()
            .collect();
        for list in leftover_leading {
            for c in list {
                self.render_comment_lines(&c, "", &mut out);
            }
        }
        let leftover_trailing: Vec<Vec<Comment>> = std::mem::take(&mut self.trailing_by_node)
            .into_values()
            .collect();
        for list in leftover_trailing {
            for c in list {
                self.render_comment_lines(&c, "", &mut out);
            }
        }

        Ok(out)
    }

    fn emit_type_decl(&mut self, td: &TypeDecl, out: &mut String) -> Result<(), Vec<Diagnostic>> {
        match td {
            TypeDecl::Extends { .. } | TypeDecl::Implements { .. } => Ok(()),
            TypeDecl::Interface {
                id,
                name,
                extends,
                methods,
                ..
            } => {
                self.emit_leading(id, "", out);
                let trail = self.format_trailing(id);
                if extends.is_empty() {
                    out.push_str(&format!("pub trait {name} {{{trail}\n"));
                } else {
                    out.push_str(&format!(
                        "pub trait {name}: {} {{{trail}\n",
                        extends.join(" + ")
                    ));
                }
                for m in methods {
                    let ps = format_param_list(&m.params, true);
                    let ret = format_ret_clause(&m.return_type);
                    out.push_str(&format!("    fn {}({ps}){ret};\n", m.name));
                }
                out.push_str("}\n\n");
                Ok(())
            }
            TypeDecl::Struct {
                id, name, fields, ..
            } => {
                self.emit_leading(id, "", out);
                let trail = self.format_trailing(id);
                out.push_str("#[derive(Clone, Copy, Default)]\n");
                out.push_str(&format!("pub struct {name} {{{trail}\n"));
                for f in fields {
                    out.push_str(&format!(
                        "    pub {}: {},\n",
                        escape_rust_ident(&f.name),
                        format_type_ref(&f.ty)
                    ));
                }
                out.push_str("}\n\n");
                Ok(())
            }
            TypeDecl::Enum {
                id,
                name,
                backing,
                variants,
                ..
            } => {
                self.emit_leading(id, "", out);
                let trail = self.format_trailing(id);
                let repr_ty = format_scalar_type(backing);
                out.push_str(&format!("#[repr({repr_ty})]\n"));
                out.push_str("#[derive(Clone, Copy, PartialEq, Eq)]\n");
                out.push_str(&format!("pub enum {name} {{{trail}\n"));
                for v in variants {
                    out.push_str(&format!("    {} = {},\n", v.name, v.value));
                }
                out.push_str("}\n\n");
                Ok(())
            }
            TypeDecl::Foreign {
                id,
                language,
                fidelity,
                text,
                pack_hint,
                span,
                ..
            } => {
                self.emit_leading(id, "", out);
                let site = ForeignSite {
                    level: ForeignLevel::Decl,
                    node_id: Some(id),
                    language: language.as_str(),
                    fidelity: *fidelity,
                    text: text.as_str(),
                    pack_hint: pack_hint.as_deref(),
                    span: *span,
                };
                match check_foreign_export(&site, LanguageId::Rust, self.ctx)
                    .map_err(|d| vec![d])?
                {
                    ForeignExportDecision::VerbatimSameLanguage(raw) => {
                        out.push_str(&raw);
                        out.push_str("\n\n");
                    }
                    ForeignExportDecision::DemarcatedNotTranslated(rendered) => {
                        self.diagnostics.extend(rendered.diagnostics);
                        out.push_str(&rendered.rendered);
                        out.push_str("\n\n");
                    }
                }
                Ok(())
            }
        }
    }

    fn emit_fb_struct(
        &mut self,
        fb: &Pou,
        base_fb: Option<&str>,
        interfaces: &[String],
        methods: &[&Pou],
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        let var_locals: Vec<&DataDecl> = fb
            .locals
            .iter()
            .filter(|l| l.scope != StorageScope::Const)
            .collect();
        let const_locals: Vec<&DataDecl> = fb
            .locals
            .iter()
            .filter(|l| l.scope == StorageScope::Const)
            .collect();

        // 1. Struct fields
        self.emit_leading(&fb.id, "", out);
        let trail = self.format_trailing(&fb.id);
        out.push_str(&format!("pub struct {} {{{trail}\n", fb.name));
        if let Some(base) = base_fb {
            out.push_str(&format!("    pub base: {base},\n"));
        }
        for loc in &var_locals {
            self.emit_leading(&loc.id, "    ", out);
            let ltrail = self.format_trailing(&loc.id);
            out.push_str(&format!(
                "    pub {}: {},{ltrail}\n",
                escape_rust_ident(&loc.name),
                format_type_ref(&loc.ty)
            ));
        }
        out.push_str("}\n\n");

        // 2. `impl Default for Fb` (preserves field initializers cleanly with zero `unsafe`)
        out.push_str(&format!("impl Default for {} {{\n", fb.name));
        out.push_str("    fn default() -> Self {\n");
        out.push_str("        Self {\n");
        if let Some(base) = base_fb {
            out.push_str(&format!("            base: {base}::default(),\n"));
        }
        for loc in &var_locals {
            let init_s = if let Some(init) = &loc.initial {
                self.format_expr(init)?
            } else {
                default_value_for_type(&loc.ty)
            };
            out.push_str(&format!(
                "            {}: {init_s},\n",
                escape_rust_ident(&loc.name)
            ));
        }
        out.push_str("        }\n");
        out.push_str("    }\n");
        out.push_str("}\n\n");

        // 2b. `Deref` / `DerefMut` delegation when extending a base FB
        if let Some(base) = base_fb {
            out.push_str(&format!(
                "impl core::ops::Deref for {} {{\n    type Target = {base};\n    fn deref(&self) -> &Self::Target {{ &self.base }}\n}}\n\n",
                fb.name
            ));
            out.push_str(&format!(
                "impl core::ops::DerefMut for {} {{\n    fn deref_mut(&mut self) -> &mut Self::Target {{ &mut self.base }}\n}}\n\n",
                fb.name
            ));
        }

        // Determine which method names belong to which implemented interface (local or sibling modules)
        let mut iface_method_names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for td in self.bundle.program.types.iter().chain(
            self.bundle
                .program
                .modules
                .iter()
                .flat_map(|m| m.types.iter()),
        ) {
            if let TypeDecl::Interface { name, methods, .. } = td
                && interfaces.contains(name)
            {
                let set = iface_method_names.entry(name.clone()).or_default();
                for ms in methods {
                    set.insert(ms.name.clone());
                }
            }
        }
        for sib in &self.ctx.sibling_modules {
            for (iname, _, methods) in &sib.interfaces {
                if interfaces.contains(iname) {
                    let set = iface_method_names.entry(iname.clone()).or_default();
                    for ms in methods {
                        set.insert(ms.name.clone());
                    }
                }
            }
        }
        let all_iface_methods: BTreeSet<String> = iface_method_names
            .values()
            .flat_map(|s| s.iter().cloned())
            .collect();

        // 3. `impl Interface for Fb` blocks
        for iface in interfaces {
            let names = iface_method_names.get(iface);
            out.push_str(&format!("impl {iface} for {} {{\n", fb.name));
            for m in methods {
                if names.is_some_and(|s| s.contains(&m.name)) {
                    self.emit_fb_method(&fb.name, m, true, out)?;
                }
            }
            out.push_str("}\n\n");
        }

        // 4. Inherent `impl Fb` for associated constants & non-trait methods
        let inherent_methods: Vec<&&Pou> = methods
            .iter()
            .filter(|m| !all_iface_methods.contains(&m.name))
            .collect();
        let fb_stmts = self.extract_pou_stmts(fb);
        if !const_locals.is_empty()
            || !inherent_methods.is_empty()
            || !fb_stmts.is_empty()
            || !fb.params.is_empty()
        {
            out.push_str(&format!("impl {} {{\n", fb.name));
            for loc in &const_locals {
                self.emit_leading(&loc.id, "    ", out);
                let ltrail = self.format_trailing(&loc.id);
                let val = if let Some(init) = &loc.initial {
                    self.format_expr(init)?
                } else {
                    default_value_for_type(&loc.ty)
                };
                out.push_str(&format!(
                    "    pub const {}: {} = {val};{ltrail}\n",
                    escape_rust_ident(&loc.name),
                    format_type_ref(&loc.ty)
                ));
            }
            if !fb_stmts.is_empty() || !fb.params.is_empty() {
                let ps = format_param_list(&fb.params, true);
                out.push_str(&format!("    pub fn execute({ps}) {{\n"));
                let prev_fb = self.in_fb_owner.replace(fb.name.clone());
                let prev_locals = std::mem::replace(
                    &mut self.active_locals,
                    fb.params.iter().map(|p| p.name.clone()).collect(),
                );
                let prev_inouts = std::mem::replace(
                    &mut self.active_inout_params,
                    collect_inout_names(&fb.params),
                );
                self.emit_stmts(&fb_stmts, "        ", out)?;
                self.active_inout_params = prev_inouts;
                self.active_locals = prev_locals;
                self.in_fb_owner = prev_fb;
                out.push_str("    }\n");
            }
            for m in inherent_methods {
                self.emit_fb_method(&fb.name, m, false, out)?;
            }
            out.push_str("}\n\n");
        }
        Ok(())
    }

    fn emit_fb_method(
        &mut self,
        owner_fb: &str,
        m: &Pou,
        in_trait_impl: bool,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&m.id, "    ", out);
        let (vis, ret_ty) = match &m.kind {
            PouKind::Method {
                access,
                return_type,
                ..
            } => {
                let v = if in_trait_impl {
                    ""
                } else {
                    match access {
                        AccessModifier::Public => "pub ",
                        AccessModifier::Private => "",
                        AccessModifier::Protected => "pub(crate) ",
                    }
                };
                (v, return_type)
            }
            PouKind::Ob { .. } | PouKind::Fc { .. } | PouKind::Fb => ("pub ", &TypeRef::Void),
        };
        let ps = format_param_list(&m.params, true);
        let ret = format_ret_clause(ret_ty);
        let trail = self.format_trailing(&m.id);
        out.push_str(&format!("    {vis}fn {}({ps}){ret} {{{trail}\n", m.name));

        let prev_fb = self.in_fb_owner.replace(owner_fb.to_owned());
        let stmts = self.extract_pou_stmts(m);
        let for_counters = collect_for_counter_names(&stmts);
        let locals_set: BTreeSet<String> = m
            .params
            .iter()
            .map(|p| p.name.clone())
            .chain(m.locals.iter().map(|l| l.name.clone()))
            .collect();
        let prev_locals = std::mem::replace(&mut self.active_locals, locals_set);
        let prev_inouts = std::mem::replace(
            &mut self.active_inout_params,
            collect_inout_names(&m.params),
        );

        for loc in &m.locals {
            if loc.initial.is_none()
                && loc.scope == StorageScope::Var
                && for_counters.contains(&loc.name)
            {
                continue;
            }
            self.emit_local_decl(loc, "        ", out)?;
        }
        self.emit_stmts(&stmts, "        ", out)?;

        self.active_inout_params = prev_inouts;
        self.active_locals = prev_locals;
        self.in_fb_owner = prev_fb;
        out.push_str("    }\n");
        Ok(())
    }

    fn emit_standalone_fc(&mut self, pou: &Pou, out: &mut String) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&pou.id, "", out);
        let ret_ty = if let PouKind::Fc { return_type } = &pou.kind {
            return_type
        } else {
            &TypeRef::Void
        };
        let ps = format_param_list(&pou.params, false);
        let ret = format_ret_clause(ret_ty);
        let trail = self.format_trailing(&pou.id);
        out.push_str(&format!("pub fn {}({ps}){ret} {{{trail}\n", pou.name));

        let stmts = self.extract_pou_stmts(pou);
        let for_counters = collect_for_counter_names(&stmts);
        let locals_set: BTreeSet<String> = pou
            .params
            .iter()
            .map(|p| p.name.clone())
            .chain(pou.locals.iter().map(|l| l.name.clone()))
            .collect();
        let prev_locals = std::mem::replace(&mut self.active_locals, locals_set);
        let prev_inouts = std::mem::replace(
            &mut self.active_inout_params,
            collect_inout_names(&pou.params),
        );

        for loc in &pou.locals {
            if loc.initial.is_none()
                && loc.scope == StorageScope::Var
                && for_counters.contains(&loc.name)
            {
                continue;
            }
            self.emit_local_decl(loc, "    ", out)?;
        }
        self.emit_stmts(&stmts, "    ", out)?;

        self.active_inout_params = prev_inouts;
        self.active_locals = prev_locals;
        out.push_str("}\n\n");
        Ok(())
    }

    fn emit_ob_method(
        &mut self,
        pou: &Pou,
        ob: &ObKind,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&pou.id, "    ", out);
        let fn_name = match ob {
            ObKind::Startup => "setup",
            ObKind::Main => "loop_tick",
            ObKind::HwInt {
                pin_label, edge, ..
            } => {
                let edge_s = match edge {
                    InterruptEdge::Rising => "rising",
                    InterruptEdge::Falling => "falling",
                    InterruptEdge::Change => "change",
                    InterruptEdge::Low => "low",
                    InterruptEdge::High => "high",
                };
                out.push_str(&format!(
                    "    #[dendri_irq(pin = {pin_label}, edge = {edge_s})]\n"
                ));
                pou.name.as_str()
            }
            ObKind::CyclicInt { period_us } => {
                out.push_str(&format!("    #[dendri_cyclic(period_us = {period_us})]\n"));
                pou.name.as_str()
            }
            ObKind::CommEvent { .. } => pou.name.as_str(),
        };

        let trail = self.format_trailing(&pou.id);
        out.push_str(&format!("    pub fn {fn_name}(&mut self) {{{trail}\n"));

        let prev_in_prog = std::mem::replace(&mut self.in_program_impl, true);
        let stmts = self.extract_pou_stmts(pou);
        let for_counters = collect_for_counter_names(&stmts);
        let mut locals_set: BTreeSet<String> = pou
            .params
            .iter()
            .map(|p| p.name.clone())
            .chain(pou.locals.iter().map(|l| l.name.clone()))
            .collect();
        let mut synth_rails: Vec<String> = Vec::new();
        if matches!(pou.body, PouBody::Network(_)) {
            let mut written = BTreeSet::new();
            collect_written_var_names(&stmts, &mut written);
            for tmp in written {
                if !locals_set.contains(&tmp)
                    && !self.program_fields.contains(&tmp)
                    && !self.hw_labels.contains(&tmp)
                    && !for_counters.contains(&tmp)
                {
                    locals_set.insert(tmp.clone());
                    synth_rails.push(tmp);
                }
            }
        }
        let prev_locals = std::mem::replace(&mut self.active_locals, locals_set);

        for loc in &pou.locals {
            if loc.initial.is_none()
                && loc.scope == StorageScope::Var
                && for_counters.contains(&loc.name)
            {
                continue;
            }
            self.emit_local_decl(loc, "        ", out)?;
        }
        for rail in &synth_rails {
            out.push_str(&format!("        let mut {rail}: bool = false;\n"));
        }
        self.emit_stmts(&stmts, "        ", out)?;

        self.active_locals = prev_locals;
        self.in_program_impl = prev_in_prog;
        out.push_str("    }\n");
        Ok(())
    }

    fn emit_local_decl(
        &mut self,
        decl: &DataDecl,
        indent: &str,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&decl.id, indent, out);
        let ty = format_type_ref(&decl.ty);
        let val = if let Some(init) = &decl.initial {
            self.format_expr(init)?
        } else {
            default_value_for_type(&decl.ty)
        };
        let trail = self.format_trailing(&decl.id);
        let kw = if decl.scope == StorageScope::Const {
            "let"
        } else {
            "let mut"
        };
        out.push_str(&format!(
            "{indent}{kw} {}: {ty} = {val};{trail}\n",
            escape_rust_ident(&decl.name)
        ));
        Ok(())
    }

    fn extract_pou_stmts(&self, pou: &Pou) -> Vec<Stmt> {
        match &pou.body {
            PouBody::Statements(s) => s.clone(),
            PouBody::Network(net) => dendri_lang_ladder::project_network_to_statements(net),
            PouBody::Chart(chart) => dendri_lang_sfc::project_chart_to_statements(chart),
        }
    }

    fn emit_stmts(
        &mut self,
        stmts: &[Stmt],
        indent: &str,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        for st in stmts {
            self.emit_stmt(st, indent, out)?;
        }
        Ok(())
    }

    fn emit_stmt(
        &mut self,
        st: &Stmt,
        indent: &str,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&st.id, indent, out);
        match &st.kind {
            StmtKind::Assign { target, value } => {
                if let LValue::Var { name, .. } = target
                    && matches!(
                        self.hw_kinds.get(name),
                        Some(HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional)
                    )
                {
                    let pin_ref = self.format_var_name(name);
                    let rhs = self.format_expr(value)?;
                    let trail = self.format_trailing(&st.id);
                    out.push_str(&format!("{indent}{pin_ref}.write({rhs});{trail}\n"));
                } else {
                    let lhs = self.format_lvalue(target)?;
                    let rhs = self.format_expr(value)?;
                    let trail = self.format_trailing(&st.id);
                    out.push_str(&format!("{indent}{lhs} = {rhs};{trail}\n"));
                }
            }
            StmtKind::Call { callee, args } => {
                let line = self.format_call_stmt(callee, args)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}{line};{trail}\n"));
            }
            StmtKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let recv = self.format_lvalue(receiver)?;
                let params = self
                    .resolve_lvalue_fb_name(receiver)
                    .and_then(|fb| self.fb_method_params.get(&(fb, method.clone())).cloned());
                let arg_s = self.format_call_args_with_defaults(args, params.as_deref())?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}{recv}.{method}({arg_s});{trail}\n"));
            }
            StmtKind::FbInvoke { instance, inputs } => {
                let inst = self.format_lvalue(instance)?;
                let mut vals = Vec::new();
                let mut emitted = false;
                if let Some(TypeRef::Fb { fb_kind }) = self.resolve_lvalue_fb_type(instance) {
                    if let Some(canon) = standard_fb_param_order(&fb_kind) {
                        let mut matched = Vec::with_capacity(canon.len());
                        let mut ok = true;
                        for expected_name in canon {
                            if let Some((_, v)) =
                                inputs.iter().find(|(k, _)| k.eq_ignore_ascii_case(expected_name))
                            {
                                matched.push(self.format_expr(v)?);
                            } else {
                                ok = false;
                                break;
                            }
                        }
                        if ok && matched.len() == inputs.len() {
                            vals = matched;
                            emitted = true;
                        }
                    } else if let FbKind::User { fb_name } = fb_kind
                        && let Some(param_names) = self.fb_param_names.get(&fb_name).cloned()
                    {
                        let trimmed: &[(String, Expr)] = if inputs.len()
                            == param_names.len().saturating_add(1)
                            && inputs
                                .last()
                                .is_some_and(|(k, _)| k.eq_ignore_ascii_case("IN"))
                            && !param_names
                                .iter()
                                .any(|p| p.eq_ignore_ascii_case("IN"))
                        {
                            inputs.get(..param_names.len()).unwrap_or(inputs)
                        } else {
                            inputs.as_slice()
                        };
                        let has_en_param = param_names.iter().any(|p| p.eq_ignore_ascii_case("EN"));
                        let has_en_input = trimmed.iter().any(|(k, _)| k.eq_ignore_ascii_case("EN"));
                        let mut matched = Vec::with_capacity(trimmed.len());
                        for pname in &param_names {
                            if let Some((_, v)) = trimmed.iter().find(|(k, _)| {
                                k.eq_ignore_ascii_case(pname)
                                    || (has_en_param
                                        && !has_en_input
                                        && pname.eq_ignore_ascii_case("EN")
                                        && k.eq_ignore_ascii_case("IN"))
                            }) {
                                matched.push(self.format_expr(v)?);
                            }
                        }
                        if matched.len() == trimmed.len() {
                            vals = matched;
                        } else {
                            for (_, v) in trimmed {
                                vals.push(self.format_expr(v)?);
                            }
                        }
                        emitted = true;
                    }
                }
                if !emitted {
                    for (_, v) in inputs {
                        vals.push(self.format_expr(v)?);
                    }
                }
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!(
                    "{indent}{inst}.execute({});{trail}\n",
                    vals.join(", ")
                ));
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                let cond = self.format_expr(condition)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}if {cond} {{{trail}\n"));
                let child = format!("{indent}    ");
                self.emit_stmts(then_body, &child, out)?;
                for arm in elif_arms {
                    let c = self.format_expr(&arm.condition)?;
                    out.push_str(&format!("{indent}}} else if {c} {{\n"));
                    self.emit_stmts(&arm.body, &child, out)?;
                }
                if !else_body.is_empty() {
                    out.push_str(&format!("{indent}}} else {{\n"));
                    self.emit_stmts(else_body, &child, out)?;
                }
                out.push_str(&format!("{indent}}}\n"));
            }
            StmtKind::While { condition, body } => {
                let cond = self.format_expr(condition)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}while {cond} {{{trail}\n"));
                let child = format!("{indent}    ");
                self.emit_stmts(body, &child, out)?;
                out.push_str(&format!("{indent}}}\n"));
            }
            StmtKind::For {
                counter,
                from,
                to,
                step,
                inclusive,
                body,
            } => {
                let s = self.format_expr(from)?;
                let e = self.format_expr(to)?;
                let range_op = if *inclusive { "..=" } else { ".." };
                let is_step_one = matches!(step.kind, ExprKind::Literal(Literal::Int(1)));
                let iter_s = if is_step_one {
                    format!("{s}{range_op}{e}")
                } else {
                    format!(
                        "({s}{range_op}{e}).step_by({} as usize)",
                        self.format_expr(step)?
                    )
                };
                let trail = self.format_trailing(&st.id);
                let cnt = escape_rust_ident(counter);
                out.push_str(&format!("{indent}for {cnt} in {iter_s} {{{trail}\n"));
                let child = format!("{indent}    ");
                self.emit_stmts(body, &child, out)?;
                out.push_str(&format!("{indent}}}\n"));
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                let scrut = self.format_expr(scrutinee)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}match {scrut} {{{trail}\n"));
                let arm_indent = format!("{indent}    ");
                let body_indent = format!("{indent}        ");
                for case in cases {
                    let mut pats = Vec::new();
                    for pat in &case.patterns {
                        match pat {
                            CasePattern::Value(v) => pats.push(self.format_expr(v)?),
                            CasePattern::Range { start, end } => pats.push(format!(
                                "{}..={}",
                                self.format_expr(start)?,
                                self.format_expr(end)?
                            )),
                        }
                    }
                    out.push_str(&format!("{arm_indent}{} => {{\n", pats.join(" | ")));
                    self.emit_stmts(&case.body, &body_indent, out)?;
                    out.push_str(&format!("{arm_indent}}}\n"));
                }
                if let Some(def_body) = default {
                    out.push_str(&format!("{arm_indent}_ => {{\n"));
                    self.emit_stmts(def_body, &body_indent, out)?;
                    out.push_str(&format!("{arm_indent}}}\n"));
                } else {
                    out.push_str(&format!("{arm_indent}_ => {{}}\n"));
                }
                out.push_str(&format!("{indent}}}\n"));
            }
            StmtKind::Break => {
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}break;{trail}\n"));
            }
            StmtKind::Continue => {
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}continue;{trail}\n"));
            }
            StmtKind::Return { value } => {
                let trail = self.format_trailing(&st.id);
                if let Some(v) = value {
                    let vs = self.format_expr(v)?;
                    out.push_str(&format!("{indent}return {vs};{trail}\n"));
                } else {
                    out.push_str(&format!("{indent}return;{trail}\n"));
                }
            }
            StmtKind::Wait { duration } => {
                let trail = self.format_trailing(&st.id);
                if let ExprKind::Literal(Literal::TimeUs(us)) = duration.kind {
                    if us >= 0 && us % 1_000 == 0 {
                        out.push_str(&format!("{indent}delay_ms({});{trail}\n", us / 1_000));
                    } else {
                        out.push_str(&format!("{indent}delay_us({us});{trail}\n"));
                    }
                } else {
                    let ds = self.format_expr(duration)?;
                    out.push_str(&format!("{indent}delay_us({ds});{trail}\n"));
                }
            }
            StmtKind::Foreign {
                language,
                fidelity,
                text,
                pack_hint,
            } => {
                let site = ForeignSite {
                    level: ForeignLevel::Stmt,
                    node_id: Some(&st.id),
                    language: language.as_str(),
                    fidelity: *fidelity,
                    text: text.as_str(),
                    pack_hint: pack_hint.as_deref(),
                    span: st.span,
                };
                match check_foreign_export(&site, LanguageId::Rust, self.ctx)
                    .map_err(|d| vec![d])?
                {
                    ForeignExportDecision::VerbatimSameLanguage(raw) => {
                        for line in raw.lines() {
                            out.push_str(&format!("{indent}{line}\n"));
                        }
                    }
                    ForeignExportDecision::DemarcatedNotTranslated(rendered) => {
                        self.diagnostics.extend(rendered.diagnostics);
                        for line in rendered.rendered.lines() {
                            out.push_str(&format!("{indent}{line}\n"));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn format_pin_arg(&mut self, expr: &Expr) -> Result<String, Vec<Diagnostic>> {
        if let ExprKind::Ident(label) = &expr.kind
            && self.hw_labels.contains(label.as_str())
        {
            return Ok(self.format_var_name(label));
        }
        self.format_expr(expr)
    }

    fn format_call_stmt(
        &mut self,
        callee: &str,
        args: &[CallArg],
    ) -> Result<String, Vec<Diagnostic>> {
        match callee {
            "DIGITAL_WRITE" if args.len() == 2 => {
                let pin_expr = args
                    .first()
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let is_static_hw = matches!(
                    &pin_expr.kind,
                    ExprKind::Ident(l) if self.hw_labels.contains(l.as_str())
                );
                let pin = self.format_pin_arg(&pin_expr)?;
                let val = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                if is_static_hw {
                    Ok(format!("{pin}.write({val})"))
                } else {
                    Ok(format!("digital_write({pin}, {val})"))
                }
            }
            "PIN_CONFIG" if args.len() == 3 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let m = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let pull = self.format_expr(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("pin_config({p}, {m}, {pull})"))
            }
            "PWM_SET_FREQ" if args.len() == 2 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let f = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("pwm_set_freq({p}, {f})"))
            }
            "PWM_WRITE_U16" if args.len() == 2 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let d = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("pwm_write_u16({p}, {d})"))
            }
            "I2C_WRITE_BYTE" if args.len() == 3 => {
                let b = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let addr = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let data = self.format_expr(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("i2c_write_byte({b}, {addr}, {data})"))
            }
            "IRQ_ATTACH" if args.len() == 3 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let e = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let h = self.format_expr(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("irq_attach({p}, {e}, {h})"))
            }
            "PWM_WRITE" if args.len() == 2 => {
                let pin = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let duty_expr = &args
                    .get(1)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let target_pwm = default_pwm_codec_id(self.ctx);
                if let Some((val_expr, src_codec_id)) = unwrap_pwm_code_chain(duty_expr) {
                    let val_s = self.format_expr(val_expr)?;
                    if src_codec_id == target_pwm {
                        return Ok(format!("{pin}.write_duty_code({val_s})"));
                    }
                    if let (Some(src), Some(dst)) = (
                        resolve_codec(self.ctx, src_codec_id),
                        resolve_codec(self.ctx, &target_pwm),
                    ) && let Ok(plan) = ReducedRationalPlan::compute(&src, &dst)
                    {
                        return Ok(format!(
                            "{pin}.write_duty_code(({}) as i32)",
                            plan.emit_rust(&val_s)
                        ));
                    }
                    return Ok(format!("{pin}.write_duty_code({val_s})"));
                }
                let ds = self.format_expr(duty_expr)?;
                Ok(format!("{pin}.write_duty_code({ds})"))
            }
            "WAIT_TIME" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("delay_ms({v})"))
            }
            "WAIT_TIME_US" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("delay_us({v})"))
            }
            "Serial.println" | "Serial.print" => {
                let arg_s = self.format_call_args(args)?;
                Ok(format!("hal_println({arg_s})"))
            }
            _ => {
                let params = self.fc_params.get(callee).cloned();
                let arg_s = self.format_call_args_with_defaults(args, params.as_deref())?;
                Ok(format!("{callee}({arg_s})"))
            }
        }
    }

    fn format_var_name(&self, name: &str) -> String {
        if name == "THIS" && self.in_fb_owner.is_some() {
            return "self".to_owned();
        }
        if name == "SUPER" && self.in_fb_owner.is_some() {
            return "self.base".to_owned();
        }
        let escaped = escape_rust_ident(name);
        if self.active_inout_params.contains(name) {
            return format!("(*{escaped})");
        }
        if self.in_program_impl
            && self.program_fields.contains(name)
            && !self.active_locals.contains(name)
        {
            return format!("self.{escaped}");
        }
        escaped
    }

    fn format_lvalue(&mut self, lv: &LValue) -> Result<String, Vec<Diagnostic>> {
        match lv {
            LValue::Var { name, .. } => Ok(self.format_var_name(name)),
            LValue::Field { base, field, .. } => Ok(format!(
                "{}.{}",
                self.format_lvalue(base)?,
                escape_rust_ident(field)
            )),
            LValue::Index { base, index, .. } => Ok(format!(
                "{}[({} as usize)]",
                self.format_lvalue(base)?,
                self.format_expr(index)?
            )),
        }
    }

    fn resolve_lvalue_fb_type(&self, lv: &LValue) -> Option<TypeRef> {
        match lv {
            LValue::Var { name, .. } => self.global_types.get(name).cloned(),
            LValue::Field { base, field, .. } => self
                .resolve_lvalue_fb_name(base)
                .and_then(|owner| self.fb_field_types.get(&(owner, field.clone())).cloned())
                .map(|fb_name| TypeRef::Fb {
                    fb_kind: FbKind::User { fb_name },
                }),
            LValue::Index { .. } => None,
        }
    }

    fn resolve_lvalue_fb_name(&self, lv: &LValue) -> Option<String> {
        match lv {
            LValue::Var { name, .. } => self.resolve_ident_fb_name(name),
            LValue::Field { base, field, .. } => self
                .resolve_lvalue_fb_name(base)
                .and_then(|owner| self.fb_field_types.get(&(owner, field.clone())).cloned()),
            LValue::Index { .. } => None,
        }
    }

    fn resolve_expr_fb_name(&self, expr: &Expr) -> Option<String> {
        match &expr.kind {
            ExprKind::Ident(name) => self.resolve_ident_fb_name(name),
            ExprKind::Field { base, field } => self
                .resolve_expr_fb_name(base)
                .and_then(|owner| self.fb_field_types.get(&(owner, field.clone())).cloned()),
            ExprKind::Literal(_)
            | ExprKind::Index { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::Foreign { .. } => None,
        }
    }

    fn resolve_ident_fb_name(&self, name: &str) -> Option<String> {
        if name == "THIS" {
            return self.in_fb_owner.clone();
        }
        if name == "SUPER" {
            return self
                .in_fb_owner
                .as_deref()
                .and_then(|o| self.extends_map.get(o))
                .cloned();
        }
        if let Some(TypeRef::Fb {
            fb_kind: FbKind::User { fb_name },
        }) = self.global_types.get(name)
        {
            return Some(fb_name.clone());
        }
        None
    }

    fn format_call_args(&mut self, args: &[CallArg]) -> Result<String, Vec<Diagnostic>> {
        self.format_call_args_with_defaults(args, None)
    }

    fn format_call_args_with_defaults(
        &mut self,
        args: &[CallArg],
        params: Option<&[ParamDecl]>,
    ) -> Result<String, Vec<Diagnostic>> {
        let mut parts = Vec::with_capacity(params.map_or(args.len(), |p| p.len().max(args.len())));
        for (idx, a) in args.iter().enumerate() {
            let is_inout = params
                .and_then(|ps| ps.get(idx))
                .is_some_and(|p| matches!(p.direction, ParamDirection::InOut | ParamDirection::Out));
            if is_inout {
                if let ExprKind::Ident(ref name) = a.value.kind
                    && self.active_inout_params.contains(name)
                {
                    parts.push(escape_rust_ident(name));
                    continue;
                }
                let formatted = self.format_expr(&a.value)?;
                parts.push(format!("&mut {formatted}"));
            } else {
                parts.push(self.format_expr(&a.value)?);
            }
        }
        if let Some(ps) = params
            && args.len() < ps.len()
        {
            for p in ps.iter().skip(args.len()) {
                if let Some(lit) = p.parse_default_literal() {
                    parts.push(format_literal(&lit));
                }
            }
        }
        Ok(parts.join(", "))
    }

    fn format_expr(&mut self, expr: &Expr) -> Result<String, Vec<Diagnostic>> {
        match &expr.kind {
            ExprKind::Literal(lit) => Ok(format_literal(lit)),
            ExprKind::Ident(name) => {
                if !self.active_locals.contains(name)
                    && matches!(
                        self.hw_kinds.get(name),
                        Some(
                            HardwareKind::DigitalIn
                                | HardwareKind::DigitalOut
                                | HardwareKind::DigitalBidirectional
                        )
                    )
                {
                    Ok(format!("{}.read()", self.format_var_name(name)))
                } else {
                    Ok(self.format_var_name(name))
                }
            }
            ExprKind::Field { base, field } => {
                let ef = escape_rust_ident(field);
                if let Some(fb_name) = self.resolve_expr_fb_name(base)
                    && let Some(def_owner) = self.fb_const_owners.get(&(fb_name, field.clone()))
                {
                    return Ok(format!("{def_owner}::{ef}"));
                }
                Ok(format!("{}.{ef}", self.format_expr(base)?))
            }
            ExprKind::Index { base, index } => Ok(format!(
                "{}[({} as usize)]",
                self.format_expr(base)?,
                self.format_expr(index)?
            )),
            ExprKind::Unary { op, operand } => {
                let o = self.format_expr(operand)?;
                match op {
                    UnaryOp::Neg => Ok(format!("(-{o})")),
                    UnaryOp::Pos => Ok(o),
                    UnaryOp::Not => Ok(format!("(!{o})")),
                    UnaryOp::BitNot => Ok(format!("(!{o})")),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.format_expr(left)?;
                let r = self.format_expr(right)?;
                let sym = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    BinaryOp::Div => "/",
                    BinaryOp::Mod => "%",
                    BinaryOp::FloorDiv | BinaryOp::FloorMod => {
                        let lowered = dendri_frontend_core::numeric_emit::lower_floor_operator(*op, left, right)
                            .ok_or_else(|| vec![Diagnostic::new(
                                ErrorCode::ErrUnsupportedCapability,
                                "cannot lower floor arithmetic with operands that may have side effects".to_owned(),
                            ).with_board_id(&self.ctx.board_id)])?;
                        return self.format_expr(&lowered);
                    }
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Le => "<=",
                    BinaryOp::Gt => ">",
                    BinaryOp::Ge => ">=",
                    BinaryOp::And => "&&",
                    BinaryOp::Xor => "^",
                    BinaryOp::Or => "||",
                    BinaryOp::BitAnd => "&",
                    BinaryOp::BitOr => "|",
                    BinaryOp::BitXor => "^",
                    BinaryOp::Shl => "<<",
                    BinaryOp::Shr => ">>",
                };
                Ok(format!("({l} {sym} {r})"))
            }
            ExprKind::Call { callee, args } => self.format_call_expr(callee, args),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let params = self
                    .resolve_expr_fb_name(receiver)
                    .and_then(|fb| self.fb_method_params.get(&(fb, method.clone())).cloned());
                Ok(format!(
                    "{}.{method}({})",
                    self.format_expr(receiver)?,
                    self.format_call_args_with_defaults(args, params.as_deref())?
                ))
            }
            ExprKind::Foreign { language, text } => {
                let site = ForeignSite {
                    level: ForeignLevel::Expr,
                    node_id: None,
                    language: language.as_str(),
                    fidelity: ForeignFidelity::F0,
                    text: text.as_str(),
                    pack_hint: None,
                    span: expr.span,
                };
                match check_foreign_export(&site, LanguageId::Rust, self.ctx)
                    .map_err(|d| vec![d])?
                {
                    ForeignExportDecision::VerbatimSameLanguage(raw) => Ok(raw),
                    ForeignExportDecision::DemarcatedNotTranslated(rendered) => {
                        self.diagnostics.extend(rendered.diagnostics);
                        Ok("0".to_owned())
                    }
                }
            }
        }
    }

    fn format_call_expr(
        &mut self,
        callee: &str,
        args: &[CallArg],
    ) -> Result<String, Vec<Diagnostic>> {
        match callee {
            "DIGITAL_READ" if args.len() == 1 => {
                let pin_expr = args
                    .first()
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let is_static_hw = matches!(
                    &pin_expr.kind,
                    ExprKind::Ident(l) if self.hw_labels.contains(l.as_str())
                );
                let p = self.format_pin_arg(&pin_expr)?;
                if is_static_hw {
                    Ok(format!("{p}.read()"))
                } else {
                    Ok(format!("digital_read({p})"))
                }
            }
            "ADC_READ_U16" if args.len() == 1 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("adc_read_u16({p})"))
            }
            "PULSE_IN_US" if args.len() == 3 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let lvl = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let to = self.format_expr(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("pulse_in_us({p}, {lvl}, {to})"))
            }
            "I2C_INIT" if args.len() == 4 => {
                let bus = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let sda = self.format_pin_arg(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let scl = self.format_pin_arg(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let freq = self.format_expr(
                    &args
                        .get(3)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("i2c_init({bus}, {sda}, {scl}, {freq})"))
            }
            "I2C_WRITE_BYTE" if args.len() == 3 => {
                let bus = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let addr = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let data = self.format_expr(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("i2c_write_byte({bus}, {addr}, {data})"))
            }
            "STR_LEN" if args.len() == 1 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("str_len({s})"))
            }
            "STR_CHAR_AT" if args.len() == 2 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let idx = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("str_char_at({s}, {idx})"))
            }
            "STR_ORD" if args.len() == 1 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("str_ord({s})"))
            }
            "STR_CONCAT" if args.len() == 2 => {
                let a = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let b = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("str_concat({a}, {b})"))
            }
            "INT_TO_STR_PAD" if args.len() == 2 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let w = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("int_to_str_pad({v}, {w})"))
            }
            "ANALOG_TO_CODE" if args.len() == 2 => {
                let src_expr = &args
                    .first()
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let dst_codec_id = match &args.get(1).map(|a| &a.value.kind) {
                    Some(ExprKind::Literal(Literal::String(s))) => s.as_str(),
                    _ => "",
                };
                // Composed cross-platform conversion: `ANALOG_TO_CODE(CODE_TO_ANALOG(val, src), dst)`
                if let ExprKind::Call {
                    callee: inner_fn,
                    args: inner_args,
                } = &src_expr.kind
                    && inner_fn == "CODE_TO_ANALOG"
                    && inner_args.len() == 2
                    && let Some(ExprKind::Literal(Literal::String(src_codec_id))) =
                        inner_args.get(1).map(|a| &a.value.kind)
                    && let (Some(src), Some(dst)) = (
                        resolve_codec(self.ctx, src_codec_id),
                        resolve_codec(self.ctx, dst_codec_id),
                    )
                    && let Ok(plan) = ReducedRationalPlan::compute(&src, &dst)
                {
                    let inner_val = self.format_expr(
                        &inner_args
                            .first()
                            .map(|a| a.value.clone())
                            .unwrap_or_else(dummy_expr),
                    )?;
                    return Ok(plan.emit_rust(&inner_val));
                }

                if let ExprKind::Ident(label) = &src_expr.kind
                    && self.hw_labels.contains(label.as_str())
                {
                    let p = self.format_var_name(label);
                    let default_adc = default_adc_codec_id(self.ctx);
                    if dst_codec_id == default_adc {
                        return Ok(format!("{p}.read_code()"));
                    }
                    if dst_codec_id == "mpy_adc_u16" {
                        return Ok(format!("{p}.read_u16()"));
                    }
                    if let (Some(src), Some(dst)) = (
                        resolve_codec(self.ctx, &default_adc),
                        resolve_codec(self.ctx, dst_codec_id),
                    ) && let Ok(plan) = ReducedRationalPlan::compute(&src, &dst)
                    {
                        return Ok(plan.emit_rust(&format!("{p}.read_code()")));
                    }
                }
                self.format_expr(src_expr)
            }
            "ADC_CODE" if args.len() == 1 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("{p}.read_code()"))
            }
            "MILLIS" if args.is_empty() => Ok("millis()".to_owned()),
            "MICROS" if args.is_empty() => Ok("micros()".to_owned()),
            "TIME_DIFF" if args.len() == 2 => {
                let a = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let b = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({a}).wrapping_sub({b})"))
            }
            "DINT_TO_REAL" | "INT_TO_REAL" | "REAL_TO_REAL" | "LREAL_TO_REAL" | "TO_REAL"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as f32)"))
            }
            "TO_LREAL" | "REAL_TO_LREAL" | "DINT_TO_LREAL" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as f64)"))
            }
            "TO_BOOL" | "BYTE_TO_BOOL" | "INT_TO_BOOL" | "DINT_TO_BOOL" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("to_bool({v})"))
            }
            "TO_SINT" | "INT_TO_SINT" | "DINT_TO_SINT" | "BYTE_TO_SINT" | "USINT_TO_SINT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as i8)"))
            }
            "TO_INT" | "SINT_TO_INT" | "USINT_TO_INT" | "BYTE_TO_INT" | "WORD_TO_INT"
            | "DINT_TO_INT" | "UINT_TO_INT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as i16)"))
            }
            "TO_USINT" | "TO_BYTE" | "SINT_TO_BYTE" | "INT_TO_BYTE" | "DINT_TO_BYTE"
            | "UINT_TO_BYTE" | "WORD_TO_BYTE" | "DWORD_TO_BYTE" | "USINT_TO_BYTE"
            | "BYTE_TO_USINT" | "INT_TO_USINT" | "DINT_TO_USINT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as u8)"))
            }
            "TO_UINT" | "TO_WORD" | "BYTE_TO_WORD" | "USINT_TO_WORD" | "INT_TO_WORD"
            | "UINT_TO_WORD" | "DINT_TO_WORD" | "DWORD_TO_WORD" | "WORD_TO_UINT"
            | "INT_TO_UINT" | "DINT_TO_UINT" | "BYTE_TO_UINT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as u16)"))
            }
            "TO_UDINT" | "TO_DWORD" | "BYTE_TO_DWORD" | "WORD_TO_DWORD" | "DINT_TO_DWORD"
            | "UDINT_TO_DWORD" | "BYTE_TO_UDINT" | "WORD_TO_UDINT" | "DINT_TO_UDINT"
            | "UINT_TO_UDINT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as u32)"))
            }
            "TO_DINT" | "REAL_TO_DINT" | "LREAL_TO_DINT" | "SINT_TO_DINT" | "INT_TO_DINT"
            | "LINT_TO_DINT" | "USINT_TO_DINT" | "UINT_TO_DINT" | "UDINT_TO_DINT"
            | "BYTE_TO_DINT" | "WORD_TO_DINT" | "DWORD_TO_DINT" | "TIME_TO_DINT"
            | "BOOL_TO_INT" | "BOOL_TO_DINT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as i32)"))
            }
            "TO_LINT" | "TO_TIME" | "INT_TO_LINT" | "DINT_TO_LINT" | "UDINT_TO_LINT"
            | "TIME_TO_LINT" | "DINT_TO_TIME" | "INT_TO_TIME" | "UDINT_TO_TIME"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as i64)"))
            }
            "TO_ULINT" | "TO_LWORD" | "DINT_TO_ULINT" | "LINT_TO_ULINT" | "UDINT_TO_ULINT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v} as u64)"))
            }
            "ABS" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v}).abs()"))
            }
            "MIN" if args.len() == 2 => {
                let a = self.format_expr(
                    &args
                        .first()
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let b = self.format_expr(
                    &args
                        .get(1)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({a}).min({b})"))
            }
            "MAX" if args.len() == 2 => {
                let a = self.format_expr(
                    &args
                        .first()
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let b = self.format_expr(
                    &args
                        .get(1)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({a}).max({b})"))
            }
            "SEL" if args.len() == 3 => {
                let cond = self.format_expr(
                    &args
                        .first()
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let in0 = self.format_expr(
                    &args
                        .get(1)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let in1 = self.format_expr(
                    &args
                        .get(2)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("if {cond} {{ {in1} }} else {{ {in0} }}"))
            }
            "CLAMP" if args.len() == 3 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let lo = self.format_expr(
                    &args
                        .get(1)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let hi = self.format_expr(
                    &args
                        .get(2)
                        .map(|x| x.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("({v}).clamp({lo}, {hi})"))
            }
            _ => {
                let params = self.fc_params.get(callee).cloned();
                Ok(format!(
                    "{callee}({})",
                    self.format_call_args_with_defaults(args, params.as_deref())?
                ))
            }
        }
    }
}

fn hardware_rust_type(kind: HardwareKind) -> &'static str {
    match kind {
        HardwareKind::DigitalOut | HardwareKind::AnalogOut | HardwareKind::BusPin => "PinOut",
        HardwareKind::DigitalIn | HardwareKind::DigitalBidirectional => "PinIn",
        HardwareKind::AnalogIn => "AdcPin",
        HardwareKind::PwmOut => "PwmPin",
    }
}

fn format_hardware_ctor(hw: &HardwareBinding) -> String {
    let variant = port_to_pin_id_variant(&hw.pin);
    match hw.kind {
        HardwareKind::DigitalOut | HardwareKind::AnalogOut | HardwareKind::BusPin => {
            format!("PinOut::new(PinId::{variant})")
        }
        HardwareKind::DigitalIn | HardwareKind::DigitalBidirectional => {
            let pull_s = match hw.pull {
                PullMode::None => "Pull::None",
                PullMode::PullUp => "Pull::Up",
                PullMode::PullDown => "Pull::Down",
            };
            format!("PinIn::new(PinId::{variant}, {pull_s})")
        }
        HardwareKind::AnalogIn => format!("AdcPin::new(PinId::{variant})"),
        HardwareKind::PwmOut => format!("PwmPin::new(PinId::{variant})"),
    }
}

/// Escapes reserved Rust keywords and primitive type names deterministically
/// (`char` -> `char_`, `match` -> `match_`, `type` -> `type_`).
fn escape_rust_ident(name: &str) -> String {
    let is_reserved = matches!(
        name,
        "as" | "async"
            | "await"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "yield"
            | "bool"
            | "char"
            | "str"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f32"
            | "f64"
    );
    if is_reserved {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

fn collect_inout_names(params: &[ParamDecl]) -> BTreeSet<String> {
    params
        .iter()
        .filter(|p| matches!(p.direction, ParamDirection::InOut | ParamDirection::Out))
        .map(|p| p.name.clone())
        .collect()
}

fn standard_fb_param_order(fb_kind: &FbKind) -> Option<&'static [&'static str]> {
    match fb_kind {
        FbKind::Ton | FbKind::Tof | FbKind::Tp => Some(&["IN", "PT"]),
        FbKind::Ctu => Some(&["CU", "R", "PV"]),
        FbKind::Ctd => Some(&["CD", "LD", "PV"]),
        FbKind::Ctud => Some(&["CU", "CD", "R", "LD", "PV"]),
        FbKind::RTrig | FbKind::FTrig => Some(&["CLK"]),
        FbKind::Sr => Some(&["S1", "R"]),
        FbKind::Rs => Some(&["S", "R1"]),
        FbKind::UartSend
        | FbKind::UartRecv
        | FbKind::I2cXfer
        | FbKind::SpiXfer
        | FbKind::MbClient
        | FbKind::MbServer
        | FbKind::User { .. } => None,
    }
}

fn format_param_list(params: &[ParamDecl], include_self: bool) -> String {
    let mut parts = Vec::new();
    if include_self {
        parts.push("&mut self".to_owned());
    }
    for p in params {
        let ty_s = format_type_ref(&p.ty);
        if matches!(p.direction, ParamDirection::InOut | ParamDirection::Out) {
            parts.push(format!("{}: &mut {ty_s}", escape_rust_ident(&p.name)));
        } else {
            parts.push(format!("{}: {ty_s}", escape_rust_ident(&p.name)));
        }
    }
    parts.join(", ")
}

fn format_ret_clause(ty: &TypeRef) -> String {
    if matches!(ty, TypeRef::Void) {
        String::new()
    } else {
        format!(" -> {}", format_type_ref(ty))
    }
}

fn format_scalar_type(s: &ScalarType) -> &'static str {
    match s {
        ScalarType::Bool => "bool",
        ScalarType::Sint => "i8",
        ScalarType::Int => "i16",
        ScalarType::Dint | ScalarType::Analog | ScalarType::Duty | ScalarType::Code { .. } => "i32",
        ScalarType::Lint => "i64",
        ScalarType::Time => "TimeUs",
        ScalarType::Usint | ScalarType::Byte => "u8",
        ScalarType::Uint | ScalarType::Word => "u16",
        ScalarType::Udint | ScalarType::Dword => "u32",
        ScalarType::Ulint | ScalarType::Lword => "u64",
        ScalarType::Real => "f32",
        ScalarType::Lreal => "f64",
        ScalarType::String { .. } => "String",
        ScalarType::Template => "Template",
    }
}

fn format_type_ref(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Void => "()".to_owned(),
        TypeRef::Scalar { ty: s } => format_scalar_type(s).to_owned(),
        TypeRef::Array { elem, len } => format!("[{}; {len}]", format_type_ref(elem)),
        TypeRef::Named { name } => name.clone(),
        TypeRef::Fb { fb_kind } => match fb_kind {
            FbKind::User { fb_name } => fb_name.clone(),
            FbKind::Ton => "TON".to_owned(),
            FbKind::Tof => "TOF".to_owned(),
            FbKind::Tp => "TP".to_owned(),
            FbKind::Ctu => "CTU".to_owned(),
            FbKind::Ctd => "CTD".to_owned(),
            FbKind::Ctud => "CTUD".to_owned(),
            FbKind::RTrig => "R_TRIG".to_owned(),
            FbKind::FTrig => "F_TRIG".to_owned(),
            FbKind::Sr => "SR".to_owned(),
            FbKind::Rs => "RS".to_owned(),
            FbKind::UartSend => "UART_SEND".to_owned(),
            FbKind::UartRecv => "UART_RECV".to_owned(),
            FbKind::I2cXfer => "I2C_XFER".to_owned(),
            FbKind::SpiXfer => "SPI_XFER".to_owned(),
            FbKind::MbClient => "MB_CLIENT".to_owned(),
            FbKind::MbServer => "MB_SERVER".to_owned(),
        },
    }
}

fn default_value_for_type(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Scalar { ty: ScalarType::Template } => "Template::default()".to_owned(),
        TypeRef::Scalar {
            ty: ScalarType::Bool,
        } => "false".to_owned(),
        TypeRef::Scalar {
            ty: ScalarType::Real | ScalarType::Lreal,
        } => "0.0".to_owned(),
        TypeRef::Scalar {
            ty: ScalarType::String { .. },
        } => "String::new()".to_owned(),
        TypeRef::Array { elem, len } => format!("[{}; {len}]", default_value_for_type(elem)),
        TypeRef::Fb { .. } => format!("{}::default()", format_type_ref(ty)),
        TypeRef::Named { name } => format!("{name}::default()"),
        TypeRef::Void
        | TypeRef::Scalar {
            ty:
                ScalarType::Sint
                | ScalarType::Int
                | ScalarType::Dint
                | ScalarType::Lint
                | ScalarType::Usint
                | ScalarType::Uint
                | ScalarType::Udint
                | ScalarType::Ulint
                | ScalarType::Byte
                | ScalarType::Word
                | ScalarType::Dword
                | ScalarType::Lword
                | ScalarType::Time
                | ScalarType::Analog
                | ScalarType::Duty
                | ScalarType::Code { .. },
        } => "0".to_owned(),
    }
}

fn format_literal(lit: &Literal) -> String {
    match lit {
        Literal::Bool(true) => "true".to_owned(),
        Literal::Bool(false) => "false".to_owned(),
        Literal::Int(n) => n.to_string(),
        Literal::Float(v) => {
            let s = format!("{v}");
            if s.contains('.') || s.contains('e') || s.contains('E') {
                s
            } else {
                format!("{s}.0")
            }
        }
        Literal::TimeUs(us) => us.to_string(),
        Literal::String(s) => format!("\"{}\"", escape_rust_string(s)),
    }
}

fn escape_rust_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            other => out.push(other),
        }
    }
    out
}

fn unwrap_pwm_code_chain(expr: &Expr) -> Option<(&Expr, &str)> {
    let ExprKind::Call {
        callee: outer,
        args: outer_args,
    } = &expr.kind
    else {
        return None;
    };
    if outer != "ANALOG_TO_DUTY" {
        return None;
    }
    let inner = &outer_args.first()?.value;
    let ExprKind::Call {
        callee: mid,
        args: mid_args,
    } = &inner.kind
    else {
        return None;
    };
    if mid != "CODE_TO_ANALOG" {
        return None;
    }
    let val_expr = &mid_args.first()?.value;
    let ExprKind::Literal(Literal::String(codec_id)) = &mid_args.get(1)?.value.kind else {
        return None;
    };
    Some((val_expr, codec_id.as_str()))
}

fn dummy_expr() -> Expr {
    Expr::new(ExprKind::Literal(Literal::Int(0)), Span::default())
}

fn collect_written_var_names(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for st in stmts {
        match &st.kind {
            StmtKind::Assign { target, .. } => {
                if let LValue::Var { name, .. } = target {
                    out.insert(name.clone());
                }
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_written_var_names(then_body, out);
                for arm in elif_arms {
                    collect_written_var_names(&arm.body, out);
                }
                collect_written_var_names(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_written_var_names(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_written_var_names(&c.body, out);
                }
                if let Some(d) = default {
                    collect_written_var_names(d, out);
                }
            }
            StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn collect_for_counter_names(stmts: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_for_counter_names_rec(stmts, &mut out);
    out
}

fn collect_for_counter_names_rec(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for st in stmts {
        match &st.kind {
            StmtKind::For { counter, body, .. } => {
                out.insert(counter.clone());
                collect_for_counter_names_rec(body, out);
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_for_counter_names_rec(then_body, out);
                for a in elif_arms {
                    collect_for_counter_names_rec(&a.body, out);
                }
                collect_for_counter_names_rec(else_body, out);
            }
            StmtKind::While { body, .. } => collect_for_counter_names_rec(body, out),
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_for_counter_names_rec(&c.body, out);
                }
                if let Some(d) = default {
                    collect_for_counter_names_rec(d, out);
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Foreign { .. } => {}
        }
    }
}
