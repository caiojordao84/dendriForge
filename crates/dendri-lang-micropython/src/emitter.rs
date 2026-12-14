//! Canonical lossless MicroPython Wave 2 emitter (`docs/lbc/micropython.md`).
//!
//! Guarantees:
//! - Zero banned machine magic comments (`ADR-020`).
//! - Never emits `ASL_ANALOG_FULL_SCALE` (`M = 10^9`); cross-board ADC/PWM conversions use
//!   [`dendri_frontend_core::ReducedRationalPlan::emit_micropython`].
//! - Preserves all `ADR-027` verbatim comments (`C1–C5`) and enforces cross-language `Foreign`
//!   export gating (`ERR_FOREIGN_EXPORT_BLOCKED` / `--allow-foreign`).
//! - Emits directly executable MicroPython / Python 3 code (automatic `global` declarations for
//!   mutated module variables, clean `machine.Pin`/`ADC`/`PWM` bindings, and `asl-oop@1` classes).

use crate::board_pins::{
    default_mpy_adc_u16_codec_id, default_mpy_pwm_u16_codec_id, default_raw_adc_codec_id,
    port_to_mpy_pin_arg, resolve_codec,
};
use dendri_ast::{
    BinaryOp, CallArg, CasePattern, Comment, CommentAnchor,
    CommentPlacement as AstCommentPlacement, DataDecl, Expr, ExprKind, FbKind, ForeignFidelity,
    HardwareBinding, HardwareKind, InterruptEdge, LValue, Literal, NodeId, ObKind, ParamDecl, Pou,
    PouBody, PouKind, PullMode, ScalarType, Stmt, StmtKind, StorageScope, TypeDecl, TypeRef,
    UnaryOp,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, CommentPlacement, ForeignExportDecision, ForeignLevel,
    ForeignSite, LanguageId, ReducedRationalPlan, check_foreign_export,
    check_program_foreign_export, relocate_inner_comments, render_comment_for_language,
    restore_eol,
};
use dendri_span::{Diagnostic, ErrorCode, Span};
use std::collections::{BTreeMap, BTreeSet};

/// Emits canonical MicroPython source text + non-fatal diagnostics from a [`BoardProgramBundle`].
pub(crate) fn emit_micropython(
    bundle: &BoardProgramBundle,
    ctx: &BoardContext,
) -> Result<(String, Vec<Diagnostic>), Vec<Diagnostic>> {
    check_program_foreign_export(&bundle.program, LanguageId::Micropython, ctx)?;

    let (projected_comments, mut diags) = relocate_inner_comments(
        &bundle.comments,
        LanguageId::Micropython,
        Some(&ctx.board_id),
    );

    let mut emitter = MpyEmitter::new(bundle, projected_comments, ctx);
    if let Some(period) = ctx.scan_period_us
        && let Some(dt) = emitter
            .sfc_state
            .iter_mut()
            .find(|decl| decl.name == "sfc_scan_dt")
    {
        let Some(us) = i64::try_from(period).ok().filter(|v| *v > 0) else {
            return Err(vec![
                Diagnostic::new(
                    ErrorCode::ErrUnsupportedCapability,
                    "SFC scan period must be positive and fit in TIME",
                )
                .with_board_id(&ctx.board_id),
            ]);
        };
        dt.initial = Some(Expr::new(ExprKind::Literal(Literal::TimeUs(us)), dt.span));
    }
    let mut raw = emitter.emit_program()?;
    let mut helpers = String::new();
    for (used, name, definition) in [
        (
            emitter.trunc_div,
            crate::arithmetic::TRUNC_DIV,
            crate::arithmetic::DIV_DEFINITION,
        ),
        (
            emitter.trunc_mod,
            crate::arithmetic::TRUNC_MOD,
            crate::arithmetic::MOD_DEFINITION,
        ),
        (
            program_uses_any_callee(&bundle.program, &["TIME_DIFF"]),
            crate::arithmetic::TIME_DIFF,
            crate::arithmetic::TIME_DIFF_DEFINITION,
        ),
    ]
    .into_iter()
    .chain(
        crate::iec::BLOCKS
            .iter()
            .chain(crate::iec::FUNCTIONS)
            .map(|&(name, definition)| (emitter.iec_helpers.contains(name), name, definition)),
    ) {
        if !used {
            continue;
        }
        let program = &bundle.program;
        let conflicts = program.hardware.iter().any(|binding| binding.label == name)
            || program.data.iter().any(|decl| decl.name == name)
            || program.pous.iter().any(|pou| {
                pou.name == name
                    || pou.locals.iter().any(|decl| decl.name == name)
                    || pou.params.iter().any(|decl| decl.name == name)
            })
            || program.types.iter().any(|decl| match decl {
                TypeDecl::Struct { name: declared, .. }
                | TypeDecl::Enum { name: declared, .. }
                | TypeDecl::Interface { name: declared, .. }
                | TypeDecl::Foreign {
                    name: Some(declared),
                    ..
                } => declared == name,
                TypeDecl::Extends { .. }
                | TypeDecl::Implements { .. }
                | TypeDecl::Foreign { name: None, .. } => false,
            });
        if conflicts {
            return Err(vec![
                Diagnostic::new(
                    ErrorCode::ErrUnsupportedCapability,
                    format!("MicroPython export reserves `{name}` for runtime support"),
                )
                .with_board_id(&ctx.board_id),
            ]);
        }
        helpers.push_str(definition);
        helpers.push('\n');
    }
    raw.insert_str(0, &helpers);
    diags.extend(emitter.diagnostics);

    let final_code = restore_eol(&raw, bundle.presentation.eol_style);
    Ok((final_code, diags))
}

struct MpyEmitter<'a> {
    bundle: &'a BoardProgramBundle,
    ctx: &'a BoardContext,
    diagnostics: Vec<Diagnostic>,
    leading_by_node: BTreeMap<NodeId, Vec<Comment>>,
    trailing_by_node: BTreeMap<NodeId, Vec<Comment>>,
    board_headers: Vec<Comment>,
    board_footers: Vec<Comment>,
    global_names: BTreeSet<String>,
    sfc_state: Vec<DataDecl>,
    hw_labels: BTreeSet<String>,
    hw_kinds: BTreeMap<String, HardwareKind>,
    in_method_owner: Option<String>,
    iec_helpers: BTreeSet<String>,
    trunc_div: bool,
    trunc_mod: bool,
}

impl<'a> MpyEmitter<'a> {
    fn new(bundle: &'a BoardProgramBundle, comments: Vec<Comment>, ctx: &'a BoardContext) -> Self {
        let mut leading_by_node: BTreeMap<NodeId, Vec<Comment>> = BTreeMap::new();
        let mut trailing_by_node: BTreeMap<NodeId, Vec<Comment>> = BTreeMap::new();
        let mut board_headers = Vec::new();
        let mut board_footers = Vec::new();

        // F0 text already contains its own inline and indented comments. Keep their ASL
        // records, but do not print a second copy at the following declaration or EOF.
        let mut embedded = BTreeMap::<String, usize>::new();
        for decl in &bundle.program.types {
            if let TypeDecl::Foreign { language, text, .. } = decl
                && language == LanguageId::Micropython.as_str()
                && text.contains('#')
                && let Ok(lexed) = crate::lexer::lex_micropython(text)
            {
                for comment in lexed.comments {
                    *embedded.entry(comment.text).or_default() += 1;
                }
            }
        }
        for c in comments {
            if let Some(count) = embedded.get_mut(&c.text)
                && *count > 0
            {
                *count = count.saturating_sub(1);
                continue;
            }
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

        let sfc_state: Vec<DataDecl> = bundle
            .program
            .pous
            .iter()
            .filter_map(|pou| match &pou.body {
                PouBody::Chart(chart) => Some(dendri_lang_sfc::project_chart_state_decls(chart)),
                PouBody::Statements(_) | PouBody::Network(_) => None,
            })
            .flatten()
            .collect();
        let global_names: BTreeSet<String> = bundle
            .program
            .data
            .iter()
            .filter(|d| d.scope != StorageScope::Const)
            .map(|d| d.name.clone())
            .chain(sfc_state.iter().map(|d| d.name.clone()))
            .collect();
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

        Self {
            bundle,
            ctx,
            diagnostics: Vec::new(),
            leading_by_node,
            trailing_by_node,
            board_headers,
            board_footers,
            global_names,
            sfc_state,
            hw_labels,
            hw_kinds,
            in_method_owner: None,
            iec_helpers: BTreeSet::new(),
            trunc_div: false,
            trunc_mod: false,
        }
    }

    fn render_comment_lines(&mut self, c: &Comment, indent: &str, out: &mut String) {
        let placement = CommentPlacement::from_comment(c).unwrap_or(CommentPlacement::Leading);
        let rendered = render_comment_for_language(
            LanguageId::Micropython,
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
                    // Prevent `merge_contiguous_leading_comments` from fusing distinct comments.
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
                LanguageId::Micropython,
                &c.text,
                c.origin.style,
                CommentPlacement::Trailing,
                self.ctx,
            );
            self.diagnostics.extend(rendered.diagnostics);
            out.push_str("  ");
            out.push_str(rendered.rendered.lines().next().unwrap_or(""));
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

        let mut foreign_texts: Vec<&str> = prog
            .types
            .iter()
            .filter_map(|t| match t {
                TypeDecl::Foreign { text, .. } => Some(text.as_str()),
                TypeDecl::Struct { .. }
                | TypeDecl::Enum { .. }
                | TypeDecl::Interface { .. }
                | TypeDecl::Implements { .. }
                | TypeDecl::Extends { .. } => None,
            })
            .collect();
        for pou in &prog.pous {
            if let PouBody::Statements(stmts) = &pou.body {
                collect_foreign_stmt_texts(stmts, &mut foreign_texts);
            }
        }

        // 2. Determine minimal idiomatic imports (including machine/time symbols used inside
        //    same-language Foreign driver blocks so re-emitted MicroPython stays runnable without
        //    polluting ASL IR with `TypeDecl::Foreign` import lines).
        let mut foreign_names = BTreeSet::new();
        for text in &foreign_texts {
            if let Ok(lexed) = crate::lexer::lex_micropython(text) {
                let mut after_dot = false;
                for token in lexed.tokens {
                    if !after_dot && let crate::lexer::TokenKind::Ident(name) = &token.kind {
                        foreign_names.insert(name.clone());
                    }
                    after_dot = matches!(token.kind, crate::lexer::TokenKind::Dot);
                }
            }
        }
        let mut machine_syms: Vec<&'static str> = Vec::new();
        let has_pin = prog.hardware.iter().any(|h| {
            matches!(
                h.kind,
                HardwareKind::DigitalIn
                    | HardwareKind::DigitalOut
                    | HardwareKind::DigitalBidirectional
                    | HardwareKind::AnalogIn
                    | HardwareKind::PwmOut
            )
        }) || program_uses_any_callee(
            prog,
            &[
                "PIN_CONFIG",
                "DIGITAL_READ",
                "DIGITAL_WRITE",
                "PWM_SET_FREQ",
                "PWM_WRITE_U16",
                "ADC_READ_U16",
                "PULSE_IN_US",
                "I2C_INIT",
                "IRQ_ATTACH",
            ],
        ) || foreign_names.contains("Pin");
        let has_adc = prog
            .hardware
            .iter()
            .any(|h| h.kind == HardwareKind::AnalogIn)
            || program_uses_any_callee(prog, &["ADC_READ_U16"])
            || foreign_names.contains("ADC");
        let has_pwm = prog.hardware.iter().any(|h| h.kind == HardwareKind::PwmOut)
            || program_uses_any_callee(prog, &["PWM_SET_FREQ", "PWM_WRITE_U16"])
            || foreign_names.contains("PWM");
        let has_i2c = program_uses_any_callee(prog, &["I2C_INIT"]) || foreign_names.contains("I2C");
        let has_pulse = program_uses_any_callee(prog, &["PULSE_IN_US"])
            || foreign_names.contains("time_pulse_us");
        if has_pin {
            machine_syms.push("Pin");
        }
        if has_adc {
            machine_syms.push("ADC");
        }
        if has_pwm {
            machine_syms.push("PWM");
        }
        if has_i2c {
            machine_syms.push("I2C");
        }
        if has_pulse {
            machine_syms.push("time_pulse_us");
        }
        for name in [
            "SPI",
            "UART",
            "RTC",
            "Timer",
            "WDT",
            "disable_irq",
            "enable_irq",
        ] {
            if foreign_names.contains(name) {
                machine_syms.push(name);
            }
        }
        for name in ["machine", "micropython"] {
            if foreign_names.contains(name) {
                out.push_str(&format!("import {name}\n"));
            }
        }
        if !machine_syms.is_empty() {
            out.push_str(&format!(
                "from machine import {}\n",
                machine_syms.join(", ")
            ));
        }

        let has_foreign_time_import = foreign_texts.iter().any(|t| {
            let trimmed = t.trim();
            trimmed == "import time"
                || trimmed == "import utime"
                || trimmed.starts_with("from time import ")
                || trimmed.starts_with("from utime import ")
        });
        let foreign_uses_time = foreign_names.contains("time") || foreign_names.contains("utime");
        let foreign_uses_bare_sleep_ms = foreign_names.contains("sleep_ms");
        let foreign_uses_bare_sleep_us = foreign_names.contains("sleep_us");
        let needs_time = !has_foreign_time_import
            && (foreign_uses_time
                || program_uses_any_callee(
                    prog,
                    &["WAIT_TIME", "WAIT_TIME_US", "MILLIS", "MICROS", "TIME_DIFF"],
                ));
        if needs_time {
            out.push_str("import time\n");
        }
        if !has_foreign_time_import && (foreign_uses_bare_sleep_ms || foreign_uses_bare_sleep_us) {
            let mut time_fns = Vec::new();
            if foreign_uses_bare_sleep_ms {
                time_fns.push("sleep_ms");
            }
            if foreign_uses_bare_sleep_us {
                time_fns.push("sleep_us");
            }
            out.push_str(&format!("from time import {}\n", time_fns.join(", ")));
        }

        let needs_math = program_uses_any_callee(
            prog,
            &["SIN", "COS", "TAN", "SQRT", "EXP", "LN", "FLOOR", "CEIL"],
        );
        if needs_math {
            out.push_str("import math\n");
        }

        let mut typing_syms = Vec::new();
        if prog.data.iter().any(|d| d.scope == StorageScope::Const)
            || prog
                .pous
                .iter()
                .any(|p| p.locals.iter().any(|l| l.scope == StorageScope::Const))
        {
            typing_syms.push("Final");
        }
        let needs_protocol = prog
            .types
            .iter()
            .any(|t| matches!(t, TypeDecl::Interface { .. }));
        if !typing_syms.is_empty() {
            out.push_str(&format!("from typing import {}\n", typing_syms.join(", ")));
        }
        if needs_protocol {
            // ASL checks interface conformance statically. The emitted class only needs
            // a native base at runtime, including on MicroPython without typing.
            out.push_str("from builtins import object as Protocol\n");
        }
        if prog.template_type_span().is_some() || program_uses_any_callee(prog, &["TEMPLATE"]) {
            out.push_str("from string.templatelib import Template, Interpolation\n");
        }
        if prog
            .types
            .iter()
            .any(|t| matches!(t, TypeDecl::Struct { .. }))
        {
            out.push_str("from dataclasses import dataclass\n");
        }
        if prog
            .types
            .iter()
            .any(|t| matches!(t, TypeDecl::Enum { .. }))
        {
            out.push_str("from enum import IntEnum\n");
        }

        // Emit local project module imports (`project.<mod>`) when not already preserved verbatim
        // inside a `TypeDecl::Foreign` import declaration.
        for imp in &prog.imports {
            let Some(local_mod) = imp.strip_prefix("project.") else {
                continue;
            };
            let already_verbatim = foreign_texts.iter().any(|t| {
                let trimmed = t.trim();
                let mod_leaf = local_mod.rsplit('.').next().unwrap_or(local_mod);
                trimmed.starts_with(&format!("import {local_mod}"))
                    || trimmed.starts_with(&format!("from {local_mod} import "))
                    || trimmed.starts_with(&format!("from {mod_leaf} import "))
            });
            if already_verbatim {
                continue;
            }
            if let Some(mdecl) = prog.modules.iter().find(|m| m.name == local_mod)
                && !mdecl.exports.is_empty()
            {
                out.push_str(&format!(
                    "from {local_mod} import {}\n",
                    mdecl.exports.join(", ")
                ));
            } else if let Some(sib) = self
                .ctx
                .sibling_modules
                .iter()
                .find(|m| m.name == local_mod)
                && !sib.exports.is_empty()
            {
                out.push_str(&format!(
                    "from {local_mod} import {}\n",
                    sib.exports.join(", ")
                ));
            } else {
                out.push_str(&format!("from {local_mod} import *\n"));
            }
        }

        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }

        // 3. Hardware bindings (Board I/O Tag Table -> machine.Pin / ADC / PWM)
        for hw in &prog.hardware {
            self.emit_hardware_binding(hw, &mut out);
        }
        if !prog.hardware.is_empty() {
            out.push('\n');
        }

        // 4. Types (Interfaces, Structs, Enums, Foreign)
        let mut implements_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut extends_map: BTreeMap<String, String> = BTreeMap::new();
        for td in &prog.types {
            match td {
                TypeDecl::Implements {
                    fb_name,
                    interfaces,
                    ..
                } => {
                    implements_map
                        .entry(fb_name.clone())
                        .or_default()
                        .extend(interfaces.iter().cloned());
                }
                TypeDecl::Extends {
                    fb_name, base_fb, ..
                } => {
                    extends_map.insert(fb_name.clone(), base_fb.clone());
                }
                TypeDecl::Struct { .. }
                | TypeDecl::Enum { .. }
                | TypeDecl::Interface { .. }
                | TypeDecl::Foreign { .. } => {}
            }
        }
        // A Python module can interleave classes, globals and functions. Keep the
        // parse order when available (also after TOML removes source spans). For
        // other languages use dependency order: types, classes, globals, functions.
        let mut items = Vec::new();
        for (idx, td) in prog.types.iter().enumerate() {
            let next_is_single_line_foreign = prog.types.get(idx.saturating_add(1)).is_some_and(
                |next| matches!(next, TypeDecl::Foreign { text, .. } if !text.contains('\n')),
            );
            let mut text = String::new();
            self.emit_type_decl(td, next_is_single_line_foreign, &mut text)?;
            items.push((crate::project::type_decl_id(td), text));
        }

        let mut methods_by_fb: BTreeMap<String, Vec<&Pou>> = BTreeMap::new();
        for pou in &prog.pous {
            if let PouKind::Method { owner_fb, .. } = &pou.kind {
                methods_by_fb.entry(owner_fb.clone()).or_default().push(pou);
            }
        }
        for pou in &prog.pous {
            if matches!(pou.kind, PouKind::Fb) {
                let base_fb = extends_map.get(&pou.name).map(String::as_str);
                let ifaces = implements_map.get(&pou.name).cloned().unwrap_or_default();
                let methods = methods_by_fb.get(&pou.name).cloned().unwrap_or_default();
                let mut text = String::new();
                let python_constructor = foreign_names.contains(&pou.name)
                    && base_fb.is_none()
                    && !prog
                        .data
                        .iter()
                        .chain(prog.pous.iter().flat_map(|p| &p.locals))
                        .any(|decl| {
                            matches!(&decl.ty, TypeRef::Fb {
                                fb_kind: FbKind::User { fb_name }
                            } if fb_name == &pou.name)
                        });
                self.emit_fb_class(
                    pou,
                    base_fb,
                    &ifaces,
                    &methods,
                    python_constructor,
                    &mut text,
                )?;
                items.push((&pou.id, text));
            }
        }
        let state = std::mem::take(&mut self.sfc_state);
        for decl in prog.data.iter().chain(&state) {
            let mut text = String::new();
            self.emit_data_decl(decl, "", &mut text)?;
            items.push((&decl.id, text));
        }

        let mut irq_registrations: Vec<(String, InterruptEdge, String)> = Vec::new();
        for pou in &prog.pous {
            let is_isr = match &pou.kind {
                PouKind::Fb | PouKind::Method { .. } => continue,
                PouKind::Ob {
                    ob:
                        ObKind::HwInt {
                            pin_label, edge, ..
                        },
                } => {
                    let resolved_label = prog
                        .hardware
                        .iter()
                        .find(|h| h.label == *pin_label || h.pin == *pin_label)
                        .map_or_else(|| pin_label.clone(), |h| h.label.clone());
                    irq_registrations.push((resolved_label, *edge, pou.name.clone()));
                    true
                }
                PouKind::Ob { .. } | PouKind::Fc { .. } => false,
            };
            let mut text = String::new();
            self.emit_pou_function(pou, is_isr, &mut text)?;
            items.push((&pou.id, text));
        }
        let ordinal = |id: &NodeId| id.as_str().rsplit_once("mpy_")?.1.parse::<u64>().ok();
        // Synthesized startup is inserted before main even though its ID is
        // allocated last. In that case the POU vector is the authoritative order.
        if items.iter().all(|(id, _)| ordinal(id).is_some())
            && prog
                .pous
                .iter()
                .filter(|p| !matches!(p.kind, PouKind::Method { .. }))
                .map(|p| ordinal(&p.id))
                .is_sorted()
        {
            items.sort_by_key(|(id, _)| ordinal(id));
        }
        for (_, text) in items {
            if (text.starts_with("class ") || text.starts_with("def "))
                && !out.is_empty()
                && !out.ends_with("\n\n")
            {
                out.push('\n');
            }
            out.push_str(&text);
        }

        // 8. Emit `pin.irq(...)` bindings after handler definitions
        for (pin_label, edge, handler) in irq_registrations {
            let trig = match edge {
                InterruptEdge::Rising => "Pin.IRQ_RISING",
                InterruptEdge::Falling => "Pin.IRQ_FALLING",
                InterruptEdge::Change => "Pin.IRQ_CHANGE",
                InterruptEdge::Low | InterruptEdge::High => "Pin.IRQ_RISING",
            };
            out.push_str(&format!(
                "{pin_label}.irq(trigger={trig}, handler={handler})\n"
            ));
        }

        // 9. Any trailing/remaining comments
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

    fn emit_hardware_binding(&mut self, hw: &HardwareBinding, out: &mut String) {
        self.emit_leading(&hw.id, "", out);
        let pin_arg = port_to_mpy_pin_arg(&hw.pin);
        let decl = match hw.kind {
            HardwareKind::DigitalOut => format!("{} = Pin({pin_arg}, Pin.OUT)", hw.label),
            HardwareKind::DigitalIn | HardwareKind::DigitalBidirectional => match hw.pull {
                PullMode::PullUp => format!("{} = Pin({pin_arg}, Pin.IN, Pin.PULL_UP)", hw.label),
                PullMode::PullDown => {
                    format!("{} = Pin({pin_arg}, Pin.IN, Pin.PULL_DOWN)", hw.label)
                }
                PullMode::None => format!("{} = Pin({pin_arg}, Pin.IN)", hw.label),
            },
            HardwareKind::AnalogIn => format!("{} = ADC(Pin({pin_arg}))", hw.label),
            HardwareKind::PwmOut => format!("{} = PWM(Pin({pin_arg}), freq=1000)", hw.label),
            HardwareKind::AnalogOut | HardwareKind::BusPin => {
                format!("{} = Pin({pin_arg}, Pin.OUT)", hw.label)
            }
        };
        let trail = self.format_trailing(&hw.id);
        out.push_str(&decl);
        out.push_str(&trail);
        out.push('\n');
    }

    fn emit_type_decl(
        &mut self,
        td: &TypeDecl,
        next_is_single_line_foreign: bool,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        match td {
            TypeDecl::Implements { .. } | TypeDecl::Extends { .. } => Ok(()),
            TypeDecl::Interface {
                id,
                name,
                extends,
                methods,
                ..
            } => {
                self.emit_leading(id, "", out);
                let mut bases = extends.clone();
                bases.push("Protocol".to_owned());
                let trail = self.format_trailing(id);
                out.push_str(&format!("class {name}({}):{trail}\n", bases.join(", ")));
                if methods.is_empty() {
                    out.push_str("    pass\n\n");
                } else {
                    for m in methods {
                        let ps = format_param_list(&m.params, true);
                        let ret = format_type_ref(&m.return_type);
                        out.push_str(&format!("    def {}({ps}) -> {ret}: ...\n", m.name));
                    }
                    out.push('\n');
                }
                Ok(())
            }
            TypeDecl::Struct {
                id, name, fields, ..
            } => {
                self.emit_leading(id, "", out);
                out.push_str("@dataclass\n");
                let trail = self.format_trailing(id);
                out.push_str(&format!("class {name}:{trail}\n"));
                if fields.is_empty() {
                    out.push_str("    pass\n\n");
                } else {
                    for f in fields {
                        let ty = format_type_ref(&f.ty);
                        let dv = default_value_for_type(&f.ty);
                        out.push_str(&format!("    {}: {ty} = {dv}\n", escape_py_ident(&f.name)));
                    }
                    out.push('\n');
                }
                Ok(())
            }
            TypeDecl::Enum {
                id, name, variants, ..
            } => {
                self.emit_leading(id, "", out);
                let trail = self.format_trailing(id);
                out.push_str(&format!("class {name}(IntEnum):{trail}\n"));
                if variants.is_empty() {
                    out.push_str("    pass\n\n");
                } else {
                    for v in variants {
                        out.push_str(&format!("    {} = {}\n", v.name, v.value));
                    }
                    out.push('\n');
                }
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
                match check_foreign_export(&site, LanguageId::Micropython, self.ctx)
                    .map_err(|d| vec![d])?
                {
                    ForeignExportDecision::VerbatimSameLanguage(raw) => {
                        let is_single_line = !raw.contains('\n');
                        out.push_str(&raw);
                        out.push('\n');
                        if !(is_single_line && next_is_single_line_foreign) {
                            out.push('\n');
                        }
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

    fn emit_fb_class(
        &mut self,
        fb: &Pou,
        base_fb: Option<&str>,
        interfaces: &[String],
        methods: &[&Pou],
        python_constructor: bool,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&fb.id, "", out);
        let trail = self.format_trailing(&fb.id);
        let mut bases: Vec<String> = Vec::new();
        if let Some(base) = base_fb {
            bases.push(base.to_owned());
        }
        bases.extend(interfaces.iter().cloned());
        if bases.is_empty() {
            out.push_str(&format!("class {}:{trail}\n", fb.name));
        } else {
            out.push_str(&format!(
                "class {}({}):{trail}\n",
                fb.name,
                bases.join(", ")
            ));
        }

        let const_locals: Vec<&DataDecl> = fb
            .locals
            .iter()
            .filter(|l| l.scope == StorageScope::Const)
            .collect();
        let var_locals: Vec<&DataDecl> = fb
            .locals
            .iter()
            .filter(|l| l.scope != StorageScope::Const)
            .collect();

        let mut emitted_any = false;
        if !const_locals.is_empty() {
            emitted_any = true;
            for cdecl in &const_locals {
                self.emit_data_decl(cdecl, "    ", out)?;
            }
            out.push('\n');
        }
        // Python callers in preserved source pass constructor arguments directly.
        // Reunite a field-only initializer with its signature when there is no
        // statically allocated instance needing the two-step ASL init protocol.
        let constructor = python_constructor
            && methods.iter().any(|m| {
                let PouBody::Statements(body) = &m.body else {
                    return false;
                };
                if m.name != "init"
                    || m.params.is_empty()
                    || !m.locals.is_empty()
                    || body.is_empty()
                    || body.len() != var_locals.len()
                {
                    return false;
                }
                body.iter().zip(&var_locals).all(|(stmt, decl)| {
                    let StmtKind::Assign {
                        target: LValue::Field { base, field, .. },
                        ..
                    } = &stmt.kind
                    else {
                        return false;
                    };
                    field == &decl.name
                        && matches!(&**base, LValue::Var {name, ..} if name == "THIS")
                })
            });
        if !var_locals.is_empty() && !constructor {
            emitted_any = true;
            out.push_str("    def __init__(self) -> None:\n");
            if base_fb.is_some() {
                out.push_str("        super().__init__()\n");
            }
            for local in &var_locals {
                self.emit_leading(&local.id, "        ", out);
                let ty = format_type_ref(&local.ty);
                let init_s = if let Some(init) = &local.initial {
                    self.format_expr(init)?
                } else {
                    self.default_initializer(&local.ty)
                };
                let ltrail = self.format_trailing(&local.id);
                out.push_str(&format!(
                    "        self.{}: {ty} = {init_s}{ltrail}\n",
                    escape_py_ident(&local.name)
                ));
            }
            out.push('\n');
        }

        let fb_stmts = self.extract_pou_stmts(fb);
        if !fb_stmts.is_empty() || !fb.params.is_empty() {
            emitted_any = true;
            // Output pins are optional at the call site. Publish them on the
            // instance so subsequent expressions can read e.g. manager.Busy.
            let mut params = fb.params.clone();
            params.sort_by_key(|p| p.direction == dendri_ast::ParamDirection::Out);
            for param in &mut params {
                if param.direction == dendri_ast::ParamDirection::Out {
                    param.default_value = Some(default_value_for_type(&param.ty));
                }
            }
            let ps = format_param_list(&params, true);
            out.push_str(&format!("    def __call__({ps}) -> None:\n"));
            let prev = self.in_method_owner.replace(fb.name.clone());
            self.emit_stmt_block(&fb_stmts, "        ", out)?;
            for param in &params {
                if param.direction == dendri_ast::ParamDirection::Out {
                    let name = escape_py_ident(&param.name);
                    out.push_str(&format!("        self.{name} = {name}\n"));
                }
            }
            self.in_method_owner = prev;
            out.push('\n');
        }

        for m in methods {
            emitted_any = true;
            self.emit_leading(&m.id, "    ", out);
            let ret = if let PouKind::Method { return_type, .. } = &m.kind {
                format_type_ref(return_type)
            } else {
                "None".to_owned()
            };
            let ps = format_param_list(&m.params, true);
            let mtrail = self.format_trailing(&m.id);
            if constructor
                && m.name == "init"
                && let PouBody::Statements(body) = &m.body
            {
                out.push_str(&format!("    def __init__({ps}) -> {ret}:{mtrail}\n"));
                for (stmt, decl) in body.iter().zip(&var_locals) {
                    if let StmtKind::Assign { value, .. } = &stmt.kind {
                        self.emit_leading(&decl.id, "        ", out);
                        let ty = format_type_ref(&decl.ty);
                        let rhs = self.format_expr(value)?;
                        let trail = self.format_trailing(&decl.id);
                        out.push_str(&format!(
                            "        self.{}: {ty} = {rhs}{trail}\n",
                            escape_py_ident(&decl.name)
                        ));
                    }
                }
                out.push('\n');
                continue;
            }
            out.push_str(&format!("    def {}({ps}) -> {ret}:{mtrail}\n", m.name));
            let prev = self.in_method_owner.replace(fb.name.clone());
            let m_stmts = self.extract_pou_stmts(m);
            let for_counters = collect_for_counter_names(&m_stmts);
            let mut body_emitted = false;
            for loc in &m.locals {
                if loc.initial.is_none()
                    && loc.scope == StorageScope::Var
                    && for_counters.contains(&loc.name)
                {
                    continue;
                }
                self.emit_data_decl(loc, "        ", out)?;
                body_emitted = true;
            }
            if !m_stmts.is_empty() {
                self.emit_stmt_block(&m_stmts, "        ", out)?;
                body_emitted = true;
            }
            if !body_emitted {
                out.push_str("        pass\n");
            }
            self.in_method_owner = prev;
            out.push('\n');
        }

        if !emitted_any {
            out.push_str("    pass\n\n");
        }
        Ok(())
    }

    fn default_initializer(&mut self, ty: &TypeRef) -> String {
        if let TypeRef::Fb { fb_kind } = ty
            && !matches!(fb_kind, FbKind::User { .. })
        {
            let name = ty.to_string();
            if crate::iec::BLOCKS.iter().any(|(block, _)| *block == name) {
                self.iec_helpers.insert(name.clone());
                if matches!(fb_kind, FbKind::Ton | FbKind::Tof | FbKind::Tp) {
                    let dt = self
                        .ctx
                        .scan_period_us
                        .unwrap_or(dendri_lang_sfc::DEFAULT_SCAN_DT_US as u64);
                    return format!("{name}({dt})");
                }
                return format!("{name}()");
            }
        }
        default_value_for_type(ty)
    }

    fn emit_data_decl(
        &mut self,
        decl: &DataDecl,
        indent: &str,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&decl.id, indent, out);
        let ty = format_type_ref(&decl.ty);
        let annotated = if decl.scope == StorageScope::Const {
            format!("Final[{ty}]")
        } else {
            ty
        };
        let init_s = if let Some(init) = &decl.initial {
            self.format_expr(init)?
        } else {
            self.default_initializer(&decl.ty)
        };
        let trail = self.format_trailing(&decl.id);
        out.push_str(&format!(
            "{indent}{}: {annotated} = {init_s}{trail}\n",
            escape_py_ident(&decl.name)
        ));
        Ok(())
    }

    fn emit_pou_function(
        &mut self,
        pou: &Pou,
        is_isr: bool,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        self.emit_leading(&pou.id, "", out);
        let fn_name = match &pou.kind {
            PouKind::Ob {
                ob: ObKind::Startup,
            } => "setup",
            PouKind::Ob { ob: ObKind::Main } => "loop",
            PouKind::Ob {
                ob: ObKind::CyclicInt { .. } | ObKind::HwInt { .. } | ObKind::CommEvent { .. },
            }
            | PouKind::Fc { .. }
            | PouKind::Fb
            | PouKind::Method { .. } => pou.name.as_str(),
        };
        let ret = if let PouKind::Fc { return_type } = &pou.kind {
            format_type_ref(return_type)
        } else {
            "None".to_owned()
        };
        let params_s = if is_isr && pou.params.is_empty() {
            "_pin".to_owned()
        } else {
            format_param_list(&pou.params, false)
        };
        let trail = self.format_trailing(&pou.id);
        out.push_str(&format!("def {fn_name}({params_s}) -> {ret}:{trail}\n"));

        let stmts = self.extract_pou_stmts(pou);
        let local_names: BTreeSet<String> = pou
            .locals
            .iter()
            .map(|l| l.name.clone())
            .chain(pou.params.iter().map(|p| p.name.clone()))
            .collect();
        let mut written_vars = BTreeSet::new();
        collect_written_vars(&stmts, &mut written_vars);
        let needed_globals: Vec<String> = written_vars
            .iter()
            .filter(|v| self.global_names.contains(*v) && !local_names.contains(*v))
            .map(|v| escape_py_ident(v))
            .collect();
        if !needed_globals.is_empty() {
            out.push_str(&format!("    global {}\n", needed_globals.join(", ")));
        }

        let for_counters = collect_for_counter_names(&stmts);
        let mut body_emitted = false;
        for loc in &pou.locals {
            if loc.initial.is_none()
                && loc.scope == StorageScope::Var
                && for_counters.contains(&loc.name)
            {
                continue;
            }
            self.emit_data_decl(loc, "    ", out)?;
            body_emitted = true;
        }
        // Declare synthesized temporary booleans for derived Ladder network projections (`ld_rail_*`)
        if matches!(pou.body, PouBody::Network(_)) {
            for tmp in &written_vars {
                if !local_names.contains(tmp)
                    && !self.global_names.contains(tmp)
                    && !self.hw_labels.contains(tmp)
                    && !for_counters.contains(tmp)
                {
                    out.push_str(&format!("    {tmp}: bool = False\n"));
                    body_emitted = true;
                }
            }
        }
        if !stmts.is_empty() {
            self.emit_stmt_block(&stmts, "    ", out)?;
            body_emitted = true;
        }
        if !body_emitted {
            out.push_str("    pass\n");
        }
        out.push('\n');
        Ok(())
    }

    fn extract_pou_stmts(&self, pou: &Pou) -> Vec<Stmt> {
        match &pou.body {
            PouBody::Statements(s) => s.clone(),
            PouBody::Network(net) => dendri_lang_ladder::project_network_to_statements(net),
            PouBody::Chart(chart) => dendri_lang_sfc::project_chart_to_statements(chart),
        }
    }

    fn emit_stmt_block(
        &mut self,
        stmts: &[Stmt],
        indent: &str,
        out: &mut String,
    ) -> Result<(), Vec<Diagnostic>> {
        if stmts.is_empty() {
            out.push_str(&format!("{indent}pass\n"));
            return Ok(());
        }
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
                    let rhs = self.format_expr(value)?;
                    let trail = self.format_trailing(&st.id);
                    out.push_str(&format!("{indent}{name}.value({rhs}){trail}\n"));
                } else {
                    let lhs = self.format_lvalue(target)?;
                    let rhs = self.format_expr(value)?;
                    let trail = self.format_trailing(&st.id);
                    out.push_str(&format!("{indent}{lhs} = {rhs}{trail}\n"));
                }
            }
            StmtKind::Call { callee, args } => {
                let line = self.format_call_stmt(callee, args)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}{line}{trail}\n"));
            }
            StmtKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let recv = self.format_lvalue(receiver)?;
                let arg_s = self.format_call_args(args)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}{recv}.{method}({arg_s}){trail}\n"));
            }
            StmtKind::FbInvoke { instance, inputs } => {
                let inst = self.format_lvalue(instance)?;
                let mut pairs = Vec::new();
                for (k, v) in inputs {
                    pairs.push(format!("{}={}", escape_py_ident(k), self.format_expr(v)?));
                }
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}{inst}({}){trail}\n", pairs.join(", ")));
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                let cond = self.format_expr(condition)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}if {cond}:{trail}\n"));
                let child = format!("{indent}    ");
                self.emit_stmt_block(then_body, &child, out)?;
                for arm in elif_arms {
                    let c = self.format_expr(&arm.condition)?;
                    out.push_str(&format!("{indent}elif {c}:\n"));
                    self.emit_stmt_block(&arm.body, &child, out)?;
                }
                if !else_body.is_empty() {
                    out.push_str(&format!("{indent}else:\n"));
                    self.emit_stmt_block(else_body, &child, out)?;
                }
            }
            StmtKind::While { condition, body } => {
                let cond = self.format_expr(condition)?;
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}while {cond}:{trail}\n"));
                let child = format!("{indent}    ");
                self.emit_stmt_block(body, &child, out)?;
            }
            StmtKind::For {
                counter,
                from,
                to,
                inclusive,
                step,
                body,
            } => {
                let s = self.format_expr(from)?;
                let e = self.format_expr(to)?;
                let stop_s = if *inclusive { format!("({e} + 1)") } else { e };
                let is_step_one = matches!(step.kind, ExprKind::Literal(Literal::Int(1)));
                let range_s = if is_step_one {
                    format!("range({s}, {stop_s})")
                } else {
                    format!("range({s}, {stop_s}, {})", self.format_expr(step)?)
                };
                let trail = self.format_trailing(&st.id);
                let cnt = escape_py_ident(counter);
                out.push_str(&format!("{indent}for {cnt} in {range_s}:{trail}\n"));
                let child = format!("{indent}    ");
                self.emit_stmt_block(body, &child, out)?;
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                let scrut = self.format_expr(scrutinee)?;
                let child = format!("{indent}    ");
                for (idx, case) in cases.iter().enumerate() {
                    let mut conds = Vec::new();
                    for pat in &case.patterns {
                        match pat {
                            CasePattern::Value(v) => {
                                conds.push(format!("({scrut} == {})", self.format_expr(v)?));
                            }
                            CasePattern::Range { start, end } => {
                                conds.push(format!(
                                    "(({scrut} >= {}) and ({scrut} <= {}))",
                                    self.format_expr(start)?,
                                    self.format_expr(end)?
                                ));
                            }
                        }
                    }
                    let kw = if idx == 0 { "if" } else { "elif" };
                    out.push_str(&format!("{indent}{kw} {}:\n", conds.join(" or ")));
                    self.emit_stmt_block(&case.body, &child, out)?;
                }
                if let Some(def_body) = default {
                    out.push_str(&format!("{indent}else:\n"));
                    self.emit_stmt_block(def_body, &child, out)?;
                }
            }
            StmtKind::Break => {
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}break{trail}\n"));
            }
            StmtKind::Continue => {
                let trail = self.format_trailing(&st.id);
                out.push_str(&format!("{indent}continue{trail}\n"));
            }
            StmtKind::Return { value } => {
                let trail = self.format_trailing(&st.id);
                if let Some(v) = value {
                    let vs = self.format_expr(v)?;
                    out.push_str(&format!("{indent}return {vs}{trail}\n"));
                } else {
                    out.push_str(&format!("{indent}return{trail}\n"));
                }
            }
            StmtKind::Wait { duration } => {
                let trail = self.format_trailing(&st.id);
                if let ExprKind::Literal(Literal::TimeUs(us)) = duration.kind {
                    if us >= 0 && us % 1_000 == 0 {
                        out.push_str(&format!("{indent}time.sleep_ms({}){trail}\n", us / 1_000));
                    } else {
                        out.push_str(&format!("{indent}time.sleep_us({us}){trail}\n"));
                    }
                } else {
                    let ds = self.format_expr(duration)?;
                    out.push_str(&format!("{indent}time.sleep_us({ds}){trail}\n"));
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
                match check_foreign_export(&site, LanguageId::Micropython, self.ctx)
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
                        out.push_str(&format!("{indent}pass\n"));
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
            return Ok(label.clone());
        }
        self.format_expr(expr)
    }

    fn format_i2c_write_byte(&mut self, args: &[CallArg]) -> Result<String, Vec<Diagnostic>> {
        let bus_expr = args
            .first()
            .map(|a| a.value.clone())
            .unwrap_or_else(dummy_expr);
        let addr_expr = args
            .get(1)
            .map(|a| a.value.clone())
            .unwrap_or_else(dummy_expr);
        let data_expr = args
            .get(2)
            .map(|a| a.value.clone())
            .unwrap_or_else(dummy_expr);
        let bus_s = self.format_expr(&bus_expr)?;
        let addr_s = self.format_expr(&addr_expr)?;
        let data_s = self.format_expr(&data_expr)?;
        if matches!(bus_expr.kind, ExprKind::Literal(_)) {
            Ok(format!("i2c_write_byte({bus_s}, {addr_s}, {data_s})"))
        } else {
            Ok(format!("{bus_s}.writeto({addr_s}, bytearray([{data_s}]))"))
        }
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
                let val_expr = &args
                    .get(1)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let val = self.format_expr(val_expr)?;
                if is_static_hw {
                    Ok(format!("{pin}.value({val})"))
                } else {
                    Ok(format!("Pin({pin}).value({val})"))
                }
            }
            "PIN_CONFIG" if args.len() == 3 => {
                let pin_expr = args
                    .first()
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let mode_expr = args
                    .get(1)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let pull_expr = args
                    .get(2)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let pin = self.format_pin_arg(&pin_expr)?;
                if let (ExprKind::Literal(Literal::Int(m)), ExprKind::Literal(Literal::Int(p))) =
                    (&mode_expr.kind, &pull_expr.kind)
                {
                    let cfg = match (*m, *p) {
                        (1, 0) => Some(format!("Pin({pin}, Pin.OUT)")),
                        (0, 0) => Some(format!("Pin({pin}, Pin.IN)")),
                        (0, 1) => Some(format!("Pin({pin}, Pin.IN, Pin.PULL_UP)")),
                        (0, 2) => Some(format!("Pin({pin}, Pin.IN, Pin.PULL_DOWN)")),
                        (2, 0) => Some(format!("Pin({pin}, Pin.OPEN_DRAIN)")),
                        _ => None,
                    };
                    if let Some(s) = cfg {
                        return Ok(s);
                    }
                }
                let ms = self.format_expr(&mode_expr)?;
                let ps = self.format_expr(&pull_expr)?;
                Ok(format!("Pin({pin}, {ms}, {ps})"))
            }
            "PWM_SET_FREQ" if args.len() == 2 => {
                let pin = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let freq = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("PWM(Pin({pin})).freq({freq})"))
            }
            "PWM_WRITE_U16" if args.len() == 2 => {
                let pin = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let duty = self.format_expr(
                    &args
                        .get(1)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("PWM(Pin({pin})).duty_u16({duty})"))
            }
            "I2C_WRITE_BYTE" if args.len() == 3 => self.format_i2c_write_byte(args),
            "STR_LEN" if args.len() == 1 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("len({s})"))
            }
            "STR_ORD" if args.len() == 1 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("ord({s})"))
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
                self.iec_helpers.insert("str_char_at".to_owned());
                Ok(format!("str_char_at({s}, {idx})"))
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
            "IRQ_ATTACH" if args.len() == 3 => {
                let pin = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let edge_expr = args
                    .get(1)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let edge_s = if let ExprKind::Literal(Literal::Int(e)) = &edge_expr.kind {
                    match *e {
                        0 => "Pin.IRQ_FALLING".to_owned(),
                        1 => "Pin.IRQ_RISING".to_owned(),
                        2 => "Pin.IRQ_RISING | Pin.IRQ_FALLING".to_owned(),
                        _ => self.format_expr(&edge_expr)?,
                    }
                } else {
                    self.format_expr(&edge_expr)?
                };
                let handler_expr = args
                    .get(2)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let handler_s = if let ExprKind::Literal(Literal::String(h)) = &handler_expr.kind {
                    if self.in_method_owner.is_some() {
                        format!("self.{h}")
                    } else {
                        h.clone()
                    }
                } else {
                    self.format_expr(&handler_expr)?
                };
                Ok(format!(
                    "Pin({pin}).irq(trigger={edge_s}, handler={handler_s})"
                ))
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
                let target_pwm = default_mpy_pwm_u16_codec_id(self.ctx);
                if let Some((val_expr, src_codec_id)) = unwrap_pwm_code_chain(duty_expr) {
                    let val_s = self.format_expr(val_expr)?;
                    if src_codec_id == target_pwm {
                        return Ok(format!("{pin}.duty_u16({val_s})"));
                    }
                    if let (Some(src), Some(dst)) = (
                        resolve_codec(self.ctx, src_codec_id),
                        resolve_codec(self.ctx, &target_pwm),
                    ) && let Ok(plan) = ReducedRationalPlan::compute(&src, &dst)
                    {
                        return Ok(format!("{pin}.duty_u16({})", plan.emit_micropython(&val_s)));
                    }
                    return Ok(format!("{pin}.duty_u16({val_s})"));
                }
                let ds = self.format_expr(duty_expr)?;
                Ok(format!("{pin}.duty_u16({ds})"))
            }
            "WAIT_TIME" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("time.sleep_ms({v})"))
            }
            "WAIT_TIME_US" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("time.sleep_us({v})"))
            }
            "Serial.println" | "Serial.print" | "SERIAL_PRINTLN" | "SERIAL_PRINT" => {
                let arg_s = self.format_call_args(args)?;
                Ok(format!("print({arg_s})"))
            }
            _ => {
                let arg_s = self.format_call_args(args)?;
                Ok(format!("{callee}({arg_s})"))
            }
        }
    }

    fn format_lvalue(&mut self, lv: &LValue) -> Result<String, Vec<Diagnostic>> {
        match lv {
            LValue::Var { name, .. } => {
                if name == "THIS" && self.in_method_owner.is_some() {
                    Ok("self".to_owned())
                } else if name == "SUPER" && self.in_method_owner.is_some() {
                    Ok("super()".to_owned())
                } else {
                    Ok(escape_py_ident(name))
                }
            }
            LValue::Field { base, field, .. } => Ok(format!(
                "{}.{}",
                self.format_lvalue(base)?,
                escape_py_ident(field)
            )),
            LValue::Index { base, index, .. } => Ok(format!(
                "{}[{}]",
                self.format_lvalue(base)?,
                self.format_expr(index)?
            )),
        }
    }

    fn format_call_args(&mut self, args: &[CallArg]) -> Result<String, Vec<Diagnostic>> {
        let mut parts = Vec::with_capacity(args.len());
        for a in args {
            let v = self.format_expr(&a.value)?;
            if let Some(n) = &a.name {
                parts.push(format!("{}={v}", escape_py_ident(n)));
            } else {
                parts.push(v);
            }
        }
        Ok(parts.join(", "))
    }

    fn format_expr(&mut self, expr: &Expr) -> Result<String, Vec<Diagnostic>> {
        match &expr.kind {
            ExprKind::Literal(lit) => Ok(format_literal(lit)),
            ExprKind::Ident(name) => {
                if name == "THIS" && self.in_method_owner.is_some() {
                    Ok("self".to_owned())
                } else if name == "SUPER" && self.in_method_owner.is_some() {
                    Ok("super()".to_owned())
                } else if matches!(
                    self.hw_kinds.get(name),
                    Some(
                        HardwareKind::DigitalIn
                            | HardwareKind::DigitalOut
                            | HardwareKind::DigitalBidirectional
                    )
                ) {
                    Ok(format!("{}.value()", escape_py_ident(name)))
                } else {
                    Ok(escape_py_ident(name))
                }
            }
            ExprKind::Field { base, field } => Ok(format!(
                "{}.{}",
                self.format_expr(base)?,
                escape_py_ident(field)
            )),
            ExprKind::Index { base, index } => Ok(format!(
                "{}[{}]",
                self.format_expr(base)?,
                self.format_expr(index)?
            )),
            ExprKind::Unary { op, operand } => {
                let o = self.format_expr(operand)?;
                match op {
                    UnaryOp::Neg => Ok(format!("(-{o})")),
                    UnaryOp::Pos => Ok(format!("(+{o})")),
                    UnaryOp::Not => Ok(format!("(not {o})")),
                    UnaryOp::BitNot => Ok(format!("(~{o})")),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.format_expr(left)?;
                let r = self.format_expr(right)?;
                let sym = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    BinaryOp::Div if expr_looks_float(left) || expr_looks_float(right) => "/",
                    BinaryOp::Div => {
                        self.trunc_div = true;
                        return Ok(format!("{}({l}, {r})", crate::arithmetic::TRUNC_DIV));
                    }
                    BinaryOp::Mod => {
                        self.trunc_mod = true;
                        return Ok(format!("{}({l}, {r})", crate::arithmetic::TRUNC_MOD));
                    }
                    BinaryOp::FloorDiv => "//",
                    BinaryOp::FloorMod => "%",
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Le => "<=",
                    BinaryOp::Gt => ">",
                    BinaryOp::Ge => ">=",
                    BinaryOp::And => "and",
                    BinaryOp::Xor => "^",
                    BinaryOp::Or => "or",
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
            } => Ok(format!(
                "{}.{method}({})",
                self.format_expr(receiver)?,
                self.format_call_args(args)?
            )),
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
                match check_foreign_export(&site, LanguageId::Micropython, self.ctx)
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
        if crate::iec::FUNCTIONS
            .iter()
            .any(|(name, _)| *name == callee)
            && !self.bundle.program.pous.iter().any(|p| p.name == callee)
        {
            self.iec_helpers.insert(callee.to_owned());
        }
        match callee {
            "TEMPLATE" => Ok(format!("Template({})", self.format_call_args(args)?)),
            "TEMPLATE_INTERPOLATION" if args.len() == 4 => {
                let [value_arg, expression_arg, conversion_arg, spec_arg] = args else {
                    return Ok(String::new());
                };
                let value = if value_arg.value.is_template_none() {
                    "None".to_owned()
                } else {
                    self.format_expr(&value_arg.value)?
                };
                let expression = self.format_expr(&expression_arg.value)?;
                let conversion = if matches!(&conversion_arg.value.kind, ExprKind::Literal(Literal::String(flag)) if flag.is_empty())
                {
                    "None".to_owned()
                } else {
                    self.format_expr(&conversion_arg.value)?
                };
                let spec = self.format_expr(&spec_arg.value)?;
                Ok(format!(
                    "Interpolation({value}, {expression}, {conversion}, {spec})"
                ))
            }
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
                    Ok(format!("{p}.value()"))
                } else {
                    Ok(format!("Pin({p}).value()"))
                }
            }
            "ADC_READ_U16" if args.len() == 1 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("ADC(Pin({p})).read_u16()"))
            }
            "PULSE_IN_US" if args.len() == 3 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                let lvl_expr = args
                    .get(1)
                    .map(|a| a.value.clone())
                    .unwrap_or_else(dummy_expr);
                let lvl = if let ExprKind::Literal(Literal::Bool(b)) = &lvl_expr.kind {
                    if *b { "1".to_owned() } else { "0".to_owned() }
                } else {
                    self.format_expr(&lvl_expr)?
                };
                let to = self.format_expr(
                    &args
                        .get(2)
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("time_pulse_us(Pin({p}), {lvl}, {to})"))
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
                Ok(format!(
                    "I2C({bus}, sda=Pin({sda}), scl=Pin({scl}), freq={freq})"
                ))
            }
            "I2C_WRITE_BYTE" if args.len() == 3 => self.format_i2c_write_byte(args),
            "STR_LEN" if args.len() == 1 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("len({s})"))
            }
            "STR_ORD" if args.len() == 1 => {
                let s = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("ord({s})"))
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
                self.iec_helpers.insert("str_char_at".to_owned());
                Ok(format!("str_char_at({s}, {idx})"))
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
                Ok(format!("\"{{}}{{}}\".format({a}, {b})"))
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
                if matches!(
                    args.get(1).map(|arg| &arg.value.kind),
                    Some(ExprKind::Literal(Literal::Int(0)))
                ) {
                    Ok(format!("\"{{:d}}\".format({v})"))
                } else if matches!(
                    args.get(1).map(|arg| &arg.value.kind),
                    Some(ExprKind::Literal(Literal::Int(1..=255)))
                ) {
                    Ok(format!("\"{{:>{w}d}}\".format({v})"))
                } else {
                    Ok(format!("int_to_str_pad({v}, {w})"))
                }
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
                // Composed cross-platform scaling: `ANALOG_TO_CODE(CODE_TO_ANALOG(val, src_codec), dst_codec)`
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
                    return Ok(plan.emit_micropython(&inner_val));
                }

                // Direct ADC pin read: `ANALOG_TO_CODE(pot, "mpy_adc_u16")` -> `pot.read_u16()`
                if let ExprKind::Ident(label) = &src_expr.kind
                    && self.hw_labels.contains(label.as_str())
                {
                    let u16_id = default_mpy_adc_u16_codec_id(self.ctx);
                    let raw_id = default_raw_adc_codec_id(self.ctx);
                    if dst_codec_id == u16_id {
                        return Ok(format!("{label}.read_u16()"));
                    }
                    if dst_codec_id == raw_id {
                        return Ok(format!("{label}.read()"));
                    }
                    if let (Some(src), Some(dst)) = (
                        resolve_codec(self.ctx, &u16_id),
                        resolve_codec(self.ctx, dst_codec_id),
                    ) && let Ok(plan) = ReducedRationalPlan::compute(&src, &dst)
                    {
                        return Ok(plan.emit_micropython(&format!("{label}.read_u16()")));
                    }
                }
                let s = self.format_expr(src_expr)?;
                Ok(s)
            }
            "ADC_CODE" if args.len() == 1 => {
                let p = self.format_pin_arg(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("{p}.read_u16()"))
            }
            "DINT_TO_REAL" | "TO_REAL" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("float({v})"))
            }
            "TO_BOOL" if args.len() == 1 => {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("bool({v})"))
            }
            "TO_DINT" | "TO_UDINT" | "REAL_TO_DINT" | "INT_TO_DINT" | "BOOL_TO_INT"
                if args.len() == 1 =>
            {
                let v = self.format_expr(
                    &args
                        .first()
                        .map(|a| a.value.clone())
                        .unwrap_or_else(dummy_expr),
                )?;
                Ok(format!("int({v})"))
            }
            "MILLIS" if args.is_empty() => Ok("time.ticks_ms()".to_owned()),
            "MICROS" if args.is_empty() => Ok("time.ticks_us()".to_owned()),
            "TIME_DIFF" if args.len() == 2 => {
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
                Ok(format!("{}({a}, {b})", crate::arithmetic::TIME_DIFF))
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
                Ok(format!("({in1} if {cond} else {in0})"))
            }
            "ABS" => Ok(format!("abs({})", self.format_call_args(args)?)),
            "MIN" => Ok(format!("min({})", self.format_call_args(args)?)),
            "MAX" => Ok(format!("max({})", self.format_call_args(args)?)),
            "SIN" => Ok(format!("math.sin({})", self.format_call_args(args)?)),
            "COS" => Ok(format!("math.cos({})", self.format_call_args(args)?)),
            "TAN" => Ok(format!("math.tan({})", self.format_call_args(args)?)),
            "SQRT" => Ok(format!("math.sqrt({})", self.format_call_args(args)?)),
            "EXP" => Ok(format!("math.exp({})", self.format_call_args(args)?)),
            "LN" => Ok(format!("math.log({})", self.format_call_args(args)?)),
            "FLOOR" => Ok(format!("math.floor({})", self.format_call_args(args)?)),
            "CEIL" => Ok(format!("math.ceil({})", self.format_call_args(args)?)),
            _ => Ok(format!("{callee}({})", self.format_call_args(args)?)),
        }
    }
}

/// Escapes reserved Python keywords deterministically (`in` -> `in_`, `from` -> `from_`).
fn escape_py_ident(name: &str) -> String {
    let is_reserved = matches!(
        name,
        "False"
            | "None"
            | "True"
            | "and"
            | "as"
            | "assert"
            | "async"
            | "await"
            | "break"
            | "class"
            | "continue"
            | "def"
            | "del"
            | "elif"
            | "else"
            | "except"
            | "finally"
            | "for"
            | "from"
            | "global"
            | "if"
            | "import"
            | "in"
            | "is"
            | "lambda"
            | "nonlocal"
            | "not"
            | "or"
            | "pass"
            | "raise"
            | "return"
            | "try"
            | "while"
            | "with"
            | "yield"
    );
    if is_reserved {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

fn format_param_list(params: &[ParamDecl], include_self: bool) -> String {
    let mut parts = Vec::new();
    if include_self {
        parts.push("self".to_owned());
    }
    for p in params {
        let pname = escape_py_ident(&p.name);
        let ty = match &p.ty {
            TypeRef::Array { elem, len } if *len > 0 => {
                format!("list[{}, {len}]", format_type_ref(elem))
            }
            TypeRef::Void
            | TypeRef::Scalar { .. }
            | TypeRef::Array { .. }
            | TypeRef::Named { .. }
            | TypeRef::Fb { .. } => format_type_ref(&p.ty),
        };
        if let Some(def) = &p.default_value {
            let py_def = match def.as_str() {
                "true" => "True",
                "false" => "False",
                other => other,
            };
            parts.push(format!("{pname}: {ty} = {py_def}"));
        } else {
            parts.push(format!("{pname}: {ty}"));
        }
    }
    parts.join(", ")
}

fn format_type_ref(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Void => "None".to_owned(),
        TypeRef::Scalar { ty: s } => match s {
            ScalarType::Bool => "bool".to_owned(),
            ScalarType::Sint => "\"int8\"".to_owned(),
            ScalarType::Int => "\"int16\"".to_owned(),
            ScalarType::Dint => "int".to_owned(),
            ScalarType::Time => "\"TIME\"".to_owned(),
            ScalarType::Lint => "\"int64\"".to_owned(),
            ScalarType::Usint => "\"uint8\"".to_owned(),
            ScalarType::Uint => "\"uint16\"".to_owned(),
            ScalarType::Udint => "\"uint32\"".to_owned(),
            ScalarType::Ulint => "\"uint64\"".to_owned(),
            ScalarType::Byte => "\"BYTE\"".to_owned(),
            ScalarType::Word => "\"WORD\"".to_owned(),
            ScalarType::Dword => "\"DWORD\"".to_owned(),
            ScalarType::Lword => "\"LWORD\"".to_owned(),
            ScalarType::Real => "float".to_owned(),
            ScalarType::Lreal => "\"float64\"".to_owned(),
            ScalarType::String { .. } => "str".to_owned(),
            ScalarType::Template => "Template".to_owned(),
            ScalarType::Analog | ScalarType::Duty | ScalarType::Code { .. } => "int".to_owned(),
        },
        TypeRef::Array { elem, .. } => format!("list[{}]", format_type_ref(elem)),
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
        TypeRef::Scalar {
            ty: ScalarType::Bool,
        } => "False".to_owned(),
        TypeRef::Scalar {
            ty: ScalarType::Real | ScalarType::Lreal,
        } => "0.0".to_owned(),
        TypeRef::Scalar {
            ty: ScalarType::String { .. },
        } => "\"\"".to_owned(),
        TypeRef::Scalar {
            ty: ScalarType::Template,
        } => "Template(\"\")".to_owned(),
        TypeRef::Array { elem, len } => {
            let dv = default_value_for_type(elem);
            let items: Vec<String> = (0..*len).map(|_| dv.clone()).collect();
            format!("[{}]", items.join(", "))
        }
        TypeRef::Fb {
            fb_kind: FbKind::User { fb_name },
        } => format!("{fb_name}()"),
        TypeRef::Named { name } => format!("{name}()"),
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
        }
        | TypeRef::Fb {
            fb_kind:
                FbKind::Ton
                | FbKind::Tof
                | FbKind::Tp
                | FbKind::Ctu
                | FbKind::Ctd
                | FbKind::Ctud
                | FbKind::RTrig
                | FbKind::FTrig
                | FbKind::Sr
                | FbKind::Rs
                | FbKind::UartSend
                | FbKind::UartRecv
                | FbKind::I2cXfer
                | FbKind::SpiXfer
                | FbKind::MbClient
                | FbKind::MbServer,
        } => "0".to_owned(),
    }
}

fn format_literal(lit: &Literal) -> String {
    match lit {
        Literal::Bool(true) => "True".to_owned(),
        Literal::Bool(false) => "False".to_owned(),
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
        Literal::String(s) => format!("\"{}\"", escape_py_string(s)),
    }
}

fn escape_py_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", u32::from(c))),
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

fn collect_written_vars(stmts: &[Stmt], out: &mut BTreeSet<String>) {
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
                collect_written_vars(then_body, out);
                for a in elif_arms {
                    collect_written_vars(&a.body, out);
                }
                collect_written_vars(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_written_vars(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_written_vars(&c.body, out);
                }
                if let Some(d) = default {
                    collect_written_vars(d, out);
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

fn program_uses_any_callee(prog: &dendri_ast::BoardProgram, names: &[&str]) -> bool {
    prog.pous.iter().any(|pou| match &pou.body {
        PouBody::Statements(stmts) => stmts_use_any_callee(stmts, names),
        PouBody::Network(_) | PouBody::Chart(_) => false,
    })
}

fn stmts_use_any_callee(stmts: &[Stmt], names: &[&str]) -> bool {
    for st in stmts {
        match &st.kind {
            StmtKind::Wait { .. } if names.contains(&"WAIT_TIME") => return true,
            StmtKind::Call { callee, args } => {
                if names.contains(&callee.as_str())
                    || args.iter().any(|a| expr_uses_any_callee(&a.value, names))
                {
                    return true;
                }
            }
            StmtKind::Assign { value, .. } => {
                if expr_uses_any_callee(value, names) {
                    return true;
                }
            }
            StmtKind::MethodCall { args, .. } => {
                if args.iter().any(|a| expr_uses_any_callee(&a.value, names)) {
                    return true;
                }
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                if expr_uses_any_callee(condition, names)
                    || stmts_use_any_callee(then_body, names)
                    || elif_arms.iter().any(|a| {
                        expr_uses_any_callee(&a.condition, names)
                            || stmts_use_any_callee(&a.body, names)
                    })
                    || stmts_use_any_callee(else_body, names)
                {
                    return true;
                }
            }
            StmtKind::While { condition, body } => {
                if expr_uses_any_callee(condition, names) || stmts_use_any_callee(body, names) {
                    return true;
                }
            }
            StmtKind::For {
                from,
                to,
                step,
                body,
                ..
            } => {
                if expr_uses_any_callee(from, names)
                    || expr_uses_any_callee(to, names)
                    || expr_uses_any_callee(step, names)
                    || stmts_use_any_callee(body, names)
                {
                    return true;
                }
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                if expr_uses_any_callee(scrutinee, names)
                    || cases.iter().any(|c| stmts_use_any_callee(&c.body, names))
                    || default
                        .as_ref()
                        .is_some_and(|d| stmts_use_any_callee(d, names))
                {
                    return true;
                }
            }
            StmtKind::Return { value: Some(v) } => {
                if expr_uses_any_callee(v, names) {
                    return true;
                }
            }
            StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return { value: None }
            | StmtKind::Wait { .. }
            | StmtKind::Foreign { .. } => {}
        }
    }
    false
}

fn expr_uses_any_callee(expr: &Expr, names: &[&str]) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            names.contains(&callee.as_str())
                || args.iter().any(|a| expr_uses_any_callee(&a.value, names))
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            expr_uses_any_callee(receiver, names)
                || args.iter().any(|a| expr_uses_any_callee(&a.value, names))
        }
        ExprKind::Binary { left, right, .. } => {
            expr_uses_any_callee(left, names) || expr_uses_any_callee(right, names)
        }
        ExprKind::Unary { operand, .. } => expr_uses_any_callee(operand, names),
        ExprKind::Field { base, .. } => expr_uses_any_callee(base, names),
        ExprKind::Index { base, index } => {
            expr_uses_any_callee(base, names) || expr_uses_any_callee(index, names)
        }
        ExprKind::Literal(_) | ExprKind::Ident(_) | ExprKind::Foreign { .. } => false,
    }
}

fn collect_foreign_stmt_texts<'a>(stmts: &'a [Stmt], out: &mut Vec<&'a str>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Foreign { text, .. } => out.push(text.as_str()),
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_foreign_stmt_texts(then_body, out);
                for arm in elif_arms {
                    collect_foreign_stmt_texts(&arm.body, out);
                }
                collect_foreign_stmt_texts(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_foreign_stmt_texts(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_foreign_stmt_texts(&c.body, out);
                }
                if let Some(d) = default {
                    collect_foreign_stmt_texts(d, out);
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Break
            | StmtKind::Continue => {}
        }
    }
}

fn expr_looks_float(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Literal(Literal::Float(_)) => true,
        ExprKind::Call { callee, .. } => matches!(
            callee.as_str(),
            "DINT_TO_REAL" | "TO_REAL" | "SIN" | "COS" | "TAN" | "SQRT" | "EXP" | "LN"
        ),
        ExprKind::Binary { left, right, .. } => expr_looks_float(left) || expr_looks_float(right),
        ExprKind::Unary { operand, .. } => expr_looks_float(operand),
        ExprKind::Literal(_)
        | ExprKind::Ident(_)
        | ExprKind::Field { .. }
        | ExprKind::Index { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Foreign { .. } => false,
    }
}
