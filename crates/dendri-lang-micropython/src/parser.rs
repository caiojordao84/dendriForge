//! Recursive-descent + Pratt parser & semantic lowering for MicroPython Wave 2
//! (`docs/lbc/micropython.md`, `04-frontends-visual-and-sync.md`).

use crate::board_pins::{
    default_analog_range, default_mpy_adc_u16_codec_id, default_mpy_pwm_u16_codec_id,
    default_raw_adc_codec_id, is_known_port, resolve_pin_from_int, resolve_pin_from_str,
    supports_analog_in, supports_digital_out, supports_pull, supports_pwm,
};
use crate::lexer::{TemplateFormatPart, Token, TokenKind, lex_micropython};
use dendri_ast::{
    AccessModifier, BinaryOp, BoardPresentation, BoardProgram, CallArg, Comment, CommentAnchor,
    CommentOrigin, CommentPlacement, CommentStyle, DataDecl, ElifArm, EnumVariant, Expr, ExprKind,
    FbKind, ForeignFidelity, HardwareBinding, HardwareKind, InterruptEdge, LValue, Literal,
    MethodSignature, NodeId, ObKind, ParamDecl, ParamDirection, Pou, PouBody, PouKind, PullMode,
    ScalarType, Stmt, StmtKind, StorageScope, StructField, TypeDecl, TypeRef, UnaryOp,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, FrontendOutput, FrontendResult, LanguageId, RawComment,
    detect_eol_style,
};
use dendri_span::{Diagnostic, ErrorCode, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
struct PendingIrq {
    pin_label: String,
    edge: InterruptEdge,
    handler: String,
    span: Span,
}

#[derive(Debug, Clone)]
struct ParsedMethod {
    name: String,
    access: AccessModifier,
    params: Vec<ParamDecl>,
    return_type: TypeRef,
    locals: Vec<DataDecl>,
    body: Vec<Stmt>,
    span: Span,
    id: NodeId,
}

#[derive(Debug, Clone)]
struct TopLevelBindingPlan {
    ty: TypeRef,
    initial: Option<Expr>,
    init_args: Option<Vec<CallArg>>,
    end_span: Span,
}

/// Static wiring entry harvested from a module factory such as `def build(): return { "valve": ServoValve(...) }`.
#[derive(Debug, Clone)]
pub(crate) struct WiringEntry {
    pub class_name: String,
    pub args: Vec<CallArg>,
}

/// Cross-module symbols made visible when parsing multi-file MicroPython projects.
#[derive(Debug, Clone, Default)]
pub(crate) struct ExternalMpyTypes {
    pub ifaces: BTreeSet<String>,
    pub fbs: BTreeSet<String>,
    pub structs: BTreeSet<String>,
    pub enums: BTreeSet<String>,
    pub globals: BTreeSet<String>,
    pub scoped_globals: BTreeMap<String, BTreeMap<String, String>>,
    pub dynamic_exports: BTreeMap<String, BTreeSet<String>>,
    pub funcs: BTreeSet<String>,
    /// Declared (and inherited) field names + types per FB so derived `__init__` never re-declares
    /// an inherited field and can infer untyped parameter types from inherited field assignments.
    pub fb_fields: BTreeMap<String, BTreeMap<String, TypeRef>>,
    /// Class-level `Const` initializers (`(fb_name, const_name) -> Expr`) for `ClassName.CONST` reads.
    pub fb_const_inits: BTreeMap<(String, String), Expr>,
    /// FBs that expose a parameterized/imperative `init` method (`PouKind::Method { name: "init" }`).
    pub fb_has_init: BTreeSet<String>,
    /// Single-inheritance map (`derived_fb -> base_fb`).
    pub fb_extends: BTreeMap<String, String>,
    /// Method return types (`(owner_fb_or_iface, method_name) -> TypeRef`).
    pub method_returns: BTreeMap<(String, String), TypeRef>,
    /// Method parameter lists (`(owner_fb_or_iface, method_name) -> Vec<ParamDecl>`) for keyword
    /// argument normalization and cross-module call parameter inference.
    pub method_params: BTreeMap<(String, String), Vec<ParamDecl>>,
    /// Static wiring factory dicts (`(module_name, fn_name) -> { key -> WiringEntry }`).
    pub wiring_factories: BTreeMap<(String, String), BTreeMap<String, WiringEntry>>,
}

#[path = "dynamic.rs"]
mod dynamic;
#[path = "pin_handles.rs"]
mod pin_handles;

/// Parses MicroPython source text into a validated [`BoardProgramBundle`] (ASL IR + verbatim comments).
pub(crate) fn parse_micropython(
    src: &str,
    ctx: &BoardContext,
) -> FrontendResult<BoardProgramBundle> {
    if ctx.sibling_modules.is_empty() {
        let empty_mods = BTreeMap::new();
        let empty_ext = ExternalMpyTypes::default();
        return parse_micropython_with_context(src, ctx, &empty_mods, &empty_ext);
    }

    let mut local_mods: BTreeMap<String, String> = BTreeMap::new();
    let mut leaf_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut leaf_to_mod: BTreeMap<String, String> = BTreeMap::new();
    let mut ext = ExternalMpyTypes::default();

    for sib in &ctx.sibling_modules {
        local_mods.insert(sib.name.clone(), sib.name.clone());
        let leaf = sib.name.rsplit('.').next().unwrap_or(&sib.name).to_owned();
        *leaf_counts.entry(leaf.clone()).or_insert(0) += 1;
        leaf_to_mod.insert(leaf, sib.name.clone());

        for (sname, _) in &sib.structs {
            ext.structs.insert(sname.clone());
        }
        for (ename, _, _) in &sib.enums {
            ext.enums.insert(ename.clone());
        }
        for (iname, _, methods) in &sib.interfaces {
            ext.ifaces.insert(iname.clone());
            for m in methods {
                ext.method_returns
                    .insert((iname.clone(), m.name.clone()), m.return_type.clone());
                ext.method_params
                    .insert((iname.clone(), m.name.clone()), m.params.clone());
            }
        }
        for (fb_name, base_fb) in &sib.fb_extends {
            ext.fb_extends.insert(fb_name.clone(), base_fb.clone());
        }
        for (gname, _, _) in &sib.globals {
            ext.globals.insert(gname.clone());
        }
        for (fname, _, _) in &sib.functions {
            ext.funcs.insert(fname.clone());
        }
        for fb in &sib.fbs {
            ext.fbs.insert(fb.name.clone());
            let mut fields = BTreeMap::new();
            for (fname, fty, _) in &fb.fields {
                fields.insert(fname.clone(), fty.clone());
            }
            ext.fb_fields.insert(fb.name.clone(), fields);
            for (mname, _, mparams, mret) in &fb.methods {
                if mname == "init" {
                    ext.fb_has_init.insert(fb.name.clone());
                }
                ext.method_returns
                    .insert((fb.name.clone(), mname.clone()), mret.clone());
                ext.method_params
                    .insert((fb.name.clone(), mname.clone()), mparams.clone());
            }
        }
    }
    for (leaf, count) in &leaf_counts {
        if *count == 1
            && !local_mods.contains_key(leaf)
            && let Some(full) = leaf_to_mod.get(leaf)
        {
            local_mods.insert(leaf.clone(), full.clone());
        }
    }
    // Propagate inherited fields & method signatures across sibling `fb_extends` chains.
    let derived_list: Vec<String> = ext.fb_extends.keys().cloned().collect();
    for fb_name in &derived_list {
        let mut visited = BTreeSet::new();
        visited.insert(fb_name.clone());
        let mut cur = fb_name.as_str();
        while let Some(base) = ext.fb_extends.get(cur).cloned() {
            if !visited.insert(base.clone()) {
                break;
            }
            if let Some(base_fields) = ext.fb_fields.get(&base).cloned() {
                let entry = ext.fb_fields.entry(fb_name.clone()).or_default();
                for (k, v) in base_fields {
                    entry.entry(k).or_insert(v);
                }
            }
            let base_rets: Vec<(String, TypeRef)> = ext
                .method_returns
                .iter()
                .filter(|((owner, _), _)| owner == &base)
                .map(|((_, m), r)| (m.clone(), r.clone()))
                .collect();
            for (m, r) in base_rets {
                ext.method_returns.entry((fb_name.clone(), m)).or_insert(r);
            }
            let base_params: Vec<(String, Vec<ParamDecl>)> = ext
                .method_params
                .iter()
                .filter(|((owner, _), _)| owner == &base)
                .map(|((_, m), ps)| (m.clone(), ps.clone()))
                .collect();
            for (m, ps) in base_params {
                ext.method_params.entry((fb_name.clone(), m)).or_insert(ps);
            }
            cur = ext
                .fb_extends
                .get_key_value(&base)
                .map_or("", |(k, _)| k.as_str());
            if cur.is_empty() {
                break;
            }
        }
    }

    parse_micropython_with_context(src, ctx, &local_mods, &ext)
}

/// Parses a single MicroPython source file with awareness of sibling project modules
/// (`local_modules`: Python import path -> canonical `ModuleDecl.name`) and cross-module
/// types (`external_types`).
pub(crate) fn parse_micropython_with_context(
    src: &str,
    ctx: &BoardContext,
    local_modules: &BTreeMap<String, String>,
    external_types: &ExternalMpyTypes,
) -> FrontendResult<BoardProgramBundle> {
    let eol_style = detect_eol_style(src);
    let lexed = lex_micropython(src)?;
    let mut parser = MpyParser::new(
        src,
        lexed.tokens,
        lexed.comments,
        ctx,
        local_modules,
        external_types,
    );
    let mut bundle = parser.parse_program();
    bundle.presentation.eol_style = eol_style;

    let has_errors = parser
        .diagnostics
        .iter()
        .any(|d| d.severity == dendri_span::Severity::Error);
    if has_errors {
        Err(parser.diagnostics)
    } else {
        Ok(FrontendOutput::with_diagnostics(bundle, parser.diagnostics))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MpyHandleKind {
    Pin,
    Pwm,
    Adc,
    I2c,
}

// ASL's portable representation of MicroPython int, independent of the C ABI.
const MPY_INT: ScalarType = ScalarType::Dint;

struct MpyParser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    raw_comments: Vec<RawComment>,
    next_comment: usize,
    ctx: &'a BoardContext,
    local_modules: &'a BTreeMap<String, String>,
    next_id: u32,
    diagnostics: Vec<Diagnostic>,

    imports: BTreeSet<String>,
    /// Module-name aliases (`import config as c`, `import utime`, `import board`) mapped
    /// to canonical module targets (`"config"`, `"time"`, `"math"`, `"board"`, etc.).
    module_aliases: BTreeMap<String, String>,
    /// Imported symbol aliases (`from config import MIN_LEVEL as MIN`, `from utime import sleep_ms as ms`).
    symbol_aliases: BTreeMap<String, String>,
    external_globals: BTreeSet<String>,
    external_funcs: BTreeSet<String>,
    startup_stmts: Vec<Stmt>,
    startup_locals: Vec<DataDecl>,
    has_top_level_main_loop: bool,
    hardware: Vec<HardwareBinding>,
    hw_by_label: BTreeMap<String, HardwareKind>,
    hw_pin_by_label: BTreeMap<String, String>,
    used_pins: BTreeMap<String, Span>,
    types: Vec<TypeDecl>,
    fb_names: BTreeSet<String>,
    fb_fields: BTreeMap<String, BTreeMap<String, TypeRef>>,
    fb_hw_handles: BTreeMap<(String, String), MpyHandleKind>,
    local_hw_handles: BTreeMap<String, MpyHandleKind>,
    current_global_decls: BTreeSet<String>,
    fb_const_inits: BTreeMap<(String, String), Expr>,
    fb_has_init: BTreeSet<String>,
    fb_extends: BTreeMap<String, String>,
    method_returns: BTreeMap<(String, String), TypeRef>,
    method_params: BTreeMap<(String, String), Vec<ParamDecl>>,
    wiring_factories: BTreeMap<(String, String), BTreeMap<String, WiringEntry>>,
    wiring_dicts: BTreeMap<String, BTreeMap<String, WiringEntry>>,
    struct_names: BTreeSet<String>,
    enum_names: BTreeSet<String>,
    iface_names: BTreeSet<String>,
    data: Vec<DataDecl>,
    pous: Vec<Pou>,
    comments: Vec<Comment>,
    pending_irqs: Vec<PendingIrq>,
    in_method_owner: Option<String>,
    in_loop_depth: usize,
    scoped_globals: &'a BTreeMap<String, BTreeMap<String, String>>,
    dynamic_exports: &'a BTreeMap<String, BTreeSet<String>>,
    dynamic_names: BTreeSet<String>,
    arithmetic_helpers: BTreeSet<String>,
}

impl<'a> MpyParser<'a> {
    fn new(
        src: &'a str,
        tokens: Vec<Token>,
        raw_comments: Vec<RawComment>,
        ctx: &'a BoardContext,
        local_modules: &'a BTreeMap<String, String>,
        external_types: &'a ExternalMpyTypes,
    ) -> Self {
        let mut imports = BTreeSet::new();
        imports.insert("std.iec.*".to_owned());
        Self {
            src,
            tokens,
            pos: 0,
            raw_comments,
            next_comment: 0,
            ctx,
            local_modules,
            next_id: 1,
            diagnostics: Vec::new(),
            imports,
            module_aliases: BTreeMap::new(),
            symbol_aliases: BTreeMap::new(),
            external_globals: external_types.globals.clone(),
            external_funcs: external_types.funcs.clone(),
            startup_stmts: Vec::new(),
            startup_locals: Vec::new(),
            has_top_level_main_loop: false,
            hardware: Vec::new(),
            hw_by_label: BTreeMap::new(),
            hw_pin_by_label: BTreeMap::new(),
            used_pins: BTreeMap::new(),
            types: Vec::new(),
            fb_names: external_types.fbs.clone(),
            fb_fields: external_types.fb_fields.clone(),
            fb_hw_handles: BTreeMap::new(),
            local_hw_handles: BTreeMap::new(),
            current_global_decls: BTreeSet::new(),
            fb_const_inits: external_types.fb_const_inits.clone(),
            fb_has_init: external_types.fb_has_init.clone(),
            fb_extends: external_types.fb_extends.clone(),
            method_returns: external_types.method_returns.clone(),
            method_params: external_types.method_params.clone(),
            wiring_factories: external_types.wiring_factories.clone(),
            wiring_dicts: BTreeMap::new(),
            struct_names: external_types.structs.clone(),
            enum_names: external_types.enums.clone(),
            iface_names: external_types.ifaces.clone(),
            data: Vec::new(),
            pous: Vec::new(),
            comments: Vec::new(),
            pending_irqs: Vec::new(),
            in_method_owner: None,
            in_loop_depth: 0,
            scoped_globals: &external_types.scoped_globals,
            dynamic_exports: &external_types.dynamic_exports,
            dynamic_names: BTreeSet::new(),
            arithmetic_helpers: BTreeSet::new(),
        }
    }

    fn fresh_id(&mut self) -> NodeId {
        let id = NodeId::new(format!("mpy_{:04}", self.next_id));
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn push_err(&mut self, code: ErrorCode, span: Span, msg: impl Into<String>) {
        let mut d = Diagnostic::new(code, msg).with_board_id(&self.ctx.board_id);
        d.span = Some(span);
        self.diagnostics.push(d);
    }

    fn push_warn(&mut self, code: ErrorCode, span: Span, msg: impl Into<String>) {
        let mut d = Diagnostic::new(code, msg).with_board_id(&self.ctx.board_id);
        d.span = Some(span);
        self.diagnostics.push(d);
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .unwrap_or(&EOF_TOKEN)
    }

    fn peek_n(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos.saturating_add(offset))
            .or_else(|| self.tokens.last())
            .unwrap_or(&EOF_TOKEN)
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len().saturating_sub(1) {
            self.pos = self.pos.saturating_add(1);
        }
        tok
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokenKind::Newline) {
            let _ = self.bump();
        }
    }

    fn eat(&mut self, expected: &TokenKind) -> bool {
        if &self.peek().kind == expected {
            let _ = self.bump();
            true
        } else {
            false
        }
    }

    fn require_token(&mut self, expected: &TokenKind, what: &str) -> Span {
        if &self.peek().kind == expected {
            self.bump().span
        } else {
            let span = self.peek().span;
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                span,
                format!("expected {what}, found `{:?}`", self.peek().kind),
            );
            if !self.is_eof() {
                let _ = self.bump();
            }
            span
        }
    }

    fn expect_ident(&mut self, what: &str) -> (String, Span) {
        let tok = self.peek().clone();
        if let TokenKind::Ident(name) = tok.kind {
            let _ = self.bump();
            (name, tok.span)
        } else {
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                tok.span,
                format!("expected {what} identifier, found `{:?}`", tok.kind),
            );
            if !self.is_eof() {
                let _ = self.bump();
            }
            (String::new(), tok.span)
        }
    }

    fn attach_leading_comments(&mut self, before_byte: u32, anchor: CommentAnchor) {
        while let Some(rc) = self.raw_comments.get(self.next_comment).cloned() {
            if rc.span.start >= before_byte {
                break;
            }
            self.next_comment = self.next_comment.saturating_add(1);
            let placement = if matches!(anchor, CommentAnchor::Board { .. }) {
                CommentPlacement::Header
            } else {
                CommentPlacement::Leading
            };
            let cid = format!("c_{:04}", self.comments.len().saturating_add(1));
            self.comments.push(Comment {
                id: cid,
                anchor: anchor.clone(),
                placement,
                token_ordinal: None,
                text: rc.text,
                origin: CommentOrigin {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    style: rc.style,
                },
                span: rc.span,
            });
        }
    }

    fn attach_trailing_comment(&mut self, line: u32, anchor: CommentAnchor) {
        if let Some(rc) = self.raw_comments.get(self.next_comment).cloned()
            && rc.preceded_by_code_on_line
            && rc.start_line == line
        {
            self.next_comment = self.next_comment.saturating_add(1);
            let cid = format!("c_{:04}", self.comments.len().saturating_add(1));
            self.comments.push(Comment {
                id: cid,
                anchor,
                placement: CommentPlacement::Trailing,
                token_ordinal: None,
                text: rc.text,
                origin: CommentOrigin {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    style: rc.style,
                },
                span: rc.span,
            });
        }
    }

    fn flush_remaining_comments(&mut self) {
        let anchor = CommentAnchor::Board {
            id: self.ctx.board_id.clone(),
        };
        while let Some(rc) = self.raw_comments.get(self.next_comment).cloned() {
            self.next_comment = self.next_comment.saturating_add(1);
            let cid = format!("c_{:04}", self.comments.len().saturating_add(1));
            self.comments.push(Comment {
                id: cid,
                anchor: anchor.clone(),
                placement: CommentPlacement::Body,
                token_ordinal: None,
                text: rc.text,
                origin: CommentOrigin {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    style: rc.style,
                },
                span: rc.span,
            });
        }
    }

    fn parse_program(&mut self) -> BoardProgramBundle {
        // Pre-scan class declarations so type annotations referencing FBs/Structs/Enums/Interfaces resolve cleanly.
        self.prescan_top_level_types();
        self.has_top_level_main_loop = self.prescan_has_top_level_main_loop();

        self.skip_newlines();
        let board_anchor = CommentAnchor::Board {
            id: self.ctx.board_id.clone(),
        };

        // Attach leading file header comments that appear before `import` or with a blank line before first decl
        if !self.is_eof() {
            let first_tok_start = self.peek().span.start;
            let mut header_end = 0usize;
            for (idx, rc) in self.raw_comments.iter().enumerate() {
                if rc.span.start >= first_tok_start {
                    break;
                }
                if (idx == 0 || rc.blank_lines_before > 0)
                    && matches!(self.peek().kind, TokenKind::KwFrom | TokenKind::KwImport)
                {
                    header_end = idx.saturating_add(1);
                }
            }
            if header_end > 0 {
                let cutoff = self
                    .raw_comments
                    .get(header_end.saturating_sub(1))
                    .map_or(0, |c| c.span.end.saturating_add(1));
                self.attach_leading_comments(cutoff, board_anchor.clone());
            }
        }

        while !self.is_eof() {
            self.skip_newlines();
            if self.is_eof() {
                break;
            }
            let start_tok = self.peek().clone();
            let first_type = self.types.len();
            if matches!(start_tok.kind, TokenKind::KwFrom | TokenKind::KwImport) {
                self.parse_import();
            } else if self.take_iec_definition() {
                continue;
            } else if self.preserve_dynamic_binding() {
                // A dynamic binding and its consumers must stay in the same language.
            } else if matches!(start_tok.kind, TokenKind::At) {
                self.parse_decorated_item();
            } else if matches!(start_tok.kind, TokenKind::KwClass) {
                self.parse_class_decl(false);
            } else if matches!(start_tok.kind, TokenKind::KwDef) {
                self.parse_top_level_def();
            } else if self.take_lifecycle_call_pair() {
                break;
            } else if self.is_top_level_main_loop_start() {
                self.parse_top_level_main_loop();
            } else if self.is_if_main_guard() {
                // Unwrap `if __name__ == "__main__":` body as top-level script statements
                while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Colon) {
                    let _ = self.bump();
                }
                let _ = self.eat(&TokenKind::Colon);
                let _ = self.eat(&TokenKind::Newline);
                let _ = self.eat(&TokenKind::Indent);
            } else if matches!(
                start_tok.kind,
                TokenKind::KwWhile | TokenKind::KwIf | TokenKind::KwFor
            ) {
                if self.has_top_level_main_loop {
                    self.parse_top_level_startup_stmt();
                } else {
                    self.parse_top_level_compound_foreign();
                }
            } else if let TokenKind::Ident(ref kw) = start_tok.kind
                && matches!(kw.as_str(), "try" | "with")
            {
                if self.has_top_level_main_loop {
                    self.parse_top_level_startup_stmt();
                } else {
                    self.parse_top_level_compound_foreign();
                }
            } else if matches!(start_tok.kind, TokenKind::Ident(_)) {
                self.parse_top_level_ident_stmt();
            } else if matches!(start_tok.kind, TokenKind::KwPass) {
                let _ = self.bump();
                let _ = self.eat(&TokenKind::Newline);
            } else if matches!(start_tok.kind, TokenKind::StrLit(_))
                && matches!(
                    self.peek_n(1).kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                )
            {
                // Skip standalone module docstring cleanly
                let _ = self.bump();
                let _ = self.eat(&TokenKind::Newline);
            } else if matches!(start_tok.kind, TokenKind::Indent | TokenKind::Dedent) {
                let _ = self.bump();
            } else {
                let span = start_tok.span;
                let text = self.consume_line_as_foreign_text();
                let id = self.fresh_id();
                self.attach_leading_comments(span.start, CommentAnchor::Node { id: id.clone() });
                self.types.push(TypeDecl::Foreign {
                    id,
                    name: Some(format!(
                        "mpy_foreign_{}",
                        self.types.len().saturating_add(1)
                    )),
                    language: LanguageId::Micropython.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                    span,
                });
            }
            for ty in self.types.iter().skip(first_type) {
                if let TypeDecl::Foreign {
                    name: Some(name), ..
                } = ty
                {
                    self.dynamic_names.insert(name.clone());
                }
            }
        }

        // Synthesize `OB_STARTUP` from collected top-level imperative statements (or prepend them
        // into an explicit `def setup()`), placing synthesized `OB_STARTUP` ahead of `OB_MAIN`.
        if !self.startup_stmts.is_empty() {
            let mut stmts = std::mem::take(&mut self.startup_stmts);
            let locals = std::mem::take(&mut self.startup_locals);
            if let Some(existing_startup) = self.pous.iter_mut().find(|p| {
                matches!(
                    p.kind,
                    PouKind::Ob {
                        ob: ObKind::Startup
                    }
                )
            }) {
                existing_startup.locals.extend(locals);
                if let PouBody::Statements(existing_stmts) = &mut existing_startup.body {
                    stmts.append(existing_stmts);
                    *existing_stmts = stmts;
                }
            } else {
                let span = match (stmts.first(), stmts.last()) {
                    (Some(first), Some(last)) => first.span.merge(last.span),
                    _ => Span::default(),
                };
                let id = self.fresh_id();
                let startup_pou = Pou {
                    id,
                    name: "OB_STARTUP".to_owned(),
                    kind: PouKind::Ob {
                        ob: ObKind::Startup,
                    },
                    preferred_view: Some(dendri_ast::AuthoringLanguage::Micropython),
                    params: Vec::new(),
                    locals,
                    body: PouBody::Statements(stmts),
                    span,
                };
                let main_pos = self
                    .pous
                    .iter()
                    .position(|p| matches!(p.kind, PouKind::Ob { ob: ObKind::Main }));
                if let Some(idx) = main_pos {
                    self.pous.insert(idx, startup_pou);
                } else {
                    self.pous.push(startup_pou);
                }
            }
        }

        self.lower_startup_hardware();
        self.apply_pending_irqs();
        self.reconcile_loop_vars_and_code_types();
        self.flush_remaining_comments();

        BoardProgramBundle {
            program: BoardProgram {
                imports: self.imports.iter().cloned().collect(),
                hardware: std::mem::take(&mut self.hardware),
                types: std::mem::take(&mut self.types),
                data: std::mem::take(&mut self.data),
                modules: Vec::new(),
                pous: std::mem::take(&mut self.pous),
            },
            comments: std::mem::take(&mut self.comments),
            assumptions: Vec::new(),
            presentation: BoardPresentation::default(),
        }
    }

    fn prescan_top_level_types(&mut self) {
        let mut idx = 0usize;
        while idx < self.tokens.len() {
            let is_dataclass = matches!(self.tokens.get(idx).map(|t| &t.kind), Some(TokenKind::At))
                && matches!(
                    self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                    Some(TokenKind::Ident(s)) if s == "dataclass"
                );
            if is_dataclass {
                // Find following `class Name`
                let mut k = idx.saturating_add(2);
                while k < self.tokens.len()
                    && !matches!(
                        self.tokens.get(k).map(|t| &t.kind),
                        Some(TokenKind::KwClass)
                    )
                {
                    k = k.saturating_add(1);
                }
                if let Some(Token {
                    kind: TokenKind::Ident(name),
                    ..
                }) = self.tokens.get(k.saturating_add(1))
                {
                    self.struct_names.insert(name.clone());
                }
                idx = k.saturating_add(1);
                continue;
            }
            if matches!(
                self.tokens.get(idx).map(|t| &t.kind),
                Some(TokenKind::KwClass)
            ) && let Some(Token {
                kind: TokenKind::Ident(name),
                ..
            }) = self.tokens.get(idx.saturating_add(1))
            {
                let mut bases = Vec::new();
                if matches!(
                    self.tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                    Some(TokenKind::LParen)
                ) {
                    let mut k = idx.saturating_add(3);
                    while k < self.tokens.len()
                        && !matches!(self.tokens.get(k).map(|t| &t.kind), Some(TokenKind::RParen))
                    {
                        if let Some(Token {
                            kind: TokenKind::Ident(b),
                            ..
                        }) = self.tokens.get(k)
                        {
                            bases.push(b.clone());
                        }
                        k = k.saturating_add(1);
                    }
                }
                if bases.iter().any(|b| b == "Protocol") {
                    self.iface_names.insert(name.clone());
                } else if bases.iter().any(|b| b == "IntEnum" || b == "Enum") {
                    self.enum_names.insert(name.clone());
                } else if !self.struct_names.contains(name) {
                    self.fb_names.insert(name.clone());
                }
            }
            idx = idx.saturating_add(1);
        }
    }

    fn parse_dotted_ident(&mut self, what: &str) -> (String, Span) {
        let (mut name, mut span) = self.expect_ident(what);
        while self.eat(&TokenKind::Dot) {
            let (seg, seg_sp) = self.expect_ident(what);
            if !seg.is_empty() {
                name.push('.');
                name.push_str(&seg);
            }
            span = span.merge(seg_sp);
        }
        (name, span)
    }

    /// Returns `true` if the file contains a top-level `while True:` / `while 1:` main loop
    /// (at indent depth 0, or directly inside `if __name__ == "__main__":`).
    fn prescan_has_top_level_main_loop(&self) -> bool {
        let mut indent_depth = 0usize;
        let mut idx = 0usize;
        while idx < self.tokens.len() {
            match self.tokens.get(idx).map(|t| &t.kind) {
                Some(TokenKind::Indent) => indent_depth = indent_depth.saturating_add(1),
                Some(TokenKind::Dedent) => indent_depth = indent_depth.saturating_sub(1),
                Some(TokenKind::KwWhile) if indent_depth <= 1 => {
                    let cond_ok = matches!(
                        self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                        Some(TokenKind::KwTrue | TokenKind::IntLit(1))
                    );
                    let colon_ok = matches!(
                        self.tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                        Some(TokenKind::Colon)
                    );
                    if cond_ok && colon_ok {
                        return true;
                    }
                }
                _ => {}
            }
            idx = idx.saturating_add(1);
        }
        false
    }

    fn take_lifecycle_call_pair(&mut self) -> bool {
        let saved = self.pos;
        for (name, ob_kind) in [("setup", ObKind::Startup), ("loop", ObKind::Main)] {
            if !matches!(&self.peek().kind, TokenKind::Ident(found) if found == name)
                || !matches!(self.peek_n(1).kind, TokenKind::LParen)
                || !matches!(self.peek_n(2).kind, TokenKind::RParen)
                || !self
                    .pous
                    .iter()
                    .any(|p| matches!(&p.kind, PouKind::Ob { ob } if *ob == ob_kind))
            {
                self.pos = saved;
                return false;
            }
            self.pos = self.pos.saturating_add(3);
            self.skip_newlines();
        }
        if !self.is_eof() {
            self.pos = saved;
            return false;
        }
        for pou in &mut self.pous {
            if matches!(pou.kind, PouKind::Ob { ob: ObKind::Main })
                && let PouBody::Statements(stmts) = &mut pou.body
                && let [
                    Stmt {
                        kind: StmtKind::While { condition, body },
                        id,
                        ..
                    },
                ] = stmts.as_mut_slice()
                && matches!(condition.kind, ExprKind::Literal(Literal::Bool(true)))
                && body.iter().all(|stmt| {
                    matches!(stmt.kind, StmtKind::Call { .. } | StmtKind::Assign { .. })
                })
            {
                for comment in &mut self.comments {
                    if matches!(&comment.anchor, CommentAnchor::Node { id: anchor } if anchor == id)
                    {
                        comment.anchor = CommentAnchor::Node { id: pou.id.clone() };
                    }
                }
                *stmts = std::mem::take(body);
            }
        }
        true
    }

    fn is_top_level_main_loop_start(&self) -> bool {
        matches!(self.peek().kind, TokenKind::KwWhile)
            && matches!(
                self.peek_n(1).kind,
                TokenKind::KwTrue | TokenKind::IntLit(1)
            )
            && matches!(self.peek_n(2).kind, TokenKind::Colon)
    }

    fn is_if_main_guard(&self) -> bool {
        matches!(self.peek().kind, TokenKind::KwIf)
            && matches!(&self.peek_n(1).kind, TokenKind::Ident(n) if n == "__name__")
            && matches!(self.peek_n(2).kind, TokenKind::EqEq)
            && matches!(&self.peek_n(3).kind, TokenKind::StrLit(s) if s == "__main__")
            && matches!(self.peek_n(4).kind, TokenKind::Colon)
    }

    fn parse_top_level_main_loop(&mut self) {
        let while_tok = self.bump(); // `while`
        let _ = self.bump(); // `True` or `1`
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline after `while True:`");
        let id = self.fresh_id();
        self.attach_leading_comments(while_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(while_tok.line, CommentAnchor::Node { id: id.clone() });
        let saved_diag_len = self.diagnostics.len();
        let (mut locals, raw_stmts, end_sp) = self.parse_indented_body(true);
        // Any parse errors on non-ASL syntax inside `while True:` shouldn't fail the file;
        // granular sanitization isolates unsupported statements as `StmtKind::Foreign`.
        self.diagnostics.truncate(saved_diag_len);
        let mut stmts = self.sanitize_stmts_for_asl(raw_stmts, &mut locals);
        let env = self.build_pou_type_env(&[], &[], &BTreeMap::new(), &locals);
        coerce_mixed_numeric_stmts(&mut stmts, &env, MPY_INT);
        self.pous.push(Pou {
            id,
            name: "OB_MAIN".to_owned(),
            kind: PouKind::Ob { ob: ObKind::Main },
            preferred_view: Some(dendri_ast::AuthoringLanguage::Micropython),
            params: Vec::new(),
            locals,
            body: PouBody::Statements(stmts),
            span: while_tok.span.merge(end_sp),
        });
    }

    fn parse_top_level_startup_stmt(&mut self) {
        let saved_pos = self.pos;
        let saved_diag_len = self.diagnostics.len();
        let start_tok = self.peek().clone();
        let line = start_tok.line;
        if let Some(stmt) = self.parse_stmt()
            && self.diagnostics.len() == saved_diag_len
            && (self.peek().line != line
                || matches!(
                    self.peek().kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                ))
        {
            let mut locals = std::mem::take(&mut self.startup_locals);
            let sanitized = self.sanitize_stmts_for_asl(vec![stmt], &mut locals);
            self.startup_locals = locals;
            self.startup_stmts.extend(sanitized);
            return;
        }
        self.pos = saved_pos;
        self.diagnostics.truncate(saved_diag_len);
        let (text, span) = if matches!(
            start_tok.kind,
            TokenKind::KwIf | TokenKind::KwWhile | TokenKind::KwFor
        ) || matches!(&start_tok.kind, TokenKind::Ident(k) if matches!(k.as_str(), "try" | "with"))
        {
            let end_sp = self.skip_block_and_get_end_span();
            let sp = start_tok.span.merge(end_sp);
            let raw = self
                .src
                .get(usize::try_from(sp.start).unwrap_or(0)..usize::try_from(sp.end).unwrap_or(0))
                .unwrap_or("")
                .trim_end();
            (dedent_foreign_block(raw), sp)
        } else {
            let text = self.consume_line_as_foreign_text();
            (text, start_tok.span)
        };
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
        self.startup_stmts.push(Stmt::new(
            id,
            StmtKind::Foreign {
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text,
                pack_hint: None,
            },
            span,
        ));
    }

    fn build_known_asl_symbols(&self, locals: &[DataDecl]) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut vars: BTreeSet<String> = BTreeSet::new();
        for d in &self.data {
            vars.insert(d.name.clone());
        }
        for h in &self.hardware {
            vars.insert(h.label.clone());
        }
        for l in locals {
            vars.insert(l.name.clone());
        }
        for g in &self.external_globals {
            vars.insert(g.clone());
        }
        for n in &self.fb_names {
            vars.insert(n.clone());
        }
        for n in &self.struct_names {
            vars.insert(n.clone());
        }
        for n in &self.enum_names {
            vars.insert(n.clone());
        }
        for n in &self.iface_names {
            vars.insert(n.clone());
        }
        vars.insert("THIS".to_owned());
        vars.insert("SUPER".to_owned());

        let mut fns: BTreeSet<String> = BTreeSet::new();
        for p in &self.pous {
            if !matches!(p.kind, PouKind::Method { .. }) {
                fns.insert(p.name.clone());
            }
        }
        for f in &self.external_funcs {
            fns.insert(f.clone());
        }
        for std_fn in [
            "WAIT_TIME",
            "WAIT_TIME_US",
            "MILLIS",
            "MICROS",
            "TIME_DIFF",
            "DIGITAL_READ",
            "DIGITAL_WRITE",
            "PIN_CONFIG",
            "PWM_SET_FREQ",
            "PWM_WRITE_U16",
            "ADC_READ_U16",
            "PULSE_IN_US",
            "I2C_INIT",
            "I2C_WRITE_BYTE",
            "IRQ_ATTACH",
            "STR_LEN",
            "STR_CHAR_AT",
            "STR_ORD",
            "STR_CONCAT",
            "INT_TO_STR_PAD",
            "ADC_CODE",
            "PWM_WRITE",
            "ANALOG_TO_CODE",
            "CODE_TO_ANALOG",
            "ANALOG_TO_DUTY",
            "ABS",
            "MIN",
            "MAX",
            "LIMIT",
            "CLAMP",
            "MAP_RANGE",
            "SEL",
            "SIN",
            "COS",
            "TAN",
            "SQRT",
            "EXP",
            "LN",
            "FLOOR",
            "CEIL",
            "BOOL_TO_INT",
            "INT_TO_DINT",
            "DINT_TO_REAL",
            "REAL_TO_DINT",
            "TO_BOOL",
            "TO_DINT",
            "TO_UDINT",
            "TO_REAL",
            "Serial.begin",
            "Serial.print",
            "Serial.println",
            "Serial.write",
            "Serial.flush",
            "Serial.end",
            "Serial.available",
            "Serial.read",
            "DISPLAY_PRINT",
        ] {
            fns.insert(std_fn.to_owned());
        }
        (vars, fns)
    }

    fn sanitize_stmts_for_asl(
        &mut self,
        stmts: Vec<Stmt>,
        locals: &mut Vec<DataDecl>,
    ) -> Vec<Stmt> {
        let (mut known_vars, known_fns) = self.build_known_asl_symbols(locals);
        let mut out = Vec::with_capacity(stmts.len());
        for stmt in stmts {
            out.push(self.sanitize_one_stmt_for_asl(stmt, locals, &mut known_vars, &known_fns));
        }
        out
    }

    fn sanitize_one_stmt_for_asl(
        &mut self,
        stmt: Stmt,
        locals: &mut Vec<DataDecl>,
        known_vars: &mut BTreeSet<String>,
        known_fns: &BTreeSet<String>,
    ) -> Stmt {
        let span = stmt.span;
        let id = stmt.id.clone();
        match stmt.kind {
            StmtKind::Foreign { .. } | StmtKind::Break | StmtKind::Continue => stmt,
            StmtKind::Assign { target, value } => {
                if expr_uses_only_known(&value, known_vars, known_fns) {
                    match &target {
                        LValue::Var { name, span: vsp } => {
                            if !known_vars.contains(name) {
                                let ty = self.infer_expr_type(&value, locals);
                                let lid = self.fresh_id();
                                locals.push(DataDecl {
                                    id: lid,
                                    name: name.clone(),
                                    scope: StorageScope::Var,
                                    ty,
                                    initial: None,
                                    span: *vsp,
                                });
                                known_vars.insert(name.clone());
                            }
                            return Stmt::new(id, StmtKind::Assign { target, value }, span);
                        }
                        LValue::Index { .. } | LValue::Field { .. }
                            if lvalue_uses_only_known(&target, known_vars, known_fns) =>
                        {
                            return Stmt::new(id, StmtKind::Assign { target, value }, span);
                        }
                        LValue::Index { .. } | LValue::Field { .. } => {}
                    }
                }
                self.make_foreign_stmt_from_span(id, span)
            }
            StmtKind::Call { callee, args } => {
                if known_fns.contains(&callee)
                    && args
                        .iter()
                        .all(|a| expr_uses_only_known(&a.value, known_vars, known_fns))
                {
                    Stmt::new(id, StmtKind::Call { callee, args }, span)
                } else {
                    self.make_foreign_stmt_from_span(id, span)
                }
            }
            StmtKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                if lvalue_uses_only_known(&receiver, known_vars, known_fns)
                    && args
                        .iter()
                        .all(|a| expr_uses_only_known(&a.value, known_vars, known_fns))
                {
                    Stmt::new(
                        id,
                        StmtKind::MethodCall {
                            receiver,
                            method,
                            args,
                        },
                        span,
                    )
                } else {
                    self.make_foreign_stmt_from_span(id, span)
                }
            }
            StmtKind::FbInvoke { instance, inputs } => {
                if lvalue_uses_only_known(&instance, known_vars, known_fns)
                    && inputs
                        .iter()
                        .all(|(_, e)| expr_uses_only_known(e, known_vars, known_fns))
                {
                    Stmt::new(id, StmtKind::FbInvoke { instance, inputs }, span)
                } else {
                    self.make_foreign_stmt_from_span(id, span)
                }
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                let conds_ok = expr_uses_only_known(&condition, known_vars, known_fns)
                    && elif_arms
                        .iter()
                        .all(|a| expr_uses_only_known(&a.condition, known_vars, known_fns));
                if !conds_ok {
                    return self.make_foreign_stmt_from_span(id, span);
                }
                let then_clean = then_body
                    .into_iter()
                    .map(|s| self.sanitize_one_stmt_for_asl(s, locals, known_vars, known_fns))
                    .collect();
                let elif_clean = elif_arms
                    .into_iter()
                    .map(|arm| ElifArm {
                        condition: arm.condition,
                        body: arm
                            .body
                            .into_iter()
                            .map(|s| {
                                self.sanitize_one_stmt_for_asl(s, locals, known_vars, known_fns)
                            })
                            .collect(),
                    })
                    .collect();
                let else_clean = else_body
                    .into_iter()
                    .map(|s| self.sanitize_one_stmt_for_asl(s, locals, known_vars, known_fns))
                    .collect();
                Stmt::new(
                    id,
                    StmtKind::If {
                        condition,
                        then_body: then_clean,
                        elif_arms: elif_clean,
                        else_body: else_clean,
                    },
                    span,
                )
            }
            StmtKind::While { condition, body } => {
                if !expr_uses_only_known(&condition, known_vars, known_fns) {
                    return self.make_foreign_stmt_from_span(id, span);
                }
                let body_clean = body
                    .into_iter()
                    .map(|s| self.sanitize_one_stmt_for_asl(s, locals, known_vars, known_fns))
                    .collect();
                Stmt::new(
                    id,
                    StmtKind::While {
                        condition,
                        body: body_clean,
                    },
                    span,
                )
            }
            StmtKind::For {
                counter,
                from,
                to,
                step,
                inclusive,
                body,
            } => {
                if !expr_uses_only_known(&from, known_vars, known_fns)
                    || !expr_uses_only_known(&to, known_vars, known_fns)
                    || !expr_uses_only_known(&step, known_vars, known_fns)
                {
                    return self.make_foreign_stmt_from_span(id, span);
                }
                known_vars.insert(counter.clone());
                let body_clean = body
                    .into_iter()
                    .map(|s| self.sanitize_one_stmt_for_asl(s, locals, known_vars, known_fns))
                    .collect();
                Stmt::new(
                    id,
                    StmtKind::For {
                        counter,
                        from,
                        to,
                        step,
                        inclusive,
                        body: body_clean,
                    },
                    span,
                )
            }
            StmtKind::Switch { .. } | StmtKind::Return { .. } | StmtKind::Wait { .. } => stmt,
        }
    }

    fn make_foreign_stmt_from_span(&self, id: NodeId, span: Span) -> Stmt {
        let raw = self
            .src
            .get(usize::try_from(span.start).unwrap_or(0)..usize::try_from(span.end).unwrap_or(0))
            .unwrap_or("")
            .trim_end();
        Stmt::new(
            id,
            StmtKind::Foreign {
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text: dedent_foreign_block(raw),
                pack_hint: None,
            },
            span,
        )
    }

    fn parse_top_level_compound_foreign(&mut self) {
        let start_tok = self.peek().clone();
        let kw_is_if = matches!(start_tok.kind, TokenKind::KwIf);
        let kw_is_try = matches!(&start_tok.kind, TokenKind::Ident(s) if s == "try");
        let mut end_sp = self.skip_block_and_get_end_span();
        if kw_is_if {
            while matches!(self.peek().kind, TokenKind::KwElif | TokenKind::KwElse) {
                end_sp = self.skip_block_and_get_end_span();
            }
        } else if kw_is_try {
            while matches!(&self.peek().kind, TokenKind::Ident(k) if matches!(k.as_str(), "except" | "finally"))
                || matches!(self.peek().kind, TokenKind::KwElse)
            {
                end_sp = self.skip_block_and_get_end_span();
            }
        }
        let span = start_tok.span.merge(end_sp);
        let raw = self
            .src
            .get(usize::try_from(span.start).unwrap_or(0)..usize::try_from(span.end).unwrap_or(0))
            .unwrap_or("")
            .trim_end();
        let text = dedent_foreign_block(raw);
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.types.push(TypeDecl::Foreign {
            id,
            name: Some(format!("mpy_block_{}", self.types.len().saturating_add(1))),
            language: LanguageId::Micropython.as_str().to_owned(),
            fidelity: ForeignFidelity::F0,
            text,
            pack_hint: None,
            span,
        });
    }

    fn parse_import(&mut self) {
        let start_tok = self.peek().clone();
        let line = start_tok.line;
        if self.eat(&TokenKind::KwFrom) {
            // Optional leading relative dots (`from .base import Valve`, `from ..config import X`)
            let mut leading_dots = 0usize;
            while self.eat(&TokenKind::Dot) {
                leading_dots = leading_dots.saturating_add(1);
            }
            let (module, mut last_span) = if matches!(self.peek().kind, TokenKind::KwImport) {
                (String::new(), start_tok.span)
            } else {
                self.parse_dotted_ident("module")
            };
            let _ = self.require_token(&TokenKind::KwImport, "`import`");
            let has_parens = self.eat(&TokenKind::LParen);
            let mut imported_aliases: Vec<(String, String)> = Vec::new();
            let mut bindings = BTreeSet::new();
            if self.eat(&TokenKind::Star) {
                last_span = self
                    .tokens
                    .get(self.pos.saturating_sub(1))
                    .map_or(last_span, |t| t.span);
            } else {
                loop {
                    if has_parens && matches!(self.peek().kind, TokenKind::RParen) {
                        break;
                    }
                    let (sym, sym_sp) = self.expect_ident("imported symbol");
                    last_span = sym_sp;
                    if self.eat(&TokenKind::KwAs) {
                        let (alias, alias_sp) = self.expect_ident("alias");
                        last_span = alias_sp;
                        if !alias.is_empty() && !sym.is_empty() {
                            bindings.insert(alias.clone());
                            imported_aliases.push((alias, sym));
                        }
                    } else {
                        bindings.insert(sym);
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            if has_parens {
                last_span = self.require_token(&TokenKind::RParen, "`)`");
            }
            let _ = self.eat(&TokenKind::Newline);
            let span = start_tok.span.merge(last_span);
            let raw_text = self
                .src
                .get(
                    usize::try_from(span.start).unwrap_or(0)
                        ..usize::try_from(span.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim_end()
                .to_owned();
            let foreign_name = format!("import_{}", module.replace('.', "_"));
            if leading_dots == 0 {
                if raw_text
                    .split_whitespace()
                    .eq(["from", "builtins", "import", "object", "as", "Protocol"])
                {
                    return;
                }
                match module.as_str() {
                    "string.templatelib" => {
                        self.module_aliases.insert(module.clone(), module);
                        for (alias, sym) in imported_aliases {
                            self.symbol_aliases.insert(alias, sym);
                        }
                        return;
                    }
                    "machine" | "time" | "utime" => {
                        self.imports.insert("std.mpy.*".to_owned());
                        for (alias, sym) in imported_aliases {
                            self.symbol_aliases.insert(alias, sym);
                        }
                        return;
                    }
                    "math" | "typing" | "dataclasses" | "enum" | "micropython" => {
                        for (alias, sym) in imported_aliases {
                            self.symbol_aliases.insert(alias, sym);
                        }
                        return;
                    }
                    _ => {}
                }
            }
            let lookup_key = if leading_dots > 0 {
                format!("{}{module}", ".".repeat(leading_dots))
            } else {
                module.clone()
            };
            if let Some(resolved_mod) = self
                .local_modules
                .get(&lookup_key)
                .or_else(|| self.local_modules.get(&module))
                .cloned()
            {
                self.imports.insert(format!("project.{resolved_mod}"));
                let aliases: BTreeMap<_, _> = imported_aliases.into_iter().collect();
                for binding in bindings {
                    let sym = aliases.get(&binding).unwrap_or(&binding);
                    if self
                        .dynamic_exports
                        .get(&resolved_mod)
                        .is_some_and(|names| names.contains(sym))
                    {
                        self.dynamic_names.insert(binding.clone());
                    }
                    let resolved = self
                        .scoped_globals
                        .get(&resolved_mod)
                        .and_then(|names| names.get(sym))
                        .unwrap_or(sym);
                    if resolved != &binding {
                        self.symbol_aliases
                            .insert(binding.clone(), resolved.clone());
                    }
                }
                if aliases.is_empty() || !self.scoped_globals.contains_key(&resolved_mod) {
                    return;
                }
                // A Python consumer can still use the original import aliases in F0 text.
            } else {
                self.dynamic_names.extend(bindings);
            }
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(foreign_name),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text: raw_text,
                pack_hint: None,
                span,
            });
        } else if self.eat(&TokenKind::KwImport) {
            let (module, mut last_span) = self.parse_dotted_ident("module");
            let mut alias_name: Option<String> = None;
            if self.eat(&TokenKind::KwAs) {
                let (alias, alias_sp) = self.expect_ident("alias");
                last_span = alias_sp;
                if !alias.is_empty() {
                    alias_name = Some(alias);
                }
            }
            let _ = self.eat(&TokenKind::Newline);
            let span = start_tok.span.merge(last_span);
            let raw_text = self
                .src
                .get(
                    usize::try_from(span.start).unwrap_or(0)
                        ..usize::try_from(span.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim_end()
                .to_owned();
            let foreign_name = format!("import_{}", module.replace('.', "_"));
            let bound_name = alias_name.unwrap_or_else(|| module.clone());
            match module.as_str() {
                "machine" | "time" | "utime" => {
                    self.imports.insert("std.mpy.*".to_owned());
                    let canonical = if module == "utime" { "time" } else { &module };
                    self.module_aliases.insert(bound_name, canonical.to_owned());
                    return;
                }
                "math" | "typing" | "dataclasses" | "enum" | "micropython" => {
                    self.module_aliases.insert(bound_name, module);
                    return;
                }
                _ => {}
            }
            if let Some(resolved_mod) = self.local_modules.get(&module).cloned() {
                self.imports.insert(format!("project.{resolved_mod}"));
                self.module_aliases.insert(bound_name, resolved_mod);
                return;
            }
            self.dynamic_names.insert(bound_name);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(foreign_name),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text: raw_text,
                pack_hint: None,
                span,
            });
        }
    }

    fn parse_decorated_item(&mut self) {
        let start_tok = self.bump(); // `@`
        let (dec_name, _) = self.expect_ident("decorator");
        // Skip optional decorator args `(...)`
        if self.eat(&TokenKind::LParen) {
            let mut depth = 1usize;
            while !self.is_eof() && depth > 0 {
                let t = self.bump();
                if matches!(t.kind, TokenKind::LParen) {
                    depth = depth.saturating_add(1);
                } else if matches!(t.kind, TokenKind::RParen) {
                    depth = depth.saturating_sub(1);
                }
            }
        }
        let _ = self.eat(&TokenKind::Newline);
        self.skip_newlines();
        if dec_name == "dataclass" && matches!(self.peek().kind, TokenKind::KwClass) {
            self.parse_class_decl(true);
        } else {
            // Preserve unknown decorated declaration verbatim as Foreign(F0)
            let span = start_tok.span.merge(self.skip_block_and_get_end_span());
            let raw = self
                .src
                .get(
                    usize::try_from(span.start).unwrap_or(0)
                        ..usize::try_from(span.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim_end()
                .to_owned();
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(format!("decorated_{dec_name}")),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text: raw,
                pack_hint: None,
                span,
            });
        }
    }

    fn parse_class_decl(&mut self, is_dataclass: bool) {
        let saved_pos = self.pos;
        let start_tok = self.bump(); // `class`
        let (name, name_span) = self.expect_ident("class");
        let mut bases: Vec<String> = Vec::new();
        if self.eat(&TokenKind::LParen) {
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                let (b, _) = self.expect_ident("base class");
                if !b.is_empty() {
                    bases.push(b);
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let _ = self.require_token(&TokenKind::RParen, "`)`");
        }
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline after class header");
        let _ = self.require_token(&TokenKind::Indent, "indented class body");

        let is_protocol = bases.iter().any(|b| b == "Protocol");
        let is_enum = bases.iter().any(|b| b == "IntEnum" || b == "Enum");
        let is_abstract_iface = !is_protocol
            && !is_enum
            && !is_dataclass
            && self.class_body_is_abstract_interface(&bases);

        // Dynamic Python classes (concrete non-Protocol base classes, driver classes using
        // `try/except`/`raise`/I2C/dict/Pin/PWM/ADC/non-range `for`) are preserved verbatim
        // as `TypeDecl::Foreign(F0)` so real-world modular MicroPython drivers validate cleanly
        // and round-trip losslessly, while pure-logic classes and abstract contract interfaces
        // lower natively into `asl-oop@1`.
        if !is_protocol
            && !is_abstract_iface
            && !is_enum
            && !is_dataclass
            && !self.class_body_is_strict_asl_fb(&bases)
        {
            self.pos = saved_pos;
            let end_sp = self.skip_block_and_get_end_span();
            let span = start_tok.span.merge(end_sp);
            let raw = self
                .src
                .get(
                    usize::try_from(span.start).unwrap_or(0)
                        ..usize::try_from(span.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim_end();
            let text = dedent_foreign_block(raw);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.fb_names.remove(&name);
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(name),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text,
                pack_hint: None,
                span,
            });
            return;
        }

        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(start_tok.line, CommentAnchor::Node { id: id.clone() });

        if is_protocol || is_abstract_iface {
            self.fb_names.remove(&name);
            self.iface_names.insert(name.clone());
            let extends: Vec<String> = bases.into_iter().filter(|b| b != "Protocol").collect();
            let mut methods: Vec<MethodSignature> = Vec::new();
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Dedent) {
                self.skip_newlines();
                if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                    break;
                }
                if self.eat(&TokenKind::KwPass) || self.eat(&TokenKind::Ellipsis) {
                    let _ = self.eat(&TokenKind::Newline);
                    continue;
                }
                if matches!(self.peek().kind, TokenKind::StrLit(_))
                    && matches!(
                        self.peek_n(1).kind,
                        TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                    )
                {
                    let _ = self.bump();
                    let _ = self.eat(&TokenKind::Newline);
                    continue;
                }
                if matches!(self.peek().kind, TokenKind::KwDef) {
                    let sig = self.parse_protocol_method_sig(is_abstract_iface);
                    methods.push(sig);
                } else {
                    let _ = self.consume_line_as_foreign_text();
                }
            }
            let end_span = self.require_token(&TokenKind::Dedent, "dedent");
            for m in &methods {
                self.method_returns
                    .insert((name.clone(), m.name.clone()), m.return_type.clone());
                self.method_params
                    .insert((name.clone(), m.name.clone()), m.params.clone());
            }
            self.types.push(TypeDecl::Interface {
                id,
                name,
                extends,
                methods,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        if is_enum {
            let mut variants: Vec<EnumVariant> = Vec::new();
            let mut next_val: i128 = 0;
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Dedent) {
                self.skip_newlines();
                if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                    break;
                }
                if self.eat(&TokenKind::KwPass) {
                    let _ = self.eat(&TokenKind::Newline);
                    continue;
                }
                let (vname, _vspan) = self.expect_ident("enum variant");
                let val = if self.eat(&TokenKind::Assign) {
                    let e = self.parse_expr();
                    eval_const_int(&e).unwrap_or(next_val)
                } else {
                    next_val
                };
                next_val = val.saturating_add(1);
                let _ = self.eat(&TokenKind::Newline);
                variants.push(EnumVariant {
                    name: vname,
                    value: i64::try_from(val).unwrap_or(0),
                });
            }
            let end_span = self.require_token(&TokenKind::Dedent, "dedent");
            self.types.push(TypeDecl::Enum {
                id,
                name,
                backing: MPY_INT,
                variants,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        if is_dataclass {
            let mut fields: Vec<StructField> = Vec::new();
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Dedent) {
                self.skip_newlines();
                if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                    break;
                }
                if matches!(self.peek().kind, TokenKind::KwDef) {
                    let _ = self.skip_block_and_get_end_span();
                    continue;
                }
                if self.eat(&TokenKind::KwPass) {
                    let _ = self.eat(&TokenKind::Newline);
                    continue;
                }
                let (fname, _fspan) = self.expect_ident("struct field");
                let _ = self.require_token(&TokenKind::Colon, "`:`");
                let fty = self.parse_type_annotation();
                if self.eat(&TokenKind::Assign) {
                    let _ = self.parse_expr();
                }
                let _ = self.eat(&TokenKind::Newline);
                fields.push(StructField {
                    name: fname,
                    ty: fty,
                });
            }
            let end_span = self.require_token(&TokenKind::Dedent, "dedent");
            self.types.push(TypeDecl::Struct {
                id,
                name,
                fields,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        // Function Block class (`asl-oop@1`): single FB base (`EXTENDS`), interface bases
        // (`IMPLEMENTS`), fields & constants from class body or `__init__`, methods from
        // `def m(self, ...)`, optional `def __call__(self, ...)` as FB body.
        let mut base_fb: Option<String> = None;
        let mut iface_bases: Vec<String> = Vec::new();
        for b in bases {
            if self.iface_names.contains(b.as_str()) {
                iface_bases.push(b);
            } else if self.fb_names.contains(b.as_str()) && base_fb.is_none() {
                base_fb = Some(b);
            } else {
                iface_bases.push(b);
            }
        }
        let mut inherited_fields: BTreeMap<String, TypeRef> = BTreeMap::new();
        if let Some(ref bfb) = base_fb {
            self.fb_extends.insert(name.clone(), bfb.clone());
            self.collect_inherited_fb_fields(bfb, &mut inherited_fields);
            let base_rets: Vec<(String, TypeRef)> = self
                .method_returns
                .iter()
                .filter(|((owner, _), _)| owner == bfb)
                .map(|((_, m), r)| (m.clone(), r.clone()))
                .collect();
            for (m, r) in base_rets {
                self.method_returns.entry((name.clone(), m)).or_insert(r);
            }
            let base_params: Vec<(String, Vec<ParamDecl>)> = self
                .method_params
                .iter()
                .filter(|((owner, _), _)| owner == bfb)
                .map(|((_, m), ps)| (m.clone(), ps.clone()))
                .collect();
            for (m, ps) in base_params {
                self.method_params.entry((name.clone(), m)).or_insert(ps);
            }
        }
        // Inherit interface method signatures so overriding methods without annotations receive
        // their contract parameter & return types (e.g. `Display.show_message(self, text: str)`).
        let mut iface_method_params: BTreeMap<String, Vec<ParamDecl>> = BTreeMap::new();
        let mut iface_method_rets: BTreeMap<String, TypeRef> = BTreeMap::new();
        for iface in &iface_bases {
            for ((owner, m), ps) in &self.method_params {
                if owner == iface {
                    iface_method_params
                        .entry(m.clone())
                        .or_insert_with(|| ps.clone());
                }
            }
            for ((owner, m), r) in &self.method_returns {
                if owner == iface {
                    iface_method_rets
                        .entry(m.clone())
                        .or_insert_with(|| r.clone());
                }
            }
        }

        let mut fb_locals: Vec<DataDecl> = Vec::new();
        let mut fb_params: Vec<ParamDecl> = Vec::new();
        let mut fb_body: Vec<Stmt> = Vec::new();
        let mut parsed_methods: Vec<ParsedMethod> = Vec::new();

        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Dedent) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            if matches!(self.peek().kind, TokenKind::StrLit(_))
                && matches!(
                    self.peek_n(1).kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                )
            {
                // Skip standalone docstring inside class body
                let _ = self.bump();
                let _ = self.eat(&TokenKind::Newline);
                continue;
            }
            if self.eat(&TokenKind::KwPass) {
                let _ = self.eat(&TokenKind::Newline);
                continue;
            }
            if matches!(self.peek().kind, TokenKind::KwDef) {
                let def_tok = self.peek().clone();
                let method_name = if let TokenKind::Ident(n) = self.peek_n(1).kind.clone() {
                    n
                } else {
                    String::new()
                };
                if method_name == "__init__" {
                    if let Some(init_method) = self.parse_fb_init_into_locals(
                        &name,
                        base_fb.as_deref(),
                        &inherited_fields,
                        &mut fb_locals,
                    ) {
                        self.fb_has_init.insert(name.clone());
                        self.method_returns.insert(
                            (name.clone(), init_method.name.clone()),
                            init_method.return_type.clone(),
                        );
                        self.method_params.insert(
                            (name.clone(), init_method.name.clone()),
                            init_method.params.clone(),
                        );
                        parsed_methods.push(init_method);
                    }
                } else if method_name == "__call__" {
                    let m = self.parse_method(
                        &name,
                        def_tok.line,
                        &fb_locals,
                        &inherited_fields,
                        None,
                        None,
                    );
                    fb_locals.extend(m.locals);
                    fb_params = m.params;
                    fb_body = m.body;
                } else {
                    let iface_ps = iface_method_params.get(&method_name).map(Vec::as_slice);
                    let iface_ret = iface_method_rets.get(&method_name);
                    let m = self.parse_method(
                        &name,
                        def_tok.line,
                        &fb_locals,
                        &inherited_fields,
                        iface_ps,
                        iface_ret,
                    );
                    self.method_returns
                        .insert((name.clone(), m.name.clone()), m.return_type.clone());
                    self.method_params
                        .insert((name.clone(), m.name.clone()), m.params.clone());
                    parsed_methods.push(m);
                }
            } else if matches!(self.peek().kind, TokenKind::Ident(_)) {
                // Class-level field or constant declaration: `speed: int = 0`, `OFFSET: Final[int] = 7`,
                // `is_open = False`, or `LCD_CLR = 0x01`.
                let ftok = self.peek().clone();
                let (fname, fspan) = self.expect_ident("field");
                if self.eat(&TokenKind::Colon) {
                    let (fty, is_const) = self.parse_type_annotation_with_final();
                    let initial = if self.eat(&TokenKind::Assign) {
                        Some(self.parse_expr())
                    } else {
                        None
                    };
                    let _ = self.eat(&TokenKind::Newline);
                    let fid = self.fresh_id();
                    self.attach_leading_comments(
                        ftok.span.start,
                        CommentAnchor::Node { id: fid.clone() },
                    );
                    self.attach_trailing_comment(
                        ftok.line,
                        CommentAnchor::Node { id: fid.clone() },
                    );
                    if is_const && let Some(ref init_e) = initial {
                        self.fb_const_inits
                            .insert((name.clone(), fname.clone()), init_e.clone());
                    }
                    fb_locals.push(DataDecl {
                        id: fid,
                        name: fname,
                        scope: if is_const {
                            StorageScope::Const
                        } else {
                            StorageScope::Var
                        },
                        ty: fty,
                        initial,
                        span: fspan,
                    });
                } else if self.eat(&TokenKind::Assign) {
                    let init_expr = self.parse_expr();
                    let end_sp = init_expr.span;
                    let _ = self.eat(&TokenKind::Newline);
                    let fty = self.infer_expr_type(&init_expr, &[]);
                    let is_const = is_all_caps_const_name(&fname);
                    let fid = self.fresh_id();
                    self.attach_leading_comments(
                        ftok.span.start,
                        CommentAnchor::Node { id: fid.clone() },
                    );
                    self.attach_trailing_comment(
                        ftok.line,
                        CommentAnchor::Node { id: fid.clone() },
                    );
                    if is_const {
                        self.fb_const_inits
                            .insert((name.clone(), fname.clone()), init_expr.clone());
                    }
                    fb_locals.push(DataDecl {
                        id: fid,
                        name: fname,
                        scope: if is_const {
                            StorageScope::Const
                        } else {
                            StorageScope::Var
                        },
                        ty: fty,
                        initial: Some(init_expr),
                        span: fspan.merge(end_sp),
                    });
                } else {
                    let _ = self.consume_line_as_foreign_text();
                }
            } else {
                let _ = self.consume_line_as_foreign_text();
            }
        }
        let end_span = self.require_token(&TokenKind::Dedent, "dedent");
        let full_span = start_tok.span.merge(end_span);

        if let Some(bfb) = base_fb {
            let ext_id = self.fresh_id();
            self.types.push(TypeDecl::Extends {
                id: ext_id,
                fb_name: name.clone(),
                base_fb: bfb,
                span: name_span,
            });
        }
        if !iface_bases.is_empty() {
            let impl_id = self.fresh_id();
            self.types.push(TypeDecl::Implements {
                id: impl_id,
                fb_name: name.clone(),
                interfaces: iface_bases,
                span: name_span,
            });
        }

        let mut all_fields = inherited_fields;
        for l in &fb_locals {
            all_fields.insert(l.name.clone(), l.ty.clone());
        }
        self.fb_fields.insert(name.clone(), all_fields);
        if parsed_methods.iter().any(|m| m.name == "init") {
            self.fb_has_init.insert(name.clone());
        }
        for m in &parsed_methods {
            self.method_returns
                .insert((name.clone(), m.name.clone()), m.return_type.clone());
            self.method_params
                .insert((name.clone(), m.name.clone()), m.params.clone());
        }

        self.pous.push(Pou {
            id,
            name: name.clone(),
            kind: PouKind::Fb,
            preferred_view: Some(dendri_ast::AuthoringLanguage::Micropython),
            params: fb_params,
            locals: fb_locals,
            body: PouBody::Statements(fb_body),
            span: full_span,
        });

        for m in parsed_methods {
            self.pous.push(Pou {
                id: m.id,
                name: m.name,
                kind: PouKind::Method {
                    owner_fb: name.clone(),
                    access: m.access,
                    return_type: m.return_type,
                },
                preferred_view: Some(dendri_ast::AuthoringLanguage::Micropython),
                params: m.params,
                locals: m.locals,
                body: PouBody::Statements(m.body),
                span: m.span,
            });
        }
    }

    fn collect_inherited_fb_fields(&self, base_fb: &str, out: &mut BTreeMap<String, TypeRef>) {
        let mut visited = BTreeSet::new();
        let mut chain = Vec::new();
        let mut cur = Some(base_fb.to_owned());
        while let Some(fb) = cur {
            if !visited.insert(fb.clone()) {
                break;
            }
            chain.push(fb.clone());
            cur = self.fb_extends.get(&fb).cloned();
        }
        for fb in chain.into_iter().rev() {
            if let Some(fields) = self.fb_fields.get(&fb) {
                for (k, v) in fields {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
    }

    fn lookup_fb_const_init(&self, fb_name: &str, const_name: &str) -> Option<Expr> {
        let mut visited = BTreeSet::new();
        let mut cur = Some(fb_name.to_owned());
        while let Some(fb) = cur {
            if !visited.insert(fb.clone()) {
                break;
            }
            if let Some(expr) = self
                .fb_const_inits
                .get(&(fb.clone(), const_name.to_owned()))
            {
                return Some(expr.clone());
            }
            cur = self.fb_extends.get(&fb).cloned();
        }
        None
    }

    fn parse_protocol_method_sig(&mut self, infer_abstract_hints: bool) -> MethodSignature {
        let start = self.bump().span; // `def`
        let (name, _) = self.expect_ident("protocol method");
        let (mut params, annotated_params) = self.parse_param_list_with_annotated(true);
        if infer_abstract_hints {
            for p in &mut params {
                if !annotated_params.contains(&p.name)
                    && let Some(hint) = infer_param_type_from_name(&p.name)
                {
                    p.ty = hint;
                }
            }
        }
        let return_type = if self.eat(&TokenKind::Arrow) {
            self.parse_type_annotation()
        } else if infer_abstract_hints && (name.starts_with("read_") || name.starts_with("get_")) {
            TypeRef::scalar(MPY_INT)
        } else if infer_abstract_hints
            && (name.starts_with("is_") || name.starts_with("has_") || name.ends_with("_pressed"))
        {
            TypeRef::scalar(ScalarType::Bool)
        } else {
            TypeRef::Void
        };
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        if self.eat(&TokenKind::Ellipsis) || self.eat(&TokenKind::KwPass) {
            let _ = self.eat(&TokenKind::Newline);
        } else {
            let _ = self.eat(&TokenKind::Newline);
            if self.eat(&TokenKind::Indent) {
                let mut depth = 1usize;
                while !self.is_eof() && depth > 0 {
                    if matches!(self.peek().kind, TokenKind::Indent) {
                        depth = depth.saturating_add(1);
                    } else if matches!(self.peek().kind, TokenKind::Dedent) {
                        depth = depth.saturating_sub(1);
                    }
                    let _ = self.bump();
                }
            }
        }
        let _ = start;
        MethodSignature {
            name,
            params,
            return_type,
        }
    }

    fn parse_fb_init_into_locals(
        &mut self,
        owner_fb: &str,
        base_fb: Option<&str>,
        inherited_fields: &BTreeMap<String, TypeRef>,
        locals: &mut Vec<DataDecl>,
    ) -> Option<ParsedMethod> {
        let def_tok = self.bump(); // `def`
        let _ = self.expect_ident("__init__");
        let (mut init_params, annotated_params) = self.parse_param_list_with_annotated(true);
        if self.eat(&TokenKind::Arrow) {
            let _ = self.parse_type_annotation();
        }
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline");
        let _ = self.require_token(&TokenKind::Indent, "indent");

        let mut param_types: BTreeMap<String, TypeRef> = init_params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect();
        let has_params = !init_params.is_empty();
        let mut has_imperative_stmts = false;
        let mut init_stmts: Vec<Stmt> = Vec::new();
        let mut init_locals: Vec<DataDecl> = Vec::new();
        let base_has_init = base_fb.is_some_and(|b| self.fb_has_init.contains(b));
        let prev_owner = self.in_method_owner.replace(owner_fb.to_owned());
        self.local_hw_handles.clear();

        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Dedent) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            if matches!(self.peek().kind, TokenKind::StrLit(_))
                && matches!(
                    self.peek_n(1).kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                )
            {
                let _ = self.bump();
                let _ = self.eat(&TokenKind::Newline);
                continue;
            }
            if self.eat(&TokenKind::KwPass) {
                let _ = self.eat(&TokenKind::Newline);
                continue;
            }
            let start_tok = self.peek().clone();
            // Case 1: Tuple unpack onto `self` fields (`self._min, self._max = min_duty, max_duty`)
            if matches!(&start_tok.kind, TokenKind::Ident(s) if s == "self")
                && matches!(self.peek_n(1).kind, TokenKind::Dot)
                && matches!(self.peek_n(2).kind, TokenKind::Ident(_))
                && matches!(self.peek_n(3).kind, TokenKind::Comma)
            {
                let mut fields: Vec<(String, Span)> = Vec::new();
                while matches!(&self.peek().kind, TokenKind::Ident(s) if s == "self")
                    && matches!(self.peek_n(1).kind, TokenKind::Dot)
                {
                    let st_sp = self.bump().span; // `self`
                    let _ = self.bump(); // `.`
                    let (fname, fspan) = self.expect_ident("field");
                    fields.push((fname, st_sp.merge(fspan)));
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let _ = self.require_token(&TokenKind::Assign, "`=`");
                let mut rhs_exprs: Vec<Expr> = Vec::new();
                while !self.is_eof()
                    && !matches!(self.peek().kind, TokenKind::Newline | TokenKind::Dedent)
                {
                    rhs_exprs.push(self.parse_expr());
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let _ = self.eat(&TokenKind::Newline);
                for ((fname, fspan), val) in fields.into_iter().zip(rhs_exprs) {
                    let known_field_ty = inherited_fields
                        .get(&fname)
                        .or_else(|| locals.iter().find(|l| l.name == fname).map(|l| &l.ty))
                        .cloned();
                    if let (Some(kty), ExprKind::Ident(pn)) = (&known_field_ty, &val.kind)
                        && !annotated_params.contains(pn)
                    {
                        param_types.insert(pn.clone(), kty.clone());
                        if let Some(p) = init_params.iter_mut().find(|p| p.name == *pn) {
                            p.ty = kty.clone();
                        }
                    }
                    let ty = known_field_ty.clone().unwrap_or_else(|| {
                        if let ExprKind::Ident(pn) = &val.kind
                            && let Some(pt) = param_types.get(pn)
                        {
                            pt.clone()
                        } else {
                            self.infer_expr_type(&val, &[])
                        }
                    });
                    let already_declared = inherited_fields.contains_key(&fname)
                        || locals.iter().any(|l| l.name == fname);
                    if !already_declared {
                        let field_initial = if has_params {
                            if matches!(val.kind, ExprKind::Literal(_)) {
                                Some(val.clone())
                            } else {
                                default_literal_expr_for_type(&ty, fspan)
                            }
                        } else {
                            Some(val.clone())
                        };
                        let fid = self.fresh_id();
                        locals.push(DataDecl {
                            id: fid,
                            name: fname.clone(),
                            scope: StorageScope::Var,
                            ty,
                            initial: field_initial,
                            span: fspan,
                        });
                    } else if !has_params {
                        has_imperative_stmts = true;
                    }
                    let st_id = self.fresh_id();
                    let st_span = fspan.merge(val.span);
                    init_stmts.push(Stmt::new(
                        st_id,
                        StmtKind::Assign {
                            target: LValue::Field {
                                base: Box::new(LValue::Var {
                                    name: "THIS".to_owned(),
                                    span: start_tok.span,
                                }),
                                field: fname,
                                span: fspan,
                            },
                            value: val,
                        },
                        st_span,
                    ));
                }
            } else if matches!(&start_tok.kind, TokenKind::Ident(s) if s == "self")
                && matches!(self.peek_n(1).kind, TokenKind::Dot)
                && matches!(self.peek_n(2).kind, TokenKind::Ident(_))
                && matches!(self.peek_n(3).kind, TokenKind::Assign | TokenKind::Colon)
            {
                // Case 2: Single field declaration/assignment (`self.x[: ty] = expr`)
                let _ = self.bump(); // `self`
                let _ = self.bump(); // `.`
                let (fname, fspan) = self.expect_ident("field");
                let explicit_ty = if self.eat(&TokenKind::Colon) {
                    Some(self.parse_type_annotation())
                } else {
                    None
                };
                let mut rhs_expr = if self.eat(&TokenKind::Assign) {
                    Some(self.parse_expr())
                } else {
                    None
                };
                let _ = self.eat(&TokenKind::Newline);

                // Phase 3 & 4: Lower dynamic hardware handle constructors (`Pin`, `PWM`, `ADC`, `I2C`)
                // AND sub-FB composition (`self._dev = HCSR04(...)`, `self._lcd = I2cLcd(...)`)!
                let mut extra_hw_stmt: Option<StmtKind> = None;
                let mut sub_fb_ctor: Option<(String, Vec<CallArg>, Span)> = None;
                if let Some(Expr {
                    kind: ExprKind::Call { callee, args },
                    span: call_sp,
                }) = rhs_expr.clone()
                {
                    let this_field_expr = Expr::new(
                        ExprKind::Field {
                            base: Box::new(Expr::new(
                                ExprKind::Ident("THIS".to_owned()),
                                start_tok.span,
                            )),
                            field: fname.clone(),
                        },
                        fspan,
                    );
                    if self.fb_names.contains(&callee) {
                        let norm_args = self.normalize_fb_method_args(&callee, "init", args);
                        sub_fb_ctor = Some((callee, norm_args, call_sp));
                        rhs_expr = None;
                    } else if callee == "Pin"
                        && let Some((pin_val, opt_cfg)) = extract_pin_ctor_args(&args)
                    {
                        self.fb_hw_handles
                            .insert((owner_fb.to_owned(), fname.clone()), MpyHandleKind::Pin);
                        self.imports.insert("std.mpy.*".to_owned());
                        rhs_expr = Some(pin_val);
                        if let Some((mode_v, pull_v)) = opt_cfg {
                            has_imperative_stmts = true;
                            extra_hw_stmt = Some(StmtKind::Call {
                                callee: "PIN_CONFIG".to_owned(),
                                args: vec![
                                    CallArg {
                                        name: None,
                                        value: this_field_expr,
                                        span: fspan,
                                    },
                                    CallArg {
                                        name: None,
                                        value: Expr::new(
                                            ExprKind::Literal(Literal::Int(mode_v)),
                                            call_sp,
                                        ),
                                        span: call_sp,
                                    },
                                    CallArg {
                                        name: None,
                                        value: Expr::new(
                                            ExprKind::Literal(Literal::Int(pull_v)),
                                            call_sp,
                                        ),
                                        span: call_sp,
                                    },
                                ],
                            });
                        }
                    } else if callee == "PWM"
                        && let Some((pin_val, opt_freq)) = extract_pwm_ctor_args(&args)
                    {
                        self.fb_hw_handles
                            .insert((owner_fb.to_owned(), fname.clone()), MpyHandleKind::Pwm);
                        self.imports.insert("std.mpy.*".to_owned());
                        rhs_expr = Some(pin_val);
                        if let Some(freq_expr) = opt_freq {
                            has_imperative_stmts = true;
                            extra_hw_stmt = Some(StmtKind::Call {
                                callee: "PWM_SET_FREQ".to_owned(),
                                args: vec![
                                    CallArg {
                                        name: None,
                                        value: this_field_expr,
                                        span: fspan,
                                    },
                                    CallArg {
                                        name: None,
                                        value: freq_expr,
                                        span: call_sp,
                                    },
                                ],
                            });
                        }
                    } else if callee == "ADC"
                        && let Some(pin_val) = extract_adc_ctor_arg(&args)
                    {
                        self.fb_hw_handles
                            .insert((owner_fb.to_owned(), fname.clone()), MpyHandleKind::Adc);
                        self.imports.insert("std.mpy.*".to_owned());
                        rhs_expr = Some(pin_val);
                    } else if callee == "I2C_INIT" {
                        self.fb_hw_handles
                            .insert((owner_fb.to_owned(), fname.clone()), MpyHandleKind::I2c);
                        self.imports.insert("std.mpy.*".to_owned());
                        has_imperative_stmts = true;
                    }
                }

                if let Some((sub_fb_name, sub_args, call_sp)) = sub_fb_ctor {
                    let sub_ty = TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: sub_fb_name.clone(),
                        },
                    };
                    let already_declared = inherited_fields.contains_key(&fname)
                        || locals.iter().any(|l| l.name == fname);
                    if !already_declared {
                        let fid = self.fresh_id();
                        self.attach_leading_comments(
                            start_tok.span.start,
                            CommentAnchor::Node { id: fid.clone() },
                        );
                        self.attach_trailing_comment(
                            start_tok.line,
                            CommentAnchor::Node { id: fid.clone() },
                        );
                        locals.push(DataDecl {
                            id: fid,
                            name: fname.clone(),
                            scope: StorageScope::Var,
                            ty: sub_ty,
                            initial: None,
                            span: start_tok.span.merge(fspan),
                        });
                    }
                    // Emit `THIS.<field>.init(args...)` unless this is the canonical parameterless
                    // default-init form `self._lcd: I2cLcd = I2cLcd()` where `init` requires args.
                    let min_req_init = self
                        .method_params
                        .get(&(sub_fb_name.clone(), "init".to_owned()))
                        .map_or(0, |ps| {
                            ps.iter().filter(|p| p.default_value.is_none()).count()
                        });
                    let should_call_init = !sub_args.is_empty()
                        || (self.fb_has_init.contains(&sub_fb_name)
                            && min_req_init == 0
                            && (has_params || explicit_ty.is_none()));
                    if should_call_init {
                        has_imperative_stmts = true;
                        let st_id = self.fresh_id();
                        init_stmts.push(Stmt::new(
                            st_id,
                            StmtKind::MethodCall {
                                receiver: LValue::Field {
                                    base: Box::new(LValue::Var {
                                        name: "THIS".to_owned(),
                                        span: start_tok.span,
                                    }),
                                    field: fname,
                                    span: start_tok.span.merge(fspan),
                                },
                                method: "init".to_owned(),
                                args: sub_args,
                            },
                            start_tok.span.merge(call_sp),
                        ));
                    }
                    continue;
                }

                let known_field_ty = inherited_fields
                    .get(&fname)
                    .or_else(|| locals.iter().find(|l| l.name == fname).map(|l| &l.ty))
                    .cloned();
                if let (
                    Some(kty),
                    Some(Expr {
                        kind: ExprKind::Ident(pn),
                        ..
                    }),
                ) = (&known_field_ty, &rhs_expr)
                    && !annotated_params.contains(pn)
                {
                    param_types.insert(pn.clone(), kty.clone());
                    if let Some(p) = init_params.iter_mut().find(|p| p.name == *pn) {
                        p.ty = kty.clone();
                    }
                }
                let ty = explicit_ty
                    .or_else(|| known_field_ty.clone())
                    .unwrap_or_else(|| {
                        rhs_expr.as_ref().map_or_else(
                            || TypeRef::scalar(MPY_INT),
                            |e| {
                                if let ExprKind::Ident(pn) = &e.kind
                                    && let Some(pt) = param_types.get(pn)
                                {
                                    pt.clone()
                                } else {
                                    self.infer_expr_type(e, &[])
                                }
                            },
                        )
                    });
                let rhs_is_literal = rhs_expr
                    .as_ref()
                    .is_some_and(|e| matches!(e.kind, ExprKind::Literal(_)));
                if rhs_expr.is_some() && !rhs_is_literal {
                    has_imperative_stmts = true;
                }
                let already_declared =
                    inherited_fields.contains_key(&fname) || locals.iter().any(|l| l.name == fname);
                if !already_declared {
                    let field_initial = if has_params || !rhs_is_literal {
                        rhs_expr
                            .as_ref()
                            .filter(|e| matches!(e.kind, ExprKind::Literal(_)))
                            .cloned()
                            .or_else(|| default_literal_expr_for_type(&ty, fspan))
                    } else {
                        rhs_expr.clone()
                    };
                    let fid = self.fresh_id();
                    self.attach_leading_comments(
                        start_tok.span.start,
                        CommentAnchor::Node { id: fid.clone() },
                    );
                    self.attach_trailing_comment(
                        start_tok.line,
                        CommentAnchor::Node { id: fid.clone() },
                    );
                    locals.push(DataDecl {
                        id: fid,
                        name: fname.clone(),
                        scope: StorageScope::Var,
                        ty,
                        initial: field_initial,
                        span: start_tok.span.merge(fspan),
                    });
                } else if !has_params {
                    has_imperative_stmts = true;
                }
                if let Some(val) = rhs_expr {
                    let st_id = self.fresh_id();
                    let st_span = start_tok.span.merge(val.span);
                    init_stmts.push(Stmt::new(
                        st_id,
                        StmtKind::Assign {
                            target: LValue::Field {
                                base: Box::new(LValue::Var {
                                    name: "THIS".to_owned(),
                                    span: start_tok.span,
                                }),
                                field: fname,
                                span: start_tok.span.merge(fspan),
                            },
                            value: val,
                        },
                        st_span,
                    ));
                }
                if let Some(hw_kind_stmt) = extra_hw_stmt {
                    let st_id = self.fresh_id();
                    init_stmts.push(Stmt::new(st_id, hw_kind_stmt, start_tok.span.merge(fspan)));
                }
            } else {
                // Case 3: Imperative / compound statement inside `__init__` (`super().__init__(...)`,
                // `Base.__init__(self, ...)`, `if self.num_lines > 4:`, `cmd = self.LCD_FUNCTION`,
                // `i2c = I2C(...)`, `sleep_ms(20)`, `self.set_open(False)`, etc.)
                let mut parsed_batch = Vec::new();
                self.parse_stmt_into(&mut parsed_batch);
                for stmt in parsed_batch {
                    if let StmtKind::Assign {
                        target:
                            LValue::Var {
                                name: ref lname, ..
                            },
                        value:
                            Expr {
                                kind: ExprKind::Call { ref callee, .. },
                                ..
                            },
                    } = stmt.kind
                        && callee == "I2C_INIT"
                    {
                        self.local_hw_handles
                            .insert(lname.clone(), MpyHandleKind::I2c);
                    }
                    let is_implicit_empty_super_init = matches!(
                        &stmt.kind,
                        StmtKind::MethodCall {
                            receiver: LValue::Var { name, .. },
                            method,
                            args,
                        } if name == "SUPER" && method == "init" && args.is_empty() && (!has_params || !base_has_init)
                    );
                    if !is_implicit_empty_super_init {
                        has_imperative_stmts = true;
                        init_stmts.push(stmt);
                    }
                }
            }
        }
        self.local_hw_handles.clear();
        self.in_method_owner = prev_owner;
        let end_span = self.require_token(&TokenKind::Dedent, "dedent");
        if has_params || has_imperative_stmts {
            self.auto_declare_untyped_locals(
                &init_params,
                &mut init_locals,
                &init_stmts,
                locals,
                inherited_fields,
                &BTreeSet::new(),
            );
            self.rewrite_mutated_in_params(&init_params, &mut init_locals, &mut init_stmts);
            let env = self.build_pou_type_env(&init_params, locals, inherited_fields, &init_locals);
            coerce_mixed_numeric_stmts(&mut init_stmts, &env, MPY_INT);
            let mid = self.fresh_id();
            Some(ParsedMethod {
                name: "init".to_owned(),
                access: AccessModifier::Public,
                params: init_params,
                return_type: TypeRef::Void,
                locals: init_locals,
                body: init_stmts,
                span: def_tok.span.merge(end_span),
                id: mid,
            })
        } else {
            None
        }
    }

    fn parse_method(
        &mut self,
        owner_fb: &str,
        start_line: u32,
        fb_locals: &[DataDecl],
        inherited_fields: &BTreeMap<String, TypeRef>,
        iface_params: Option<&[ParamDecl]>,
        iface_ret: Option<&TypeRef>,
    ) -> ParsedMethod {
        let def_tok = self.bump(); // `def`
        let (name, _) = self.expect_ident("method");
        let access = if name.starts_with("__") && !name.ends_with("__") {
            AccessModifier::Protected
        } else if name.starts_with('_') && !name.ends_with("__") {
            AccessModifier::Private
        } else {
            AccessModifier::Public
        };
        let (mut params, mut annotated_params) = self.parse_param_list_with_annotated(true);
        if let Some(ips) = iface_params {
            for (idx, p) in params.iter_mut().enumerate() {
                if !annotated_params.contains(&p.name)
                    && let Some(ip) = ips.get(idx)
                {
                    p.ty = ip.ty.clone();
                    if !matches!(
                        ip.ty,
                        TypeRef::Scalar {
                            ty: ScalarType::Dint | ScalarType::Int
                        }
                    ) {
                        annotated_params.insert(p.name.clone());
                    }
                }
            }
        }
        let has_explicit_ret = self.eat(&TokenKind::Arrow);
        let mut return_type = if has_explicit_ret {
            self.parse_type_annotation()
        } else {
            TypeRef::Void
        };
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline");

        let id = self.fresh_id();
        self.attach_leading_comments(def_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(start_line, CommentAnchor::Node { id: id.clone() });

        let prev_owner = self.in_method_owner.replace(owner_fb.to_owned());
        self.current_global_decls.clear();
        self.local_hw_handles.clear();
        let (mut locals, mut body, end_span) = self.parse_indented_body(true);
        let declared_globals = std::mem::take(&mut self.current_global_decls);
        self.local_hw_handles.clear();

        // 1. Infer untyped parameter types first so accumulator & local inference see them.
        self.infer_untyped_pou_params(
            &mut params,
            &InferPouCtx {
                annotated_params: &annotated_params,
                has_explicit_ret,
                fb_locals,
                inherited_fields,
                locals: &locals,
                body: &body,
            },
        );
        // 2. Lower deterministic bounded list accumulators (`vals = []`, `vals.append(...)`, `sum(vals)`, `len(vals)`).
        let acc_env = self.build_pou_type_env(&params, fb_locals, inherited_fields, &locals);
        self.lower_bounded_list_accumulators(&mut body, &acc_env);
        // 3. Auto-declare untyped locals using exact param, field, and method return types.
        self.auto_declare_untyped_locals(
            &params,
            &mut locals,
            &body,
            fb_locals,
            inherited_fields,
            &declared_globals,
        );
        // 4. Infer return type now that all params & locals have concrete types.
        self.infer_untyped_pou_return(
            &params,
            &mut return_type,
            &InferPouCtx {
                annotated_params: &annotated_params,
                has_explicit_ret,
                fb_locals,
                inherited_fields,
                locals: &locals,
                body: &body,
            },
        );
        if !has_explicit_ret
            && return_type == TypeRef::Void
            && body.is_empty()
            && let Some(iret) = iface_ret
        {
            return_type = iret.clone();
        }
        // IEC FB outputs appear as written parameters of the callable instance.
        if name == "__call__" {
            // Consume only the trailing output publications emitted for IEC
            // blocks. Ordinary method field assignments are left untouched.
            for param in params.iter_mut().rev() {
                if param.default_value.is_none()
                    || !matches!(body.last().map(|stmt| &stmt.kind), Some(StmtKind::Assign {
                        target: LValue::Field { base, field, .. },
                        value: Expr { kind: ExprKind::Ident(rhs), .. }
                    }) if matches!(base.as_ref(), LValue::Var { name, .. } if name == "THIS")
                        && field == &param.name && rhs == field)
                {
                    break;
                }
                param.direction = ParamDirection::Out;
                param.default_value = None;
                body.pop();
            }
            let mut written = BTreeSet::new();
            collect_assigned_var_names(&body, &mut written);
            for param in &mut params {
                if param.direction == ParamDirection::In && written.contains(&param.name) {
                    param.direction = ParamDirection::Out;
                }
            }
        } else {
            self.rewrite_mutated_in_params(&params, &mut locals, &mut body);
        }
        // 6. Coerce mixed numeric, BOOL bitwise/shift, and integer condition truthiness.
        let type_env = self.build_pou_type_env(&params, fb_locals, inherited_fields, &locals);
        coerce_mixed_numeric_stmts(&mut body, &type_env, MPY_INT);
        self.in_method_owner = prev_owner;

        ParsedMethod {
            name,
            access,
            params,
            return_type,
            locals,
            body,
            span: def_tok.span.merge(end_span),
            id,
        }
    }

    /// Detects pure abstract Python contract classes (no `__init__`, no class attributes,
    /// every method body consists solely of docstrings + `raise NotImplementedError` / `pass` / `...`).
    fn class_body_is_abstract_interface(&self, bases: &[String]) -> bool {
        if bases.iter().any(|b| !self.iface_names.contains(b.as_str())) {
            return false;
        }
        let mut idx = self.pos;
        let mut depth: usize = 1;
        let mut method_count: usize = 0;

        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::Newline) {
                idx = idx.saturating_add(1);
                continue;
            }
            if matches!(tok.kind, TokenKind::Dedent) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
                idx = idx.saturating_add(1);
                continue;
            }
            if matches!(tok.kind, TokenKind::Eof) {
                break;
            }
            if depth == 1 {
                // Allow class docstring / pass / ellipsis
                if matches!(tok.kind, TokenKind::StrLit(_))
                    && matches!(
                        self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                        Some(TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof) | None
                    )
                {
                    idx = idx.saturating_add(1);
                    continue;
                }
                if matches!(tok.kind, TokenKind::KwPass | TokenKind::Ellipsis) {
                    idx = idx.saturating_add(1);
                    continue;
                }
                if !matches!(tok.kind, TokenKind::KwDef) {
                    return false;
                }
                let Some(TokenKind::Ident(mname)) =
                    self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind)
                else {
                    return false;
                };
                if mname == "__init__" || mname == "__call__" {
                    return false;
                }
                method_count = method_count.saturating_add(1);
                // Advance to `:` at end of def header
                let mut k = idx.saturating_add(2);
                let mut pdepth = 0usize;
                while let Some(ht) = self.tokens.get(k) {
                    if matches!(ht.kind, TokenKind::LParen) {
                        pdepth = pdepth.saturating_add(1);
                    } else if matches!(ht.kind, TokenKind::RParen) {
                        pdepth = pdepth.saturating_sub(1);
                    } else if matches!(ht.kind, TokenKind::Colon) && pdepth == 0 {
                        k = k.saturating_add(1);
                        break;
                    } else if matches!(ht.kind, TokenKind::Eof) {
                        return false;
                    }
                    k = k.saturating_add(1);
                }
                // Inline `def m(self): pass` / `...`
                if matches!(
                    self.tokens.get(k).map(|t| &t.kind),
                    Some(TokenKind::KwPass | TokenKind::Ellipsis)
                ) {
                    idx = k.saturating_add(1);
                    continue;
                }
                // Expect `Newline` + `Indent`
                if matches!(
                    self.tokens.get(k).map(|t| &t.kind),
                    Some(TokenKind::Newline)
                ) {
                    k = k.saturating_add(1);
                }
                if !matches!(self.tokens.get(k).map(|t| &t.kind), Some(TokenKind::Indent)) {
                    return false;
                }
                k = k.saturating_add(1);
                let mut mdepth = 1usize;
                let mut saw_abstract_stmt = false;
                while let Some(mt) = self.tokens.get(k) {
                    if matches!(mt.kind, TokenKind::Newline) {
                        k = k.saturating_add(1);
                        continue;
                    }
                    if matches!(mt.kind, TokenKind::Indent) {
                        return false;
                    }
                    if matches!(mt.kind, TokenKind::Dedent) {
                        mdepth = mdepth.saturating_sub(1);
                        k = k.saturating_add(1);
                        if mdepth == 0 {
                            break;
                        }
                        continue;
                    }
                    if matches!(mt.kind, TokenKind::StrLit(_))
                        && matches!(
                            self.tokens.get(k.saturating_add(1)).map(|t| &t.kind),
                            Some(TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof) | None
                        )
                    {
                        k = k.saturating_add(1);
                        continue;
                    }
                    if matches!(mt.kind, TokenKind::KwPass | TokenKind::Ellipsis) {
                        saw_abstract_stmt = true;
                        k = k.saturating_add(1);
                        continue;
                    }
                    if let TokenKind::Ident(kw) = &mt.kind
                        && kw == "raise"
                        && matches!(
                            self.tokens.get(k.saturating_add(1)).map(|t| &t.kind),
                            Some(TokenKind::Ident(exc)) if exc == "NotImplementedError"
                        )
                    {
                        saw_abstract_stmt = true;
                        k = k.saturating_add(2);
                        // Optional `(...)` on `raise NotImplementedError("...")`
                        if matches!(self.tokens.get(k).map(|t| &t.kind), Some(TokenKind::LParen)) {
                            let mut ep = 0usize;
                            while let Some(et) = self.tokens.get(k) {
                                if matches!(et.kind, TokenKind::LParen) {
                                    ep = ep.saturating_add(1);
                                } else if matches!(et.kind, TokenKind::RParen) {
                                    ep = ep.saturating_sub(1);
                                    k = k.saturating_add(1);
                                    if ep == 0 {
                                        break;
                                    }
                                    continue;
                                } else if matches!(et.kind, TokenKind::Eof) {
                                    return false;
                                }
                                k = k.saturating_add(1);
                            }
                        }
                        continue;
                    }
                    return false;
                }
                if !saw_abstract_stmt {
                    return false;
                }
                idx = k;
                continue;
            }
            idx = idx.saturating_add(1);
        }
        method_count > 0
    }

    /// Read-only lookahead classifying whether a class body (positioned right after `Indent`)
    /// fits the native `asl-oop@1` Function Block subset (including single-inheritance FB bases,
    /// class-level fields/constants, `raise NotImplementedError` stubs, `super()` calls,
    /// parameterized `__init__`, and inferable untyped methods) or requires verbatim `Foreign(F0)`.
    fn class_body_is_strict_asl_fb(&self, bases: &[String]) -> bool {
        // Every base class must be a declared interface or at most one base Function Block.
        let mut fb_base_count = 0usize;
        for b in bases {
            if self.iface_names.contains(b.as_str()) {
                continue;
            }
            if self.fb_names.contains(b.as_str()) {
                fb_base_count = fb_base_count.saturating_add(1);
                continue;
            }
            return false;
        }
        if fb_base_count > 1 {
            return false;
        }
        let mut idx = self.pos;
        let mut depth: usize = 1;
        let mut except_depth: Option<usize> = None;
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::Indent) {
                depth = depth.saturating_add(1);
            } else if matches!(tok.kind, TokenKind::Dedent) {
                depth = depth.saturating_sub(1);
                if let Some(ed) = except_depth
                    && depth <= ed
                {
                    except_depth = None;
                }
                if depth == 0 {
                    break;
                }
            } else if matches!(tok.kind, TokenKind::Eof) {
                break;
            } else if matches!(tok.kind, TokenKind::LBrace) {
                return false;
            } else if matches!(tok.kind, TokenKind::KwFor) {
                // Allow `for <v> in range(...)` AND string iteration `for <v> in <ident_or_field>:`
                let has_in = matches!(
                    self.tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                    Some(TokenKind::KwIn)
                );
                let is_ident_iter = matches!(
                    self.tokens.get(idx.saturating_add(3)).map(|t| &t.kind),
                    Some(TokenKind::Ident(_))
                );
                if !has_in || !is_ident_iter {
                    return false;
                }
            } else if let TokenKind::Ident(s) = &tok.kind {
                if s == "except" {
                    except_depth = Some(depth);
                } else if s == "raise" {
                    // Allow `raise NotImplementedError` abstract method stubs on base FBs and
                    // re-raise inside an `except` clause (`drivers/hcsr04.py`).
                    let is_not_impl = matches!(
                        self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                        Some(TokenKind::Ident(exc)) if exc == "NotImplementedError"
                    );
                    if !is_not_impl && except_depth.is_none() {
                        return false;
                    }
                } else if matches!(s.as_str(), "finally" | "with" | "yield" | "lambda") {
                    return false;
                }
            }
            idx = idx.saturating_add(1);
        }
        true
    }

    /// Read-only lookahead classifying whether a top-level `def` fits strict ASL (`PouKind::Fc`)
    /// or uses dynamic Python features (dicts, `raise`, etc.).
    fn def_is_strict_asl_pou(&self, name: &str) -> bool {
        if name == "setup" || name == "loop" {
            return true;
        }
        let mut idx = self.pos;
        // Skip `def`, name, and parameter list `(...)`
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::LParen) {
                break;
            }
            if matches!(tok.kind, TokenKind::Newline | TokenKind::Eof) {
                return true;
            }
            idx = idx.saturating_add(1);
        }
        let mut pdepth = 0usize;
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::LParen) {
                pdepth = pdepth.saturating_add(1);
            } else if matches!(tok.kind, TokenKind::RParen) {
                pdepth = pdepth.saturating_sub(1);
                if pdepth == 0 {
                    idx = idx.saturating_add(1);
                    break;
                }
            } else if matches!(tok.kind, TokenKind::Eof) {
                return true;
            }
            idx = idx.saturating_add(1);
        }
        let mut bdepth = 0usize;
        let mut entered = false;
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::Indent) {
                entered = true;
                bdepth = bdepth.saturating_add(1);
            } else if matches!(tok.kind, TokenKind::Dedent) {
                bdepth = bdepth.saturating_sub(1);
                if entered && bdepth == 0 {
                    break;
                }
            } else if matches!(tok.kind, TokenKind::LBrace) && entered {
                return false;
            } else if let TokenKind::Ident(s) = &tok.kind
                && entered
                && matches!(
                    s.as_str(),
                    "try" | "except" | "finally" | "raise" | "with" | "yield"
                )
            {
                return false;
            } else if matches!(tok.kind, TokenKind::Eof) {
                break;
            }
            idx = idx.saturating_add(1);
        }
        true
    }

    fn parse_top_level_def(&mut self) {
        let peek_name = if let TokenKind::Ident(n) = self.peek_n(1).kind.clone() {
            n
        } else {
            String::new()
        };
        let definition = match peek_name.as_str() {
            crate::arithmetic::TRUNC_DIV => Some(crate::arithmetic::DIV_DEFINITION),
            crate::arithmetic::TRUNC_MOD => Some(crate::arithmetic::MOD_DEFINITION),
            crate::arithmetic::TIME_DIFF => Some(crate::arithmetic::TIME_DIFF_DEFINITION),
            _ => None,
        };
        if let Some(definition) = definition
            && let Some(suffix) = self
                .src
                .get(usize::try_from(self.peek().span.start).unwrap_or(0)..)
            && (suffix.starts_with(definition)
                || suffix.starts_with(&definition.replace('\n', "\r\n")))
        {
            self.arithmetic_helpers.insert(peek_name);
            let _ = self.skip_block_and_get_end_span();
            return;
        }
        if !peek_name.is_empty() && !self.def_is_strict_asl_pou(&peek_name) {
            let start_tok = self.peek().clone();
            let end_sp = self.skip_block_and_get_end_span();
            let span = start_tok.span.merge(end_sp);
            let raw = self
                .src
                .get(
                    usize::try_from(span.start).unwrap_or(0)
                        ..usize::try_from(span.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim_end();
            let text = dedent_foreign_block(raw);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(peek_name),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text,
                pack_hint: None,
                span,
            });
            return;
        }
        let def_tok = self.bump(); // `def`
        let (name, _) = self.expect_ident("function");
        let (mut params, annotated_params) = self.parse_param_list_with_annotated(false);
        let has_explicit_ret = self.eat(&TokenKind::Arrow);
        let mut return_type = if has_explicit_ret {
            self.parse_type_annotation()
        } else {
            TypeRef::Void
        };
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline");

        let id = self.fresh_id();
        self.attach_leading_comments(def_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(def_tok.line, CommentAnchor::Node { id: id.clone() });

        self.current_global_decls.clear();
        self.local_hw_handles.clear();
        let (mut locals, mut body, end_span) = self.parse_indented_body(true);
        let declared_globals = std::mem::take(&mut self.current_global_decls);
        self.local_hw_handles.clear();

        let empty_inherited = BTreeMap::new();
        self.auto_declare_untyped_locals(
            &params,
            &mut locals,
            &body,
            &[],
            &empty_inherited,
            &declared_globals,
        );
        if name != "setup" && name != "loop" {
            self.infer_untyped_pou_types(
                &mut params,
                &mut return_type,
                &InferPouCtx {
                    annotated_params: &annotated_params,
                    has_explicit_ret,
                    fb_locals: &[],
                    inherited_fields: &empty_inherited,
                    locals: &locals,
                    body: &body,
                },
            );
            self.rewrite_mutated_in_params(&params, &mut locals, &mut body);
        }
        let type_env = self.build_pou_type_env(&params, &[], &empty_inherited, &locals);
        coerce_mixed_numeric_stmts(&mut body, &type_env, MPY_INT);

        let (pou_name, pou_kind) = if name == "setup" && params.is_empty() {
            (
                "OB_STARTUP".to_owned(),
                PouKind::Ob {
                    ob: ObKind::Startup,
                },
            )
        } else if name == "loop" && params.is_empty() {
            ("OB_MAIN".to_owned(), PouKind::Ob { ob: ObKind::Main })
        } else {
            (name, PouKind::Fc { return_type })
        };

        self.pous.push(Pou {
            id,
            name: pou_name,
            kind: pou_kind,
            preferred_view: Some(dendri_ast::AuthoringLanguage::Micropython),
            params,
            locals,
            body: PouBody::Statements(body),
            span: def_tok.span.merge(end_span),
        });
    }

    fn parse_param_list_with_annotated(
        &mut self,
        skip_self: bool,
    ) -> (Vec<ParamDecl>, BTreeSet<String>) {
        let _ = self.require_token(&TokenKind::LParen, "`(`");
        let mut params = Vec::new();
        let mut annotated = BTreeSet::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
            let (pname, _pspan) = self.expect_ident("parameter");
            let mut ty = if self.eat(&TokenKind::Colon) {
                annotated.insert(pname.clone());
                self.parse_type_annotation()
            } else {
                TypeRef::scalar(MPY_INT)
            };
            let mut default_value: Option<String> = None;
            if self.eat(&TokenKind::Assign) {
                let def_expr = self.parse_expr();
                let default = if let ExprKind::Ident(name) = &def_expr.kind {
                    self.data
                        .iter()
                        .find(|d| {
                            d.name == *name
                                && (d.scope == StorageScope::Const || is_all_caps_const_name(name))
                        })
                        .and_then(|d| d.initial.as_ref())
                        .and_then(extract_const_default_literal)
                } else {
                    extract_const_default_literal(&def_expr)
                };
                if let Some(lit) = default {
                    if !annotated.contains(&pname) {
                        ty = type_from_literal(&lit, MPY_INT);
                        annotated.insert(pname.clone());
                    }
                    default_value = ParamDecl::format_default_literal(&lit);
                }
            }
            if !(skip_self && pname == "self" && params.is_empty()) && !pname.is_empty() {
                let dir = if let TypeRef::Named { name } = &ty {
                    if self.iface_names.contains(name.as_str()) {
                        ParamDirection::InOut
                    } else {
                        ParamDirection::In
                    }
                } else if matches!(ty, TypeRef::Fb { .. }) {
                    ParamDirection::InOut
                } else {
                    ParamDirection::In
                };
                params.push(ParamDecl {
                    name: pname,
                    direction: dir,
                    ty,
                    default_value,
                });
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let _ = self.require_token(&TokenKind::RParen, "`)`");
        (params, annotated)
    }

    fn infer_untyped_pou_types(
        &self,
        params: &mut [ParamDecl],
        return_type: &mut TypeRef,
        ictx: &InferPouCtx<'_>,
    ) {
        self.infer_untyped_pou_params(params, ictx);
        self.infer_untyped_pou_return(params, return_type, ictx);
    }

    fn infer_untyped_pou_params(&self, params: &mut [ParamDecl], ictx: &InferPouCtx<'_>) {
        let mut hints = ParamHints::default();
        let loop_bounds = BTreeMap::new();
        collect_inferred_param_hints(ictx.body, &loop_bounds, &mut hints);
        let mut field_types: BTreeMap<String, TypeRef> = ictx.inherited_fields.clone();
        for d in ictx.fb_locals {
            field_types.insert(d.name.clone(), d.ty.clone());
        }
        let mut assigned_param_types: BTreeMap<String, TypeRef> = BTreeMap::new();
        collect_field_assigned_param_types(ictx.body, &field_types, &mut assigned_param_types);
        for p in params.iter_mut() {
            if let TypeRef::Array { elem, len } = &mut p.ty
                && *len == 0
            {
                let inferred_len = hints.array_params.get(&p.name).copied().unwrap_or(8);
                *len = inferred_len;
                let _ = elem;
                continue;
            }
            if !ictx.annotated_params.contains(&p.name) {
                if let Some(fty) = assigned_param_types.get(&p.name) {
                    p.ty = fty.clone();
                } else if let Some(&alen) = hints.array_params.get(&p.name) {
                    p.ty = TypeRef::Array {
                        elem: Box::new(TypeRef::scalar(MPY_INT)),
                        len: alen,
                    };
                } else if hints.string_params.contains(&p.name) {
                    p.ty = TypeRef::scalar(ScalarType::String { max_len: 128 });
                } else if hints.bool_params.contains(&p.name) {
                    p.ty = TypeRef::scalar(ScalarType::Bool);
                } else if hints.float_params.contains(&p.name) {
                    p.ty = TypeRef::scalar(ScalarType::Real);
                } else if ictx.body.is_empty()
                    && let Some(hint) = infer_param_type_from_name(&p.name)
                {
                    p.ty = hint;
                }
            }
        }
    }

    fn infer_untyped_pou_return(
        &self,
        params: &[ParamDecl],
        return_type: &mut TypeRef,
        ictx: &InferPouCtx<'_>,
    ) {
        if !ictx.has_explicit_ret {
            let env =
                self.build_pou_type_env(params, ictx.fb_locals, ictx.inherited_fields, ictx.locals);
            if let Some(inferred) = infer_return_type_from_stmts(ictx.body, &env, MPY_INT) {
                *return_type = inferred;
            }
        }
    }

    fn normalize_fb_method_args(
        &self,
        fb_name: &str,
        method_name: &str,
        args: Vec<CallArg>,
    ) -> Vec<CallArg> {
        if !args.iter().any(|a| a.name.is_some()) {
            return args;
        }
        let Some(params) = self
            .method_params
            .get(&(fb_name.to_owned(), method_name.to_owned()))
        else {
            return args
                .into_iter()
                .map(|mut a| {
                    a.name = None;
                    a
                })
                .collect();
        };
        let mut slots: Vec<Option<CallArg>> = vec![None; params.len()];
        let mut next_pos = 0usize;
        for mut arg in args {
            if let Some(k) = arg.name.take() {
                if let Some(idx) = params.iter().position(|p| p.name == k)
                    && let Some(slot) = slots.get_mut(idx)
                {
                    *slot = Some(arg);
                }
            } else {
                while slots.get(next_pos).is_some_and(Option::is_some) {
                    next_pos = next_pos.saturating_add(1);
                }
                if let Some(slot) = slots.get_mut(next_pos) {
                    *slot = Some(arg);
                    next_pos = next_pos.saturating_add(1);
                }
            }
        }
        let last_filled = slots
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |i| i.saturating_add(1));
        let mut out = Vec::with_capacity(last_filled);
        for idx in 0..last_filled {
            if let Some(Some(a)) = slots.get_mut(idx).map(Option::take) {
                out.push(a);
            } else if let Some(p) = params.get(idx)
                && let Some(lit) = p.parse_default_literal()
            {
                out.push(CallArg {
                    name: None,
                    span: Span::default(),
                    value: Expr::new(ExprKind::Literal(lit), Span::default()),
                });
            }
        }
        out
    }

    fn lower_bounded_list_accumulators(
        &mut self,
        stmts: &mut Vec<Stmt>,
        env: &BTreeMap<String, TypeRef>,
    ) {
        let mut list_vars: BTreeMap<String, TypeRef> = BTreeMap::new();
        collect_empty_list_vars(stmts, &mut list_vars, MPY_INT);
        if list_vars.is_empty() {
            return;
        }
        // Infer element type (`REAL` if any appended expression is float/real, else `DINT`)
        for (vname, elem_ty) in &mut list_vars {
            if list_has_real_append(stmts, vname, env, MPY_INT) {
                *elem_ty = TypeRef::scalar(ScalarType::Real);
            }
        }
        let rewritten = self.rewrite_list_acc_stmts(std::mem::take(stmts), &list_vars);
        *stmts = rewritten;
    }

    fn rewrite_list_acc_stmts(
        &mut self,
        stmts: Vec<Stmt>,
        list_vars: &BTreeMap<String, TypeRef>,
    ) -> Vec<Stmt> {
        let mut out = Vec::with_capacity(stmts.len());
        for stmt in stmts {
            let sp = stmt.span;
            match stmt.kind {
                StmtKind::Assign {
                    target:
                        LValue::Var {
                            ref name,
                            span: vsp,
                        },
                    value:
                        Expr {
                            kind: ExprKind::Call { ref callee, .. },
                            ..
                        },
                } if callee == "__EMPTY_LIST" && list_vars.contains_key(name) => {
                    let is_real = list_vars.get(name).is_some_and(is_real_type);
                    let zero_lit = if is_real {
                        Literal::Float(0.0)
                    } else {
                        Literal::Int(0)
                    };
                    let sum_id = stmt.id;
                    out.push(Stmt::new(
                        sum_id,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: format!("_{name}_sum"),
                                span: vsp,
                            },
                            value: Expr::new(ExprKind::Literal(zero_lit), sp),
                        },
                        sp,
                    ));
                    let cnt_id = self.fresh_id();
                    out.push(Stmt::new(
                        cnt_id,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: format!("_{name}_cnt"),
                                span: vsp,
                            },
                            value: Expr::new(ExprKind::Literal(Literal::Int(0)), sp),
                        },
                        sp,
                    ));
                }
                StmtKind::MethodCall {
                    receiver:
                        LValue::Var {
                            ref name,
                            span: vsp,
                        },
                    ref method,
                    ref args,
                } if method == "append"
                    && args.len() == 1
                    && list_vars.contains_key(name)
                    && let Some(arg0) = args.first() =>
                {
                    let mut elem = arg0.value.clone();
                    rewrite_list_acc_expr(&mut elem, list_vars);
                    let sum_name = format!("_{name}_sum");
                    let cnt_name = format!("_{name}_cnt");
                    let s1 = stmt.id;
                    out.push(Stmt::new(
                        s1,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: sum_name.clone(),
                                span: vsp,
                            },
                            value: Expr::new(
                                ExprKind::Binary {
                                    op: BinaryOp::Add,
                                    left: Box::new(Expr::new(ExprKind::Ident(sum_name), vsp)),
                                    right: Box::new(elem),
                                },
                                sp,
                            ),
                        },
                        sp,
                    ));
                    let s2 = self.fresh_id();
                    out.push(Stmt::new(
                        s2,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: cnt_name.clone(),
                                span: vsp,
                            },
                            value: Expr::new(
                                ExprKind::Binary {
                                    op: BinaryOp::Add,
                                    left: Box::new(Expr::new(ExprKind::Ident(cnt_name), vsp)),
                                    right: Box::new(Expr::new(
                                        ExprKind::Literal(Literal::Int(1)),
                                        sp,
                                    )),
                                },
                                sp,
                            ),
                        },
                        sp,
                    ));
                }
                StmtKind::Call {
                    ref callee,
                    ref args,
                } if callee == "__LIST_TRY_APPEND"
                    && args.len() == 3
                    && let Some(Expr {
                        kind: ExprKind::Ident(name),
                        span: vsp,
                    }) = args.first().map(|a| &a.value)
                    && let Some(sample_a) = args.get(1)
                    && let Some(fallback_a) = args.get(2)
                    && list_vars.contains_key(name) =>
                {
                    let is_real = list_vars.get(name).is_some_and(is_real_type);
                    let mut sample = sample_a.value.clone();
                    let mut fallback = fallback_a.value.clone();
                    rewrite_list_acc_expr(&mut sample, list_vars);
                    rewrite_list_acc_expr(&mut fallback, list_vars);
                    let sum_name = format!("_{name}_sum");
                    let cnt_name = format!("_{name}_cnt");
                    let tmp_name = format!("_{name}_tmp");
                    let zero_lit = if is_real {
                        Literal::Float(0.0)
                    } else {
                        Literal::Int(0)
                    };

                    let s_tmp = stmt.id;
                    out.push(Stmt::new(
                        s_tmp,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: tmp_name.clone(),
                                span: *vsp,
                            },
                            value: sample,
                        },
                        sp,
                    ));
                    let s_then = self.fresh_id();
                    let then_stmt = Stmt::new(
                        s_then,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: sum_name.clone(),
                                span: *vsp,
                            },
                            value: Expr::new(
                                ExprKind::Binary {
                                    op: BinaryOp::Add,
                                    left: Box::new(Expr::new(
                                        ExprKind::Ident(sum_name.clone()),
                                        *vsp,
                                    )),
                                    right: Box::new(fallback),
                                },
                                sp,
                            ),
                        },
                        sp,
                    );
                    let s_else = self.fresh_id();
                    let else_stmt = Stmt::new(
                        s_else,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: sum_name.clone(),
                                span: *vsp,
                            },
                            value: Expr::new(
                                ExprKind::Binary {
                                    op: BinaryOp::Add,
                                    left: Box::new(Expr::new(ExprKind::Ident(sum_name), *vsp)),
                                    right: Box::new(Expr::new(
                                        ExprKind::Ident(tmp_name.clone()),
                                        *vsp,
                                    )),
                                },
                                sp,
                            ),
                        },
                        sp,
                    );
                    let s_if = self.fresh_id();
                    out.push(Stmt::new(
                        s_if,
                        StmtKind::If {
                            condition: Expr::new(
                                ExprKind::Binary {
                                    op: BinaryOp::Lt,
                                    left: Box::new(Expr::new(ExprKind::Ident(tmp_name), *vsp)),
                                    right: Box::new(Expr::new(ExprKind::Literal(zero_lit), sp)),
                                },
                                sp,
                            ),
                            then_body: vec![then_stmt],
                            elif_arms: Vec::new(),
                            else_body: vec![else_stmt],
                        },
                        sp,
                    ));
                    let s_cnt = self.fresh_id();
                    out.push(Stmt::new(
                        s_cnt,
                        StmtKind::Assign {
                            target: LValue::Var {
                                name: cnt_name.clone(),
                                span: *vsp,
                            },
                            value: Expr::new(
                                ExprKind::Binary {
                                    op: BinaryOp::Add,
                                    left: Box::new(Expr::new(ExprKind::Ident(cnt_name), *vsp)),
                                    right: Box::new(Expr::new(
                                        ExprKind::Literal(Literal::Int(1)),
                                        sp,
                                    )),
                                },
                                sp,
                            ),
                        },
                        sp,
                    ));
                }
                StmtKind::If {
                    mut condition,
                    then_body,
                    mut elif_arms,
                    else_body,
                } => {
                    rewrite_list_acc_expr(&mut condition, list_vars);
                    let then_body = self.rewrite_list_acc_stmts(then_body, list_vars);
                    for arm in &mut elif_arms {
                        rewrite_list_acc_expr(&mut arm.condition, list_vars);
                        let b = std::mem::take(&mut arm.body);
                        arm.body = self.rewrite_list_acc_stmts(b, list_vars);
                    }
                    let else_body = self.rewrite_list_acc_stmts(else_body, list_vars);
                    out.push(Stmt::new(
                        stmt.id,
                        StmtKind::If {
                            condition,
                            then_body,
                            elif_arms,
                            else_body,
                        },
                        sp,
                    ));
                }
                StmtKind::While {
                    mut condition,
                    body,
                } => {
                    rewrite_list_acc_expr(&mut condition, list_vars);
                    let body = self.rewrite_list_acc_stmts(body, list_vars);
                    out.push(Stmt::new(stmt.id, StmtKind::While { condition, body }, sp));
                }
                StmtKind::For {
                    counter,
                    mut from,
                    mut to,
                    mut step,
                    inclusive,
                    body,
                } => {
                    rewrite_list_acc_expr(&mut from, list_vars);
                    rewrite_list_acc_expr(&mut to, list_vars);
                    rewrite_list_acc_expr(&mut step, list_vars);
                    let body = self.rewrite_list_acc_stmts(body, list_vars);
                    out.push(Stmt::new(
                        stmt.id,
                        StmtKind::For {
                            counter,
                            from,
                            to,
                            step,
                            inclusive,
                            body,
                        },
                        sp,
                    ));
                }
                mut other @ (StmtKind::Assign { .. }
                | StmtKind::Call { .. }
                | StmtKind::FbInvoke { .. }
                | StmtKind::MethodCall { .. }
                | StmtKind::Switch { .. }
                | StmtKind::Break
                | StmtKind::Continue
                | StmtKind::Return { .. }
                | StmtKind::Wait { .. }
                | StmtKind::Foreign { .. }) => {
                    match &mut other {
                        StmtKind::Assign { value, .. } => {
                            rewrite_list_acc_expr(value, list_vars);
                        }
                        StmtKind::Call { args, .. } | StmtKind::MethodCall { args, .. } => {
                            for a in args {
                                rewrite_list_acc_expr(&mut a.value, list_vars);
                            }
                        }
                        StmtKind::FbInvoke { inputs, .. } => {
                            for (_, v) in inputs {
                                rewrite_list_acc_expr(v, list_vars);
                            }
                        }
                        StmtKind::Return { value: Some(v) } => {
                            rewrite_list_acc_expr(v, list_vars);
                        }
                        StmtKind::Wait { duration } => {
                            rewrite_list_acc_expr(duration, list_vars);
                        }
                        StmtKind::Switch {
                            scrutinee,
                            cases,
                            default,
                        } => {
                            rewrite_list_acc_expr(scrutinee, list_vars);
                            for c in cases {
                                let b = std::mem::take(&mut c.body);
                                c.body = self.rewrite_list_acc_stmts(b, list_vars);
                            }
                            if let Some(d) = default {
                                let b = std::mem::take(d);
                                *d = self.rewrite_list_acc_stmts(b, list_vars);
                            }
                        }
                        StmtKind::Return { value: None }
                        | StmtKind::Break
                        | StmtKind::Continue
                        | StmtKind::Foreign { .. }
                        | StmtKind::If { .. }
                        | StmtKind::While { .. }
                        | StmtKind::For { .. } => {}
                    }
                    out.push(Stmt::new(stmt.id, other, sp));
                }
            }
        }
        out
    }

    fn parse_top_level_ident_stmt(&mut self) {
        let start_tok = self.peek().clone();
        let line = start_tok.line;
        let TokenKind::Ident(ident) = start_tok.kind.clone() else {
            return;
        };

        // Case 1: `pin.irq(trigger=Pin.IRQ_RISING, handler=on_btn)`
        if matches!(self.peek_n(1).kind, TokenKind::Dot)
            && matches!(&self.peek_n(2).kind, TokenKind::Ident(m) if m == "irq")
        {
            let _ = self.bump(); // pin ident
            let _ = self.bump(); // `.`
            let _ = self.bump(); // `irq`
            let _ = self.require_token(&TokenKind::LParen, "`(`");
            let mut edge = InterruptEdge::Rising;
            let mut handler = String::new();
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                let key = if matches!(self.peek_n(1).kind, TokenKind::Assign) {
                    let (k, _) = self.expect_ident("irq keyword");
                    let _ = self.bump();
                    Some(k)
                } else {
                    None
                };
                let val_expr = self.parse_expr();
                match key.as_deref() {
                    Some("trigger") | None if matches!(val_expr.kind, ExprKind::Field { .. }) => {
                        if let ExprKind::Field { field, .. } = &val_expr.kind {
                            edge = match field.as_str() {
                                "IRQ_FALLING" => InterruptEdge::Falling,
                                "IRQ_CHANGE" => InterruptEdge::Change,
                                _ => InterruptEdge::Rising,
                            };
                        }
                    }
                    Some("handler") => {
                        if let ExprKind::Ident(h) = val_expr.kind {
                            handler = h;
                        }
                    }
                    _ => {
                        if let ExprKind::Ident(h) = val_expr.kind
                            && handler.is_empty()
                        {
                            handler = h;
                        }
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let end_span = self.require_token(&TokenKind::RParen, "`)`");
            let _ = self.eat(&TokenKind::Newline);
            self.pending_irqs.push(PendingIrq {
                pin_label: ident,
                edge,
                handler,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        // Case 2: Typed global declaration `x: int = 0`, `MAX_V: Final[int] = 10`,
        // or parameterized FB constructor `ctrl: LevelController = LevelController(a, b)`
        if matches!(self.peek_n(1).kind, TokenKind::Colon) {
            let _ = self.bump(); // ident
            let _ = self.bump(); // `:`
            let (ty, is_const) = self.parse_type_annotation_with_final();
            let (resolved_ty, mut initial) = if self.eat(&TokenKind::Assign) {
                self.parse_decl_initializer(ty)
            } else {
                (ty, None)
            };
            let end_span = self.peek().span;
            let _ = self.eat(&TokenKind::Newline);
            let mut ctor_init_args: Option<(Vec<CallArg>, Span)> = None;
            if let Some(Expr {
                kind: ExprKind::Call { callee, args },
                span: call_sp,
            }) = &initial
                && self.fb_names.contains(callee)
                && !args.is_empty()
            {
                if self.fb_has_init.contains(callee) {
                    ctor_init_args = Some((args.clone(), *call_sp));
                }
                initial = None;
            }
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.data.push(DataDecl {
                id,
                name: ident.clone(),
                scope: if is_const {
                    StorageScope::Const
                } else {
                    StorageScope::Var
                },
                ty: resolved_ty,
                initial,
                span: start_tok.span.merge(end_span),
            });
            if let Some((args, call_sp)) = ctor_init_args {
                let st_id = self.fresh_id();
                self.startup_stmts.push(Stmt::new(
                    st_id,
                    StmtKind::MethodCall {
                        receiver: LValue::Var {
                            name: ident,
                            span: start_tok.span,
                        },
                        method: "init".to_owned(),
                        args,
                    },
                    start_tok.span.merge(call_sp),
                ));
            }
            return;
        }

        // Case 2b: Top-level tuple unpacking (`I2C_ID, I2C_SDA = 0, 0`, `a, b = Foo(1), Bar(2)`,
        // or static wiring unpack `valve, alarm = hw["valve"], hw["alarm"]`)
        if matches!(self.peek_n(1).kind, TokenKind::Comma) {
            let saved_pos = self.pos;
            let saved_diag_len = self.diagnostics.len();
            let mut names = Vec::new();
            let mut valid_lhs = true;
            loop {
                if let TokenKind::Ident(n) = self.peek().kind.clone() {
                    let sp = self.bump().span;
                    names.push((n, sp));
                } else {
                    valid_lhs = false;
                    break;
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            if valid_lhs && self.eat(&TokenKind::Assign) {
                let mut exprs = Vec::new();
                while !self.is_eof()
                    && !matches!(self.peek().kind, TokenKind::Newline | TokenKind::Dedent)
                {
                    exprs.push(self.parse_expr());
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let at_eol = matches!(
                    self.peek().kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                );
                let mut resolved_items: Vec<TopLevelBindingPlan> = Vec::new();
                let mut all_ok = self.diagnostics.len() == saved_diag_len
                    && at_eol
                    && names.len() == exprs.len()
                    && !names
                        .iter()
                        .any(|(n, _)| n.starts_with("__") && n.ends_with("__"));
                if all_ok {
                    for expr in &exprs {
                        if let Some(plan) = self.classify_top_level_binding(expr) {
                            resolved_items.push(plan);
                        } else {
                            all_ok = false;
                            break;
                        }
                    }
                }
                if all_ok {
                    let _ = self.eat(&TokenKind::Newline);
                    let last_idx = names.len().saturating_sub(1);
                    for (idx, ((n, nsp), plan)) in names.into_iter().zip(resolved_items).enumerate()
                    {
                        let id = self.fresh_id();
                        if idx == 0 {
                            self.attach_leading_comments(
                                start_tok.span.start,
                                CommentAnchor::Node { id: id.clone() },
                            );
                        }
                        if idx == last_idx {
                            self.attach_trailing_comment(
                                line,
                                CommentAnchor::Node { id: id.clone() },
                            );
                        }
                        self.commit_top_level_binding(id, n, nsp, plan);
                    }
                    return;
                }
            }
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            if valid_lhs && !self.has_top_level_main_loop {
                // All unpacked names are bound by the same preserved statement.
                self.dynamic_names
                    .extend(names.into_iter().map(|(name, _)| name));
            }
            if self.has_top_level_main_loop {
                self.parse_top_level_startup_stmt();
                return;
            }
        }

        // Case 3: Hardware binding `led = Pin(2, Pin.OUT)` / `pot = ADC(Pin(32))` / `pwm = PWM(Pin(4))`,
        // static wiring factory `hw = board.build()`, wiring lookup `valve = hw["valve"]`,
        // parameterized FB constructor `ctrl = LevelController(...)`, or untyped global `x = 0`.
        if matches!(self.peek_n(1).kind, TokenKind::Assign) {
            // Preserve standard Python distribution metadata dunders (`__version__`, `__author__`,
            // `__license__`, etc.) as module comments rather than `Foreign(F0)` so drivers carry
            // full attribution without blocking cross-language export or colliding on `ErrDuplicateDecl`.
            if ident.starts_with("__") && ident.ends_with("__") {
                let text = self.consume_line_as_foreign_text();
                if matches!(
                    ident.as_str(),
                    "__version__"
                        | "__author__"
                        | "__license__"
                        | "__doc__"
                        | "__all__"
                        | "__copyright__"
                        | "__credits__"
                        | "__email__"
                        | "__status__"
                ) {
                    let cid = format!("c_{:04}", self.comments.len().saturating_add(1));
                    self.comments.push(Comment {
                        id: cid,
                        anchor: CommentAnchor::Board {
                            id: self.ctx.board_id.clone(),
                        },
                        placement: CommentPlacement::Header,
                        token_ordinal: None,
                        text: format!("# {text}"),
                        origin: CommentOrigin {
                            language: LanguageId::Micropython.as_str().to_owned(),
                            style: CommentStyle::Line,
                        },
                        span: start_tok.span,
                    });
                    return;
                }
                let id = self.fresh_id();
                self.attach_leading_comments(
                    start_tok.span.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
                self.types.push(TypeDecl::Foreign {
                    id,
                    name: Some(ident),
                    language: LanguageId::Micropython.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                    span: start_tok.span,
                });
                return;
            }
            let saved_pos = self.pos;
            let saved_diag_len = self.diagnostics.len();
            let _ = self.bump(); // ident
            let _ = self.bump(); // `=`
            if let TokenKind::Ident(ctor) = self.peek().kind.clone()
                && matches!(ctor.as_str(), "Pin" | "ADC" | "PWM")
                && matches!(self.peek_n(1).kind, TokenKind::LParen)
            {
                self.parse_hardware_binding(ident, start_tok.span, line);
                return;
            }

            // Static wiring factory call: `hw = board.build()` or `hw = build()`
            if let Some(factory_entries) = self.try_parse_wiring_factory_call() {
                self.wiring_dicts
                    .insert(ident.clone(), factory_entries.clone());
                if self.wiring_var_fully_resolvable(&ident, &factory_entries) {
                    let _ = self.eat(&TokenKind::Newline);
                    return;
                }
                // Some entries reference classes still lowered as Foreign (awaiting Phase 3/4):
                // keep `hw = board.build()` as a granular Foreign statement so MicroPython stays runnable.
                self.pos = saved_pos;
                self.diagnostics.truncate(saved_diag_len);
                if self.has_top_level_main_loop {
                    self.parse_top_level_startup_stmt();
                    return;
                }
                let text = self.consume_line_as_foreign_text();
                let id = self.fresh_id();
                self.attach_leading_comments(
                    start_tok.span.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
                self.types.push(TypeDecl::Foreign {
                    id,
                    name: Some(ident),
                    language: LanguageId::Micropython.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                    span: start_tok.span,
                });
                return;
            }

            if matches!(self.peek().kind, TokenKind::LBracket)
                && !self.is_list_comprehension_ahead()
            {
                let values = self.parse_plain_list_elements();
                let end_span = self.peek().span;
                let elem = values.first().map_or_else(
                    || TypeRef::scalar(MPY_INT),
                    |value| self.infer_expr_type(value, &[]),
                );
                let ty = TypeRef::Array {
                    elem: Box::new(elem),
                    len: u32::try_from(values.len()).unwrap_or_default(),
                };
                let at_eol = matches!(
                    self.peek().kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                );
                if self.diagnostics.len() == saved_diag_len && at_eol {
                    let _ = self.eat(&TokenKind::Newline);
                    let id = self.fresh_id();
                    self.attach_leading_comments(
                        start_tok.span.start,
                        CommentAnchor::Node { id: id.clone() },
                    );
                    self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
                    self.data.push(DataDecl {
                        id,
                        name: ident.clone(),
                        scope: StorageScope::Var,
                        ty,
                        initial: None,
                        span: start_tok.span.merge(end_span),
                    });
                    for (index, value) in values.into_iter().enumerate() {
                        let span = start_tok.span.merge(value.span);
                        let id = self.fresh_id();
                        self.startup_stmts.push(Stmt::new(
                            id,
                            StmtKind::Assign {
                                target: LValue::Index {
                                    base: Box::new(LValue::Var {
                                        name: ident.clone(),
                                        span: start_tok.span,
                                    }),
                                    index: Box::new(Expr::new(
                                        ExprKind::Literal(Literal::Int(index as i128)),
                                        span,
                                    )),
                                    span,
                                },
                                value,
                            },
                            span,
                        ));
                    }
                    return;
                }
            } else {
                let mut expr = self.parse_expr();
                let env = self.build_pou_type_env(&[], &[], &BTreeMap::new(), &[]);
                coerce_mixed_numeric_expr(&mut expr, &env, MPY_INT);
                let at_eol = matches!(
                    self.peek().kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                );
                if self.diagnostics.len() == saved_diag_len
                    && at_eol
                    && let Some(plan) = self.classify_top_level_binding(&expr)
                {
                    let _ = self.eat(&TokenKind::Newline);
                    let id = self.fresh_id();
                    self.attach_leading_comments(
                        start_tok.span.start,
                        CommentAnchor::Node { id: id.clone() },
                    );
                    self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
                    self.commit_top_level_binding(id, ident, start_tok.span, plan);
                    return;
                }
            }

            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            if self.has_top_level_main_loop {
                self.parse_top_level_startup_stmt();
                return;
            }
            let text = self.consume_line_as_foreign_text();
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(ident),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text,
                pack_hint: None,
                span: start_tok.span,
            });
            return;
        }

        // Case 4: Top-level imperative statement (e.g. `utime.sleep(2)`, `led.on()`, `valve.set_open(False)`)
        // Lower into `OB_STARTUP` (with granular fallback for any unsupported line) when inside an
        // executable script or when it's a direct top-level call.
        if self.has_top_level_main_loop
            || matches!(self.peek_n(1).kind, TokenKind::Dot | TokenKind::LParen)
        {
            self.parse_top_level_startup_stmt();
            return;
        }

        // Fallback: preserve arbitrary top-level statement verbatim as Foreign(F0)
        let text = self.consume_line_as_foreign_text();
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
        self.types.push(TypeDecl::Foreign {
            id,
            name: Some(format!("mpy_stmt_{}", self.types.len().saturating_add(1))),
            language: LanguageId::Micropython.as_str().to_owned(),
            fidelity: ForeignFidelity::F0,
            text,
            pack_hint: None,
            span: start_tok.span,
        });
    }

    fn classify_top_level_binding(&self, expr: &Expr) -> Option<TopLevelBindingPlan> {
        let (known_vars, known_fns) = self.build_known_asl_symbols(&[]);
        // 1. Static wiring dict lookup: `hw["valve"]` -> concrete FB + optional `.init(args...)`
        if let ExprKind::Index { base, index } = &expr.kind
            && let ExprKind::Ident(dict_name) = &base.kind
            && let ExprKind::Literal(Literal::String(key)) = &index.kind
            && let Some(entries) = self.wiring_dicts.get(dict_name)
            && let Some(entry) = entries.get(key)
            && self.fb_names.contains(&entry.class_name)
        {
            let init_args =
                if self.fb_has_init.contains(&entry.class_name) && !entry.args.is_empty() {
                    if entry
                        .args
                        .iter()
                        .all(|a| expr_uses_only_known(&a.value, &known_vars, &known_fns))
                    {
                        Some(self.normalize_fb_method_args(
                            &entry.class_name,
                            "init",
                            entry.args.clone(),
                        ))
                    } else {
                        return None;
                    }
                } else {
                    None
                };
            return Some(TopLevelBindingPlan {
                ty: TypeRef::Fb {
                    fb_kind: FbKind::User {
                        fb_name: entry.class_name.clone(),
                    },
                },
                initial: None,
                init_args,
                end_span: expr.span,
            });
        }

        // 2. Parameterized FB constructor: `LevelController(c.MIN_LEVEL, ...)`
        if let ExprKind::Call { callee, args } = &expr.kind
            && self.fb_names.contains(callee)
            && !args.is_empty()
            && args
                .iter()
                .all(|a| expr_uses_only_known(&a.value, &known_vars, &known_fns))
        {
            let init_args = if self.fb_has_init.contains(callee) {
                Some(self.normalize_fb_method_args(callee, "init", args.clone()))
            } else {
                None
            };
            return Some(TopLevelBindingPlan {
                ty: TypeRef::Fb {
                    fb_kind: FbKind::User {
                        fb_name: callee.clone(),
                    },
                },
                initial: None,
                init_args,
                end_span: expr.span,
            });
        }

        // 3. Zero-arg FB/Struct constructor or pure ASL initializer expression
        if self.expr_is_pure_asl_init(expr) {
            let ty = self.infer_expr_type(expr, &[]);
            let initial = if self.is_zero_arg_type_ctor(expr) {
                None
            } else {
                Some(expr.clone())
            };
            return Some(TopLevelBindingPlan {
                ty,
                initial,
                init_args: None,
                end_span: expr.span,
            });
        }

        None
    }

    fn commit_top_level_binding(
        &mut self,
        id: NodeId,
        name: String,
        name_span: Span,
        plan: TopLevelBindingPlan,
    ) {
        self.data.push(DataDecl {
            id,
            name: name.clone(),
            scope: StorageScope::Var,
            ty: plan.ty,
            initial: plan.initial,
            span: name_span.merge(plan.end_span),
        });
        if let Some(args) = plan.init_args {
            let st_id = self.fresh_id();
            self.startup_stmts.push(Stmt::new(
                st_id,
                StmtKind::MethodCall {
                    receiver: LValue::Var {
                        name,
                        span: name_span,
                    },
                    method: "init".to_owned(),
                    args,
                },
                name_span.merge(plan.end_span),
            ));
        }
    }

    fn try_parse_wiring_factory_call(&mut self) -> Option<BTreeMap<String, WiringEntry>> {
        let saved = self.pos;
        // Pattern A: `mod_alias.fn()`
        if let TokenKind::Ident(first) = self.peek().kind.clone()
            && matches!(self.peek_n(1).kind, TokenKind::Dot)
            && let TokenKind::Ident(fn_name) = self.peek_n(2).kind.clone()
            && matches!(self.peek_n(3).kind, TokenKind::LParen)
            && matches!(self.peek_n(4).kind, TokenKind::RParen)
            && let Some(mod_name) = self.module_aliases.get(&first).cloned()
            && let Some(entries) = self.wiring_factories.get(&(mod_name, fn_name)).cloned()
        {
            for _ in 0..5 {
                let _ = self.bump();
            }
            return Some(entries);
        }
        // Pattern B: `fn()` imported directly via `from board import build`
        if let TokenKind::Ident(fn_name) = self.peek().kind.clone()
            && matches!(self.peek_n(1).kind, TokenKind::LParen)
            && matches!(self.peek_n(2).kind, TokenKind::RParen)
        {
            let resolved_fn = self
                .symbol_aliases
                .get(&fn_name)
                .cloned()
                .unwrap_or(fn_name);
            let found = self
                .wiring_factories
                .iter()
                .find(|((_, f), _)| *f == resolved_fn)
                .map(|(_, entries)| entries.clone());
            if let Some(entries) = found {
                for _ in 0..3 {
                    let _ = self.bump();
                }
                return Some(entries);
            }
        }
        self.pos = saved;
        None
    }

    /// Returns `true` when every `<dict_var>["<key>"]` lookup following the current position
    /// resolves to a concrete native ASL Function Block in `self.fb_names` (so the wiring dict
    /// variable itself does not need to survive as a `StmtKind::Foreign`).
    fn wiring_var_fully_resolvable(
        &self,
        dict_var: &str,
        entries: &BTreeMap<String, WiringEntry>,
    ) -> bool {
        let (known_vars, known_fns) = self.build_known_asl_symbols(&[]);
        let mut saw_any_lookup = false;
        let mut idx = self.pos;
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(&tok.kind, TokenKind::Ident(n) if n == dict_var) {
                if matches!(
                    self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                    Some(TokenKind::LBracket)
                ) && let Some(TokenKind::StrLit(key)) =
                    self.tokens.get(idx.saturating_add(2)).map(|t| &t.kind)
                    && matches!(
                        self.tokens.get(idx.saturating_add(3)).map(|t| &t.kind),
                        Some(TokenKind::RBracket)
                    )
                {
                    saw_any_lookup = true;
                    let Some(entry) = entries.get(key) else {
                        return false;
                    };
                    if !self.fb_names.contains(&entry.class_name) {
                        return false;
                    }
                    if self.fb_has_init.contains(&entry.class_name)
                        && !entry
                            .args
                            .iter()
                            .all(|a| expr_uses_only_known(&a.value, &known_vars, &known_fns))
                    {
                        return false;
                    }
                    idx = idx.saturating_add(4);
                    continue;
                }
                // Used in a non-subscript dynamic context (e.g. passed to a function)
                return false;
            }
            idx = idx.saturating_add(1);
        }
        saw_any_lookup
            || entries
                .values()
                .all(|e| self.fb_names.contains(&e.class_name))
    }

    fn parse_hardware_binding(&mut self, label: String, label_span: Span, line: u32) {
        let (ctor, ctor_span) = self.expect_ident("hardware constructor");
        let _ = self.require_token(&TokenKind::LParen, "`(`");
        let mut positional: Vec<Expr> = Vec::new();
        let mut named: BTreeMap<String, Expr> = BTreeMap::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
            if matches!(self.peek().kind, TokenKind::Ident(_))
                && matches!(self.peek_n(1).kind, TokenKind::Assign)
            {
                let (k, _) = self.expect_ident("keyword argument");
                let _ = self.bump();
                let v = self.parse_expr();
                named.insert(k, v);
            } else {
                positional.push(self.parse_expr());
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end_span = self.require_token(&TokenKind::RParen, "`)`");
        let _ = self.eat(&TokenKind::Newline);
        let full_span = label_span.merge(end_span);

        self.imports.insert("std.mpy.*".to_owned());

        let pin_expr = positional.first();
        let port = pin_expr.and_then(|e| self.extract_pin_port(e));
        let Some(port) = port else {
            self.push_err(
                ErrorCode::ErrUnknownPort,
                full_span,
                format!(
                    "unknown or unresolvable hardware pin in `{label} = {ctor}(...)` on `{}`",
                    self.ctx.profile_id
                ),
            );
            return;
        };

        if !is_known_port(&port, self.ctx) {
            self.push_err(
                ErrorCode::ErrUnknownPort,
                full_span,
                format!(
                    "unknown port `{port}` on board profile `{}`",
                    self.ctx.profile_id
                ),
            );
            return;
        }

        if let Some(&prev_span) = self.used_pins.get(&port) {
            let _ = prev_span;
            self.push_err(
                ErrorCode::ErrHardwarePinConflict,
                full_span,
                format!("hardware pin `{port}` is bound more than once"),
            );
        } else {
            self.used_pins.insert(port.clone(), full_span);
        }

        let (kind, pull, codec, range) = match ctor.as_str() {
            "Pin" => {
                let mode_str = positional.get(1).and_then(extract_field_tail);
                let pull_str = positional
                    .get(2)
                    .or_else(|| named.get("pull"))
                    .and_then(extract_field_tail);
                let kind = match mode_str.as_deref() {
                    Some("OUT") => {
                        if !supports_digital_out(&port, self.ctx) {
                            self.push_err(
                                ErrorCode::ErrPinCapabilityMismatch,
                                full_span,
                                format!(
                                    "port `{port}` on `{}` is input-only and does not support `Pin.OUT`",
                                    self.ctx.profile_id
                                ),
                            );
                        }
                        HardwareKind::DigitalOut
                    }
                    Some("IN") | None => HardwareKind::DigitalIn,
                    _ => HardwareKind::DigitalBidirectional,
                };
                let pull = match pull_str.as_deref() {
                    Some("PULL_UP") => {
                        if !supports_pull(&port, false, self.ctx) {
                            self.push_err(
                                ErrorCode::ErrPinCapabilityMismatch,
                                full_span,
                                format!(
                                    "port `{port}` on `{}` does not support `Pin.PULL_UP`",
                                    self.ctx.profile_id
                                ),
                            );
                        }
                        PullMode::PullUp
                    }
                    Some("PULL_DOWN") => {
                        if !supports_pull(&port, true, self.ctx) {
                            self.push_err(
                                ErrorCode::ErrPinCapabilityMismatch,
                                full_span,
                                format!(
                                    "port `{port}` on `{}` does not support `Pin.PULL_DOWN`",
                                    self.ctx.profile_id
                                ),
                            );
                        }
                        PullMode::PullDown
                    }
                    _ => PullMode::None,
                };
                (kind, pull, None, None)
            }
            "ADC" => {
                if !supports_analog_in(&port, self.ctx) {
                    self.push_err(
                        ErrorCode::ErrPinCapabilityMismatch,
                        full_span,
                        format!(
                            "port `{port}` on `{}` does not support analog input `machine.ADC`",
                            self.ctx.profile_id
                        ),
                    );
                }
                (
                    HardwareKind::AnalogIn,
                    PullMode::None,
                    Some(default_mpy_adc_u16_codec_id(self.ctx)),
                    Some(default_analog_range(self.ctx)),
                )
            }
            "PWM" => {
                if !supports_pwm(&port, self.ctx) {
                    self.push_err(
                        ErrorCode::ErrPinCapabilityMismatch,
                        full_span,
                        format!(
                            "port `{port}` on `{}` does not support PWM output `machine.PWM`",
                            self.ctx.profile_id
                        ),
                    );
                }
                (
                    HardwareKind::PwmOut,
                    PullMode::None,
                    Some(default_mpy_pwm_u16_codec_id(self.ctx)),
                    None,
                )
            }
            _ => {
                let _ = ctor_span;
                return;
            }
        };

        let id = self.fresh_id();
        self.attach_leading_comments(label_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
        self.hw_by_label.insert(label.clone(), kind);
        self.hw_pin_by_label.insert(label.clone(), port.clone());
        self.hardware.push(HardwareBinding {
            id,
            label,
            pin: port,
            kind,
            pull,
            active_low: false,
            codec,
            range,
            span: full_span,
        });
    }

    fn extract_pin_port(&self, expr: &Expr) -> Option<String> {
        match &expr.kind {
            ExprKind::Literal(Literal::Int(n)) => resolve_pin_from_int(*n, self.ctx),
            ExprKind::Literal(Literal::String(s)) => resolve_pin_from_str(s, self.ctx),
            ExprKind::Call { callee, args } if callee == "Pin" => {
                args.first().and_then(|a| self.extract_pin_port(&a.value))
            }
            ExprKind::Ident(ident) => self.hw_pin_by_label.get(ident).cloned(),
            ExprKind::Literal(Literal::Bool(_) | Literal::Float(_) | Literal::TimeUs(_))
            | ExprKind::Index { .. }
            | ExprKind::Field { .. }
            | ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Foreign { .. } => None,
        }
    }

    fn apply_pending_irqs(&mut self) {
        let irqs = std::mem::take(&mut self.pending_irqs);
        for irq in irqs {
            if !self.hw_pin_by_label.contains_key(&irq.pin_label) {
                self.push_err(
                    ErrorCode::ErrUndeclaredSymbol,
                    irq.span,
                    format!("undeclared Pin `{}` in `.irq(...)`", irq.pin_label),
                );
                continue;
            }
            let Some(pou) = self.pous.iter_mut().find(|p| p.name == irq.handler) else {
                self.push_err(
                    ErrorCode::ErrUnresolvedIsr,
                    irq.span,
                    format!("ISR handler `{}` not defined", irq.handler),
                );
                continue;
            };
            pou.kind = PouKind::Ob {
                ob: ObKind::HwInt {
                    pin_label: irq.pin_label,
                    edge: irq.edge,
                    priority: 1,
                },
            };
            pou.params.clear();
            // Enforce ISR blocking guard (`WAIT_TIME` / `WAIT_TIME_US` forbidden in ISR)
            if let PouBody::Statements(stmts) = &pou.body {
                let mut bad_spans = Vec::new();
                find_blocking_calls(stmts, &mut bad_spans);
                for sp in bad_spans {
                    self.push_err(
                        ErrorCode::ErrIsrForbiddenOp,
                        sp,
                        "blocking `time.sleep_ms`/`sleep_us` is forbidden inside an interrupt handler",
                    );
                }
            }
        }
    }

    /// Reconciles Python-idiomatic constructs into strict ASL v2 declarations:
    /// 1. Declares implicit `for i in range(...)` loop counters in each POU's `locals` so
    ///    `dendri-validate` resolves them without requiring a redundant `i: int = 0` line.
    /// 2. Promotes generic `int` (`DINT`/`INT`) variables initialized from or assigned
    ///    `ANALOG_TO_CODE(_, codec_id)` (e.g. `pot.read_u16()`) to `CODE<codec_id>` so
    ///    `dendri-validate` enforces `ADR-005` strict typing cleanly.
    fn reconcile_loop_vars_and_code_types(&mut self) {
        let int_ty = TypeRef::scalar(MPY_INT);

        // 1. Collect global variables assigned from `ANALOG_TO_CODE(_, codec_id)`, `MILLIS`/`MICROS`/`TIME_DIFF`, & mutated globals
        let mut assigned_code_globals: BTreeMap<String, String> = BTreeMap::new();
        let mut assigned_udint_globals: BTreeSet<String> = BTreeSet::new();
        let mut mutated_globals: BTreeSet<String> = BTreeSet::new();
        for pou in &self.pous {
            if let PouBody::Statements(stmts) = &pou.body {
                collect_code_assigned_vars(stmts, &mut assigned_code_globals);
                collect_udint_assigned_vars(stmts, &mut assigned_udint_globals);
                collect_assigned_var_names(stmts, &mut mutated_globals);
            }
        }
        for decl in &mut self.data {
            if decl.ty == int_ty
                && let Some(codec_id) = decl
                    .initial
                    .as_ref()
                    .and_then(extract_analog_to_code_codec)
                    .or_else(|| assigned_code_globals.get(&decl.name).cloned())
            {
                decl.ty = TypeRef::scalar(ScalarType::Code { codec_id });
            } else if decl.ty == int_ty
                && (decl.initial.as_ref().is_some_and(is_udint_time_expr)
                    || assigned_udint_globals.contains(&decl.name))
            {
                decl.ty = TypeRef::scalar(ScalarType::Udint);
            }
            // Promote unmutated ALL_CAPS pure-literal constants (e.g. `MIN_LEVEL = 20`) to Const
            if decl.scope == StorageScope::Var
                && is_all_caps_const_name(&decl.name)
                && !mutated_globals.contains(&decl.name)
                && matches!(
                    decl.initial.as_ref().map(|e| &e.kind),
                    Some(ExprKind::Literal(_))
                )
            {
                decl.scope = StorageScope::Const;
            }
        }

        // 2. Per-POU local CODE promotion + implicit `for` counter local declarations
        let mut next_id = self.next_id;
        for pou in &mut self.pous {
            let mut local_code_vars: BTreeMap<String, String> = BTreeMap::new();
            let mut local_udint_vars: BTreeSet<String> = BTreeSet::new();
            let mut loop_counters: Vec<(String, Span)> = Vec::new();
            if let PouBody::Statements(stmts) = &pou.body {
                collect_code_assigned_vars(stmts, &mut local_code_vars);
                collect_udint_assigned_vars(stmts, &mut local_udint_vars);
                collect_for_counters(stmts, &mut loop_counters);
            }
            for local in &mut pou.locals {
                if local.ty == int_ty
                    && let Some(codec_id) = local
                        .initial
                        .as_ref()
                        .and_then(extract_analog_to_code_codec)
                        .or_else(|| local_code_vars.get(&local.name).cloned())
                {
                    local.ty = TypeRef::scalar(ScalarType::Code { codec_id });
                } else if local.ty == int_ty
                    && (local.initial.as_ref().is_some_and(is_udint_time_expr)
                        || local_udint_vars.contains(&local.name))
                {
                    local.ty = TypeRef::scalar(ScalarType::Udint);
                }
            }
            let mut declared: BTreeSet<String> = pou
                .params
                .iter()
                .map(|p| p.name.clone())
                .chain(pou.locals.iter().map(|l| l.name.clone()))
                .chain(self.data.iter().map(|d| d.name.clone()))
                .collect();
            for (counter, sp) in loop_counters {
                if declared.insert(counter.clone()) {
                    let id = NodeId::new(format!("mpy_{next_id:04}"));
                    next_id = next_id.saturating_add(1);
                    pou.locals.push(DataDecl {
                        id,
                        name: counter,
                        scope: StorageScope::Var,
                        ty: int_ty.clone(),
                        initial: None,
                        span: sp,
                    });
                }
            }
        }
        self.next_id = next_id;
    }

    fn parse_indented_body(&mut self, collect_locals: bool) -> (Vec<DataDecl>, Vec<Stmt>, Span) {
        let mut locals = Vec::new();
        let mut stmts = Vec::new();
        let _ = self.require_token(&TokenKind::Indent, "indented block");
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Dedent) {
            self.skip_newlines();
            if matches!(self.peek().kind, TokenKind::Dedent | TokenKind::Eof) {
                break;
            }
            if matches!(self.peek().kind, TokenKind::StrLit(_))
                && matches!(
                    self.peek_n(1).kind,
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                )
            {
                // Skip standalone docstring inside function / method body
                let _ = self.bump();
                let _ = self.eat(&TokenKind::Newline);
                continue;
            }
            if collect_locals
                && matches!(
                    &self.peek().kind,
                    TokenKind::Ident(n)
                        if !matches!(n.as_str(), "try" | "except" | "finally" | "with")
                )
                && matches!(self.peek_n(1).kind, TokenKind::Colon)
            {
                let start_tok = self.peek().clone();
                let (name, _) = self.expect_ident("local variable");
                let _ = self.bump(); // `:`
                let (ty, is_const) = self.parse_type_annotation_with_final();
                let (resolved_ty, mut initial) = if self.eat(&TokenKind::Assign) {
                    self.parse_decl_initializer(ty)
                } else {
                    (ty, None)
                };
                let end_span = self.peek().span;
                let _ = self.eat(&TokenKind::Newline);
                let mut ctor_init_args: Option<(Vec<CallArg>, Span)> = None;
                if let Some(Expr {
                    kind: ExprKind::Call { callee, args },
                    span: call_sp,
                }) = &initial
                    && self.fb_names.contains(callee)
                    && !args.is_empty()
                {
                    if self.fb_has_init.contains(callee) {
                        ctor_init_args = Some((args.clone(), *call_sp));
                    }
                    initial = None;
                }
                let id = self.fresh_id();
                self.attach_leading_comments(
                    start_tok.span.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                self.attach_trailing_comment(
                    start_tok.line,
                    CommentAnchor::Node { id: id.clone() },
                );
                locals.push(DataDecl {
                    id,
                    name: name.clone(),
                    scope: if is_const {
                        StorageScope::Const
                    } else {
                        StorageScope::Var
                    },
                    ty: resolved_ty,
                    initial,
                    span: start_tok.span.merge(end_span),
                });
                if let Some((args, call_sp)) = ctor_init_args {
                    let st_id = self.fresh_id();
                    stmts.push(Stmt::new(
                        st_id,
                        StmtKind::MethodCall {
                            receiver: LValue::Var {
                                name,
                                span: start_tok.span,
                            },
                            method: "init".to_owned(),
                            args,
                        },
                        start_tok.span.merge(call_sp),
                    ));
                }
                continue;
            }
            self.parse_stmt_into(&mut stmts);
        }
        let end_span = self.require_token(&TokenKind::Dedent, "dedent");
        (locals, stmts, end_span)
    }

    fn parse_stmt_into(&mut self, out: &mut Vec<Stmt>) {
        // Deterministic `try: ... except ...:` lowering (re-raise-only or list append fallback)
        if matches!(&self.peek().kind, TokenKind::Ident(k) if k == "try")
            && matches!(self.peek_n(1).kind, TokenKind::Colon)
            && self.try_parse_deterministic_try_stmts(out)
        {
            return;
        }
        // Tuple assignment inside a block: `a, b = e1, e2` or `self.a, self.b = x, y`
        if self.try_parse_tuple_assign_stmts(out) {
            return;
        }
        if let Some(mut stmt) = self.parse_stmt() {
            let config = self.lower_local_pin_assignment(&mut stmt);
            out.push(stmt);
            out.extend(config);
        }
    }

    fn lower_local_pin_assignment(&mut self, stmt: &mut Stmt) -> Option<Stmt> {
        let StmtKind::Assign {
            target: LValue::Var { name, span },
            value,
        } = &mut stmt.kind
        else {
            return None;
        };
        let ExprKind::Call { callee, args } = &value.kind else {
            return None;
        };
        if callee != "Pin"
            || self.current_global_decls.contains(name)
            || args.len() > 3
            || args.iter().any(|arg| {
                arg.name
                    .as_deref()
                    .is_some_and(|name| !matches!(name, "mode" | "pull"))
            })
        {
            return None;
        }
        let (pin, config) = extract_pin_ctor_args(args)?;
        if args.len() > 1 && config.is_none() {
            return None;
        }
        self.local_hw_handles
            .insert(name.clone(), MpyHandleKind::Pin);
        *value = pin;
        let (mode, pull) = config?;
        self.imports.insert("std.mpy.*".to_owned());
        Some(Stmt::new(
            self.fresh_id(),
            pin_config(
                Expr::new(ExprKind::Ident(name.clone()), *span),
                mode,
                pull,
                stmt.span,
            ),
            stmt.span,
        ))
    }

    fn try_parse_deterministic_try_stmts(&mut self, out: &mut Vec<Stmt>) -> bool {
        let saved_pos = self.pos;
        let saved_diag_len = self.diagnostics.len();
        let saved_id = self.next_id;
        let saved_comments_len = self.comments.len();
        let saved_next_comment = self.next_comment;
        let try_tok = self.bump(); // `try`
        if !self.eat(&TokenKind::Colon) || !self.eat(&TokenKind::Newline) {
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            self.next_id = saved_id;
            self.comments.truncate(saved_comments_len);
            self.next_comment = saved_next_comment;
            return false;
        }
        let (_, try_body, _) = self.parse_indented_body(false);
        if self.diagnostics.len() != saved_diag_len
            || !matches!(&self.peek().kind, TokenKind::Ident(k) if k == "except")
        {
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            self.next_id = saved_id;
            self.comments.truncate(saved_comments_len);
            self.next_comment = saved_next_comment;
            return false;
        }

        // Inspect all `except` clauses without mutating parser state until verified.
        let mut all_reraise_only = true;
        let mut except_bodies: Vec<Vec<Stmt>> = Vec::new();
        while matches!(&self.peek().kind, TokenKind::Ident(k) if k == "except") {
            let _ = self.bump(); // `except`
            while !self.is_eof()
                && !matches!(self.peek().kind, TokenKind::Colon | TokenKind::Newline)
            {
                let _ = self.bump();
            }
            if !self.eat(&TokenKind::Colon) || !self.eat(&TokenKind::Newline) {
                all_reraise_only = false;
                break;
            }
            let body_tok_start = self.pos;
            let is_reraise = self.block_tokens_are_reraise_only(body_tok_start);
            if is_reraise {
                // Skip the indented except block cleanly without creating Foreign statements.
                if self.eat(&TokenKind::Indent) {
                    let mut d = 1usize;
                    while !self.is_eof() && d > 0 {
                        let t = self.bump();
                        if matches!(t.kind, TokenKind::Indent) {
                            d = d.saturating_add(1);
                        } else if matches!(t.kind, TokenKind::Dedent) {
                            d = d.saturating_sub(1);
                        }
                    }
                }
                except_bodies.push(Vec::new());
            } else {
                all_reraise_only = false;
                let (_, exc_stmts, _) = self.parse_indented_body(false);
                if self.diagnostics.len() != saved_diag_len {
                    self.pos = saved_pos;
                    self.diagnostics.truncate(saved_diag_len);
                    self.next_id = saved_id;
                    self.comments.truncate(saved_comments_len);
                    self.next_comment = saved_next_comment;
                    return false;
                }
                except_bodies.push(exc_stmts);
            }
        }

        // Reject `else:` / `finally:` attached to `try` (preserve verbatim as Foreign).
        if matches!(self.peek().kind, TokenKind::KwElse)
            || matches!(&self.peek().kind, TokenKind::Ident(k) if k == "finally")
        {
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            self.next_id = saved_id;
            self.comments.truncate(saved_comments_len);
            self.next_comment = saved_next_comment;
            return false;
        }

        // Pattern A: re-raise-only `except` -> emit `<try_body>` directly!
        if all_reraise_only {
            out.extend(try_body);
            return true;
        }

        // Pattern B: `try: vals.append(sample) except OSError: vals.append(fallback)`
        if try_body.len() == 1
            && except_bodies.len() == 1
            && let Some(try_stmt) = try_body.first()
            && let Some(exc_body) = except_bodies.first()
            && exc_body.len() == 1
            && let Some(exc_stmt) = exc_body.first()
            && let Some((list_a, sample_expr)) = extract_list_append_stmt(try_stmt)
            && let Some((list_b, fallback_expr)) = extract_list_append_stmt(exc_stmt)
            && list_a == list_b
        {
            let sp = try_tok.span.merge(exc_stmt.span);
            let id = self.fresh_id();
            // Re-anchor any comments attached to the discarded inner `append` statements onto `id`.
            let old_a = try_stmt.id.clone();
            let old_b = exc_stmt.id.clone();
            for c in &mut self.comments {
                if let CommentAnchor::Node { id: ref mut cid } = c.anchor
                    && (*cid == old_a || *cid == old_b)
                {
                    *cid = id.clone();
                }
            }
            out.push(Stmt::new(
                id,
                StmtKind::Call {
                    callee: "__LIST_TRY_APPEND".to_owned(),
                    args: vec![
                        CallArg {
                            name: None,
                            span: try_stmt.span,
                            value: Expr::new(ExprKind::Ident(list_a), try_stmt.span),
                        },
                        CallArg {
                            name: None,
                            span: sample_expr.span,
                            value: sample_expr,
                        },
                        CallArg {
                            name: None,
                            span: fallback_expr.span,
                            value: fallback_expr,
                        },
                    ],
                },
                sp,
            ));
            return true;
        }

        self.pos = saved_pos;
        self.diagnostics.truncate(saved_diag_len);
        self.next_id = saved_id;
        self.comments.truncate(saved_comments_len);
        self.next_comment = saved_next_comment;
        false
    }

    fn block_tokens_are_reraise_only(&self, start_idx: usize) -> bool {
        if !matches!(
            self.tokens.get(start_idx).map(|t| &t.kind),
            Some(TokenKind::Indent)
        ) {
            return false;
        }
        let mut idx = start_idx.saturating_add(1);
        let mut depth = 1usize;
        let mut saw_raise = false;
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::Indent) {
                depth = depth.saturating_add(1);
            } else if matches!(tok.kind, TokenKind::Dedent) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            } else if matches!(tok.kind, TokenKind::Eof) {
                break;
            } else if matches!(
                tok.kind,
                TokenKind::Assign
                    | TokenKind::PlusAssign
                    | TokenKind::MinusAssign
                    | TokenKind::StarAssign
                    | TokenKind::SlashAssign
                    | TokenKind::KwReturn
                    | TokenKind::KwBreak
                    | TokenKind::KwContinue
            ) {
                return false;
            } else if matches!(&tok.kind, TokenKind::Ident(s) if s == "raise") {
                saw_raise = true;
            }
            idx = idx.saturating_add(1);
        }
        saw_raise
    }

    fn try_parse_tuple_assign_stmts(&mut self, out: &mut Vec<Stmt>) -> bool {
        if !matches!(self.peek().kind, TokenKind::Ident(_)) {
            return false;
        }
        let saved_pos = self.pos;
        let saved_diag_len = self.diagnostics.len();
        let saved_id = self.next_id;
        let saved_comments_len = self.comments.len();
        let saved_next_comment = self.next_comment;
        let start_tok = self.peek().clone();
        let line = start_tok.line;

        let first = self.parse_expr();
        if !matches!(self.peek().kind, TokenKind::Comma) {
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            self.next_id = saved_id;
            self.comments.truncate(saved_comments_len);
            self.next_comment = saved_next_comment;
            return false;
        }
        let mut lhs_exprs = vec![first];
        while self.eat(&TokenKind::Comma) {
            if matches!(self.peek().kind, TokenKind::Assign) {
                break;
            }
            lhs_exprs.push(self.parse_expr());
        }
        if !self.eat(&TokenKind::Assign) {
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            self.next_id = saved_id;
            self.comments.truncate(saved_comments_len);
            self.next_comment = saved_next_comment;
            return false;
        }
        let mut rhs_exprs = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Newline | TokenKind::Dedent)
        {
            rhs_exprs.push(self.parse_expr());
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let targets: Option<Vec<LValue>> = lhs_exprs.iter().map(expr_to_lvalue).collect();
        let at_eol = matches!(
            self.peek().kind,
            TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
        );
        if self.diagnostics.len() == saved_diag_len
            && at_eol
            && let Some(lvs) = targets
            && lvs.len() == rhs_exprs.len()
            && lvs.len() >= 2
        {
            let _ = self.eat(&TokenKind::Newline);
            let last_idx = lvs.len().saturating_sub(1);
            for (idx, (lv, rhs)) in lvs.into_iter().zip(rhs_exprs).enumerate() {
                let sp = start_tok.span.merge(rhs.span);
                let id = self.fresh_id();
                if idx == 0 {
                    self.attach_leading_comments(
                        start_tok.span.start,
                        CommentAnchor::Node { id: id.clone() },
                    );
                }
                if idx == last_idx {
                    self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
                }
                out.push(Stmt::new(
                    id,
                    StmtKind::Assign {
                        target: lv,
                        value: rhs,
                    },
                    sp,
                ));
            }
            return true;
        }
        self.pos = saved_pos;
        self.diagnostics.truncate(saved_diag_len);
        self.next_id = saved_id;
        self.comments.truncate(saved_comments_len);
        self.next_comment = saved_next_comment;
        false
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        let start_tok = self.peek().clone();
        let line = start_tok.line;
        if matches!(start_tok.kind, TokenKind::KwPass) {
            let _ = self.bump();
            let _ = self.eat(&TokenKind::Newline);
            None
        } else if self.in_method_owner.is_some()
            && matches!(&start_tok.kind, TokenKind::Ident(kw) if kw == "raise")
            && matches!(&self.peek_n(1).kind, TokenKind::Ident(exc) if exc == "NotImplementedError")
        {
            // Abstract stub method body inside a base FB (`raise NotImplementedError(...)`)
            let _ = self.bump(); // `raise`
            let _ = self.bump(); // `NotImplementedError`
            if self.eat(&TokenKind::LParen) {
                let mut depth = 1usize;
                while !self.is_eof() && depth > 0 {
                    let t = self.bump();
                    if matches!(t.kind, TokenKind::LParen) {
                        depth = depth.saturating_add(1);
                    } else if matches!(t.kind, TokenKind::RParen) {
                        depth = depth.saturating_sub(1);
                    }
                }
            }
            let _ = self.eat(&TokenKind::Newline);
            None
        } else if matches!(start_tok.kind, TokenKind::KwGlobal) {
            let _ = self.bump();
            loop {
                let (gname, _) = self.expect_ident("global variable");
                if !gname.is_empty() {
                    self.current_global_decls.insert(gname);
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let _ = self.eat(&TokenKind::Newline);
            None
        } else if matches!(start_tok.kind, TokenKind::KwIf) {
            Some(self.parse_if_stmt())
        } else if matches!(start_tok.kind, TokenKind::KwWhile) {
            Some(self.parse_while_stmt())
        } else if matches!(start_tok.kind, TokenKind::KwFor) {
            Some(self.parse_for_stmt())
        } else if matches!(start_tok.kind, TokenKind::KwBreak) {
            let sp = self.bump().span;
            let _ = self.eat(&TokenKind::Newline);
            if self.in_loop_depth == 0 {
                self.push_err(
                    ErrorCode::ErrBreakOutsideLoop,
                    sp,
                    "`break` statement outside of loop",
                );
            }
            let id = self.fresh_id();
            self.attach_leading_comments(sp.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            Some(Stmt::new(id, StmtKind::Break, sp))
        } else if matches!(start_tok.kind, TokenKind::KwContinue) {
            let sp = self.bump().span;
            let _ = self.eat(&TokenKind::Newline);
            if self.in_loop_depth == 0 {
                self.push_err(
                    ErrorCode::ErrContinueOutsideLoop,
                    sp,
                    "`continue` statement outside of loop",
                );
            }
            let id = self.fresh_id();
            self.attach_leading_comments(sp.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            Some(Stmt::new(id, StmtKind::Continue, sp))
        } else if matches!(start_tok.kind, TokenKind::KwReturn) {
            let sp = self.bump().span;
            let value = if matches!(
                self.peek().kind,
                TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
            ) {
                None
            } else {
                Some(self.parse_expr())
            };
            let end_sp = value.as_ref().map_or(sp, |v| v.span);
            let _ = self.eat(&TokenKind::Newline);
            let id = self.fresh_id();
            self.attach_leading_comments(sp.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            Some(Stmt::new(id, StmtKind::Return { value }, sp.merge(end_sp)))
        } else {
            Some(self.parse_simple_stmt())
        }
    }

    fn parse_if_stmt(&mut self) -> Stmt {
        let start_tok = self.bump(); // `if`
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        let condition = self.parse_expr();
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline");
        let (_, then_body, mut end_span) = self.parse_indented_body(false);

        let mut elif_arms = Vec::new();
        while matches!(self.peek().kind, TokenKind::KwElif) {
            let _ = self.bump();
            let c = self.parse_expr();
            let _ = self.require_token(&TokenKind::Colon, "`:`");
            let _ = self.require_token(&TokenKind::Newline, "newline");
            let (_, body, sp) = self.parse_indented_body(false);
            end_span = sp;
            elif_arms.push(ElifArm { condition: c, body });
        }

        let else_body = if self.eat(&TokenKind::KwElse) {
            let _ = self.require_token(&TokenKind::Colon, "`:`");
            let _ = self.require_token(&TokenKind::Newline, "newline");
            let (_, body, sp) = self.parse_indented_body(false);
            end_span = sp;
            body
        } else {
            Vec::new()
        };

        Stmt::new(
            id,
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            },
            start_tok.span.merge(end_span),
        )
    }

    fn parse_while_stmt(&mut self) -> Stmt {
        let start_tok = self.bump(); // `while`
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        let condition = self.parse_expr();
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline");
        self.in_loop_depth = self.in_loop_depth.saturating_add(1);
        let (_, body, end_span) = self.parse_indented_body(false);
        self.in_loop_depth = self.in_loop_depth.saturating_sub(1);
        Stmt::new(
            id,
            StmtKind::While { condition, body },
            start_tok.span.merge(end_span),
        )
    }

    fn parse_for_stmt(&mut self) -> Stmt {
        let saved_pos = self.pos;
        let saved_diag_len = self.diagnostics.len();
        let start_tok = self.bump(); // `for`
        let id = self.fresh_id();
        let (raw_var, var_span) = self.expect_ident("loop variable");
        let var = if raw_var == "_" {
            if self.in_loop_depth == 0 {
                "_loop_i".to_owned()
            } else {
                format!("_loop_i{}", self.in_loop_depth)
            }
        } else {
            raw_var
        };
        let _ = self.require_token(&TokenKind::KwIn, "`in`");
        let range_expr = self.parse_expr();
        let is_range = matches!(
            &range_expr.kind,
            ExprKind::Call { callee, .. } if callee == "range"
        );
        if !is_range {
            // Deterministic string iteration: `for ch in text:` ->
            // `FOR _idx_ch := 0 TO STR_LEN(text) (exclusive) DO ch := STR_CHAR_AT(text, _idx_ch); ...`
            if matches!(range_expr.kind, ExprKind::Ident(_) | ExprKind::Field { .. })
                && matches!(self.peek().kind, TokenKind::Colon)
            {
                self.attach_leading_comments(
                    start_tok.span.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                let _ = self.bump(); // `:`
                let _ = self.require_token(&TokenKind::Newline, "newline");
                self.in_loop_depth = self.in_loop_depth.saturating_add(1);
                let (_, mut body, end_span) = self.parse_indented_body(false);
                self.in_loop_depth = self.in_loop_depth.saturating_sub(1);

                let idx_name = format!("_idx_{var}");
                let char_assign_id = self.fresh_id();
                let char_assign = Stmt::new(
                    char_assign_id,
                    StmtKind::Assign {
                        target: LValue::Var {
                            name: var,
                            span: var_span,
                        },
                        value: Expr::new(
                            ExprKind::Call {
                                callee: "STR_CHAR_AT".to_owned(),
                                args: vec![
                                    CallArg {
                                        name: None,
                                        span: range_expr.span,
                                        value: range_expr.clone(),
                                    },
                                    CallArg {
                                        name: None,
                                        span: var_span,
                                        value: Expr::new(
                                            ExprKind::Ident(idx_name.clone()),
                                            var_span,
                                        ),
                                    },
                                ],
                            },
                            var_span.merge(range_expr.span),
                        ),
                    },
                    var_span.merge(range_expr.span),
                );
                body.insert(0, char_assign);
                return Stmt::new(
                    id,
                    StmtKind::For {
                        counter: idx_name,
                        from: Expr::new(ExprKind::Literal(Literal::Int(0)), range_expr.span),
                        to: Expr::new(
                            ExprKind::Call {
                                callee: "STR_LEN".to_owned(),
                                args: vec![CallArg {
                                    name: None,
                                    span: range_expr.span,
                                    value: range_expr,
                                }],
                            },
                            start_tok.span,
                        ),
                        inclusive: false,
                        step: Expr::new(ExprKind::Literal(Literal::Int(1)), start_tok.span),
                        body,
                    },
                    start_tok.span.merge(end_span),
                );
            }
            // Preserve arbitrary non-`range(...)` Python iteration verbatim as Foreign(F0).
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
            let end_sp = self.skip_block_and_get_end_span();
            let full_sp = start_tok.span.merge(end_sp);
            let raw = self
                .src
                .get(
                    usize::try_from(full_sp.start).unwrap_or(0)
                        ..usize::try_from(full_sp.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim_end();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            return Stmt::new(
                id,
                StmtKind::Foreign {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text: dedent_foreign_block(raw),
                    pack_hint: None,
                },
                full_sp,
            );
        }
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        let _ = self.require_token(&TokenKind::Colon, "`:`");
        let _ = self.require_token(&TokenKind::Newline, "newline");
        self.in_loop_depth = self.in_loop_depth.saturating_add(1);
        let (_, body, end_span) = self.parse_indented_body(false);
        self.in_loop_depth = self.in_loop_depth.saturating_sub(1);

        let (start, end, step) = if let ExprKind::Call { callee, args } = range_expr.kind
            && callee == "range"
        {
            match args.as_slice() {
                [stop] => (
                    Expr::new(ExprKind::Literal(Literal::Int(0)), stop.span),
                    stop.value.clone(),
                    None,
                ),
                [s, e] => (s.value.clone(), e.value.clone(), None),
                [s, e, st] => (s.value.clone(), e.value.clone(), Some(st.value.clone())),
                _ => {
                    self.push_err(
                        ErrorCode::ErrArityMismatch,
                        range_expr.span,
                        "`range(...)` expects 1, 2, or 3 arguments",
                    );
                    (
                        Expr::new(ExprKind::Literal(Literal::Int(0)), range_expr.span),
                        Expr::new(ExprKind::Literal(Literal::Int(0)), range_expr.span),
                        None,
                    )
                }
            }
        } else {
            (
                Expr::new(ExprKind::Literal(Literal::Int(0)), range_expr.span),
                Expr::new(ExprKind::Literal(Literal::Int(0)), range_expr.span),
                None,
            )
        };

        let step_expr =
            step.unwrap_or_else(|| Expr::new(ExprKind::Literal(Literal::Int(1)), range_expr.span));

        Stmt::new(
            id,
            StmtKind::For {
                counter: var,
                from: start,
                to: end,
                inclusive: false,
                step: step_expr,
                body,
            },
            start_tok.span.merge(end_span),
        )
    }

    fn parse_simple_stmt(&mut self) -> Stmt {
        let start_tok = self.peek().clone();
        let line = start_tok.line;

        // Check for unrecognized compound/Python keywords (`try`, `with`, `raise`, etc.) -> Foreign(F0)
        if let TokenKind::Ident(kw) = &start_tok.kind
            && matches!(
                kw.as_str(),
                "try" | "except" | "finally" | "with" | "raise" | "assert" | "del" | "yield"
            )
        {
            let is_block = matches!(kw.as_str(), "try" | "except" | "finally" | "with");
            let (text, sp) = if is_block {
                let mut end_sp = self.skip_block_and_get_end_span();
                if kw == "try" {
                    while matches!(&self.peek().kind, TokenKind::Ident(k) if matches!(k.as_str(), "except" | "finally"))
                        || matches!(self.peek().kind, TokenKind::KwElse)
                    {
                        end_sp = self.skip_block_and_get_end_span();
                    }
                }
                let full_sp = start_tok.span.merge(end_sp);
                let raw = self
                    .src
                    .get(
                        usize::try_from(full_sp.start).unwrap_or(0)
                            ..usize::try_from(full_sp.end).unwrap_or(0),
                    )
                    .unwrap_or("")
                    .trim_end();
                (dedent_foreign_block(raw), full_sp)
            } else {
                let t = self.consume_line_as_foreign_text();
                (t, start_tok.span)
            };
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            return Stmt::new(
                id,
                StmtKind::Foreign {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                },
                sp,
            );
        }

        let lhs = self.parse_expr();

        // Assignment or augmented assignment
        if matches!(self.peek().kind, TokenKind::Assign) {
            let _ = self.bump();
            let rhs = if matches!(self.peek().kind, TokenKind::LBracket)
                && matches!(self.peek_n(1).kind, TokenKind::RBracket)
            {
                let lb = self.bump().span;
                let rb = self.bump().span;
                Expr::new(
                    ExprKind::Call {
                        callee: "__EMPTY_LIST".to_owned(),
                        args: Vec::new(),
                    },
                    lb.merge(rb),
                )
            } else {
                self.parse_expr()
            };
            let sp = lhs.span.merge(rhs.span);
            let _ = self.eat(&TokenKind::Newline);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            let Some(target) = expr_to_lvalue(&lhs) else {
                self.push_err(
                    ErrorCode::ErrTomlSyntax,
                    lhs.span,
                    "invalid assignment target",
                );
                return Stmt::new(
                    id,
                    StmtKind::Assign {
                        target: LValue::Var {
                            name: "_invalid".to_owned(),
                            span: lhs.span,
                        },
                        value: rhs,
                    },
                    sp,
                );
            };
            return Stmt::new(id, StmtKind::Assign { target, value: rhs }, sp);
        }

        let aug_op = if matches!(self.peek().kind, TokenKind::PlusAssign) {
            Some(BinaryOp::Add)
        } else if matches!(self.peek().kind, TokenKind::MinusAssign) {
            Some(BinaryOp::Sub)
        } else if matches!(self.peek().kind, TokenKind::StarAssign) {
            Some(BinaryOp::Mul)
        } else if matches!(self.peek().kind, TokenKind::SlashAssign) {
            Some(BinaryOp::Div)
        } else if matches!(self.peek().kind, TokenKind::FloorDivAssign) {
            Some(BinaryOp::FloorDiv)
        } else if matches!(self.peek().kind, TokenKind::PercentAssign) {
            Some(BinaryOp::FloorMod)
        } else if matches!(self.peek().kind, TokenKind::AmpAssign) {
            Some(BinaryOp::BitAnd)
        } else if matches!(self.peek().kind, TokenKind::PipeAssign) {
            Some(BinaryOp::BitOr)
        } else if matches!(self.peek().kind, TokenKind::CaretAssign) {
            Some(BinaryOp::BitXor)
        } else if matches!(self.peek().kind, TokenKind::ShlAssign) {
            Some(BinaryOp::Shl)
        } else if matches!(self.peek().kind, TokenKind::ShrAssign) {
            Some(BinaryOp::Shr)
        } else {
            None
        };

        if let Some(op) = aug_op {
            let _ = self.bump();
            let rhs = self.parse_expr();
            let sp = lhs.span.merge(rhs.span);
            let _ = self.eat(&TokenKind::Newline);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            let Some(target) = expr_to_lvalue(&lhs) else {
                self.push_err(
                    ErrorCode::ErrTomlSyntax,
                    lhs.span,
                    "invalid augmented assignment target",
                );
                return Stmt::new(
                    id,
                    StmtKind::Assign {
                        target: LValue::Var {
                            name: "_invalid".to_owned(),
                            span: lhs.span,
                        },
                        value: rhs,
                    },
                    sp,
                );
            };
            let (left, right) = if op == BinaryOp::Div {
                (promote_expr_to_real(lhs), promote_expr_to_real(rhs))
            } else {
                (lhs, rhs)
            };
            let value = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                sp,
            );
            return Stmt::new(id, StmtKind::Assign { target, value }, sp);
        }

        let _ = self.eat(&TokenKind::Newline);
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
        let sp = lhs.span;

        // Lower call expression statement into StmtKind::{Call, MethodCall}
        match lhs.kind {
            ExprKind::Call { callee, args } => {
                // Standalone `Pin(pin_expr, mode[, pull])` -> `PIN_CONFIG(pin_expr, mode, pull)`
                if callee == "Pin"
                    && args.len() >= 2
                    && let Some((pin_val, Some((mode_v, pull_v)))) = extract_pin_ctor_args(&args)
                {
                    self.imports.insert("std.mpy.*".to_owned());
                    return Stmt::new(
                        id,
                        StmtKind::Call {
                            callee: "PIN_CONFIG".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_val.span,
                                    value: pin_val,
                                },
                                CallArg {
                                    name: None,
                                    span: sp,
                                    value: Expr::new(ExprKind::Literal(Literal::Int(mode_v)), sp),
                                },
                                CallArg {
                                    name: None,
                                    span: sp,
                                    value: Expr::new(ExprKind::Literal(Literal::Int(pull_v)), sp),
                                },
                            ],
                        },
                        sp,
                    );
                }
                Stmt::new(id, StmtKind::Call { callee, args }, sp)
            }
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                // Hardware Pin/PWM methods!
                if let ExprKind::Ident(ref label) = receiver.kind
                    && let Some(&hw_kind) = self.hw_by_label.get(label)
                    && let Some(hw_stmt) = self.lower_hardware_method_stmt(
                        id.clone(),
                        label,
                        hw_kind,
                        &method,
                        &args,
                        sp,
                    )
                {
                    return hw_stmt;
                }
                if let Some(recv_lv) = expr_to_lvalue(&receiver) {
                    Stmt::new(
                        id,
                        StmtKind::MethodCall {
                            receiver: recv_lv,
                            method,
                            args,
                        },
                        sp,
                    )
                } else {
                    let raw = self
                        .src
                        .get(
                            usize::try_from(sp.start).unwrap_or(0)
                                ..usize::try_from(sp.end).unwrap_or(0),
                        )
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    Stmt::new(
                        id,
                        StmtKind::Foreign {
                            language: LanguageId::Micropython.as_str().to_owned(),
                            fidelity: ForeignFidelity::F0,
                            text: raw,
                            pack_hint: None,
                        },
                        sp,
                    )
                }
            }
            ExprKind::Foreign { language, text } => Stmt::new(
                id,
                StmtKind::Foreign {
                    language,
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                },
                sp,
            ),
            ExprKind::Literal(_)
            | ExprKind::Ident(_)
            | ExprKind::Index { .. }
            | ExprKind::Field { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. } => {
                let raw = self
                    .src
                    .get(
                        usize::try_from(sp.start).unwrap_or(0)
                            ..usize::try_from(sp.end).unwrap_or(0),
                    )
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                Stmt::new(
                    id,
                    StmtKind::Foreign {
                        language: LanguageId::Micropython.as_str().to_owned(),
                        fidelity: ForeignFidelity::F0,
                        text: raw,
                        pack_hint: None,
                    },
                    sp,
                )
            }
        }
    }

    fn lower_hardware_method_stmt(
        &mut self,
        id: NodeId,
        label: &str,
        hw_kind: HardwareKind,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Option<Stmt> {
        let pin_arg = CallArg {
            name: None,
            value: Expr::new(ExprKind::Ident(label.to_owned()), span),
            span,
        };
        match (hw_kind, method) {
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "on") => {
                Some(Stmt::new(
                    id,
                    StmtKind::Call {
                        callee: "DIGITAL_WRITE".to_owned(),
                        args: vec![
                            pin_arg,
                            CallArg {
                                name: None,
                                value: Expr::new(ExprKind::Literal(Literal::Bool(true)), span),
                                span,
                            },
                        ],
                    },
                    span,
                ))
            }
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "off") => {
                Some(Stmt::new(
                    id,
                    StmtKind::Call {
                        callee: "DIGITAL_WRITE".to_owned(),
                        args: vec![
                            pin_arg,
                            CallArg {
                                name: None,
                                value: Expr::new(ExprKind::Literal(Literal::Bool(false)), span),
                                span,
                            },
                        ],
                    },
                    span,
                ))
            }
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "toggle")
                if args.is_empty() =>
            {
                let read_pin = Expr::new(
                    ExprKind::Call {
                        callee: "DIGITAL_READ".to_owned(),
                        args: vec![pin_arg.clone()],
                    },
                    span,
                );
                let inverted = Expr::new(
                    ExprKind::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(read_pin),
                    },
                    span,
                );
                Some(Stmt::new(
                    id,
                    StmtKind::Call {
                        callee: "DIGITAL_WRITE".to_owned(),
                        args: vec![
                            pin_arg,
                            CallArg {
                                name: None,
                                value: inverted,
                                span,
                            },
                        ],
                    },
                    span,
                ))
            }
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "value")
                if args.len() == 1 =>
            {
                let v = args.first()?.value.clone();
                // Normalize `pin.value(1)` / `pin.value(0)` to `BOOL` literal for strict ASL typing
                let bool_val = if let ExprKind::Literal(Literal::Int(0)) = v.kind {
                    Expr::new(ExprKind::Literal(Literal::Bool(false)), v.span)
                } else if let ExprKind::Literal(Literal::Int(1)) = v.kind {
                    Expr::new(ExprKind::Literal(Literal::Bool(true)), v.span)
                } else {
                    v
                };
                Some(Stmt::new(
                    id,
                    StmtKind::Call {
                        callee: "DIGITAL_WRITE".to_owned(),
                        args: vec![
                            pin_arg,
                            CallArg {
                                name: None,
                                value: bool_val,
                                span,
                            },
                        ],
                    },
                    span,
                ))
            }
            (HardwareKind::PwmOut, "duty_u16") if args.len() == 1 => {
                let v = args.first()?.value.clone();
                if let Some(cval) = eval_const_int(&v)
                    && !(0..=65_535).contains(&cval)
                {
                    self.push_warn(
                        ErrorCode::WarnDutyClamped,
                        v.span,
                        format!(
                            "`duty_u16({cval})` exceeds 16-bit MicroPython PWM range [0, 65535] and will clamp"
                        ),
                    );
                }
                let pwm_codec = default_mpy_pwm_u16_codec_id(self.ctx);
                if pwm_codec != "mpy_pwm_u16" {
                    // The declared hardware codec describes the output pin. The argument
                    // to duty_u16 still belongs to the source API's normalized range.
                    return Some(Stmt::new(
                        id,
                        StmtKind::Call {
                            callee: "PWM_WRITE_U16".to_owned(),
                            args: vec![
                                pin_arg,
                                CallArg {
                                    name: None,
                                    span: v.span,
                                    value: v,
                                },
                            ],
                        },
                        span,
                    ));
                }

                let code_to_analog = Expr::new(
                    ExprKind::Call {
                        callee: "CODE_TO_ANALOG".to_owned(),
                        args: vec![
                            CallArg {
                                name: None,
                                value: v,
                                span,
                            },
                            CallArg {
                                name: None,
                                value: Expr::new(
                                    ExprKind::Literal(Literal::String(pwm_codec)),
                                    span,
                                ),
                                span,
                            },
                        ],
                    },
                    span,
                );
                let analog_to_duty = Expr::new(
                    ExprKind::Call {
                        callee: "ANALOG_TO_DUTY".to_owned(),
                        args: vec![CallArg {
                            name: None,
                            value: code_to_analog,
                            span,
                        }],
                    },
                    span,
                );
                Some(Stmt::new(
                    id,
                    StmtKind::Call {
                        callee: "PWM_WRITE".to_owned(),
                        args: vec![
                            pin_arg,
                            CallArg {
                                name: None,
                                value: analog_to_duty,
                                span,
                            },
                        ],
                    },
                    span,
                ))
            }
            _ => None,
        }
    }

    // -----------------------------------------------------------------------
    // Pratt Expression Parser
    // -----------------------------------------------------------------------

    fn parse_expr(&mut self) -> Expr {
        self.parse_expr_with_depth(0)
    }

    fn parse_expr_with_depth(&mut self, depth: usize) -> Expr {
        let lhs = self.parse_expr_bp(0, depth);
        // Python conditional (ternary) expression: `a if cond else b` -> ASL `SEL(cond, b, a)`
        if matches!(self.peek().kind, TokenKind::KwIf) {
            let _ = self.bump();
            let cond = self.parse_expr_bp(0, depth.saturating_add(1));
            let _ = self.require_token(&TokenKind::KwElse, "`else`");
            let else_expr = self.parse_expr_with_depth(depth.saturating_add(1));
            let sp = lhs.span.merge(else_expr.span);
            if !expr_contains_foreign(&lhs)
                && !expr_contains_foreign(&cond)
                && !expr_contains_foreign(&else_expr)
            {
                self.imports.insert("std.iec.math".to_owned());
                return Expr::new(
                    ExprKind::Call {
                        callee: "SEL".to_owned(),
                        args: vec![
                            CallArg {
                                name: None,
                                span: cond.span,
                                value: cond,
                            },
                            CallArg {
                                name: None,
                                span: else_expr.span,
                                value: else_expr,
                            },
                            CallArg {
                                name: None,
                                span: lhs.span,
                                value: lhs,
                            },
                        ],
                    },
                    sp,
                );
            }
            let raw = self
                .src
                .get(usize::try_from(sp.start).unwrap_or(0)..usize::try_from(sp.end).unwrap_or(0))
                .unwrap_or("")
                .trim()
                .to_owned();
            return Expr::new(
                ExprKind::Foreign {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    text: raw,
                },
                sp,
            );
        }
        lhs
    }

    // A pure subject and literal sequence can safely become equality tests.
    // Avoid duplicating calls, subscripts or other potentially effectful operands.
    fn literal_membership(&mut self, subject: &Expr, negate: bool) -> Option<Expr> {
        if !matches!(subject.kind, ExprKind::Ident(_) | ExprKind::Literal(_)) {
            return None;
        }
        let tuple = matches!(self.peek().kind, TokenKind::LParen);
        if !tuple && !matches!(self.peek().kind, TokenKind::LBracket) {
            return None;
        }
        let mut i = 1usize;
        let mut tests = Vec::new();
        loop {
            let t = self.peek_n(i);
            let value = if let TokenKind::IntLit(n) = t.kind {
                Literal::Int(n)
            } else if let TokenKind::StrLit(ref s) = t.kind {
                Literal::String(s.clone())
            } else {
                return None;
            };
            let op = if negate { BinaryOp::Ne } else { BinaryOp::Eq };
            tests.push(binary_expr(
                op,
                subject.clone(),
                Expr::new(ExprKind::Literal(value), t.span),
                subject.span.merge(t.span),
            ));
            i = i.saturating_add(1);
            let comma = matches!(self.peek_n(i).kind, TokenKind::Comma);
            if comma {
                i = i.saturating_add(1);
            }
            if matches!(self.peek_n(i).kind, TokenKind::RParen | TokenKind::RBracket) {
                if tuple && !comma && tests.len() == 1 {
                    return None;
                }
                break;
            }
            if !comma || tests.len() >= 32 {
                return None;
            }
        }
        let span = subject.span.merge(self.peek_n(i).span);
        self.pos = self.pos.saturating_add(i).saturating_add(1);
        let join = if negate { BinaryOp::And } else { BinaryOp::Or };
        tests
            .into_iter()
            .reduce(|a, b| binary_expr(join, a, b, span))
    }

    fn parse_expr_bp(&mut self, min_bp: u8, depth: usize) -> Expr {
        if depth > 64 {
            let sp = self.peek().span;
            self.push_err(
                ErrorCode::ErrRecursionDepth,
                sp,
                "expression nesting exceeds MicroPython parser depth limit",
            );
            return Expr::new(ExprKind::Literal(Literal::Int(0)), sp);
        }

        let mut lhs = self.parse_prefix(depth);
        let mut comparison_end: Option<Expr> = None;

        loop {
            // Postfix: `.field`, `.method(...)`, `[index]`, `(args...)`
            if matches!(self.peek().kind, TokenKind::Dot) {
                let _ = self.bump();
                let (field, fspan) = self.expect_ident("attribute");
                if self.eat(&TokenKind::LParen) {
                    let args = self.parse_call_args(depth);
                    let end_sp = self.require_token(&TokenKind::RParen, "`)`");
                    let sp = lhs.span.merge(end_sp);
                    lhs = self.lower_method_call_expr(lhs, field, args, sp);
                } else {
                    let sp = lhs.span.merge(fspan);
                    // Rewrite `super().field` -> `SUPER.field` inside methods
                    if self.in_method_owner.is_some()
                        && matches!(&lhs.kind, ExprKind::Call { callee, args } if callee == "super" && args.is_empty())
                    {
                        lhs = Expr::new(
                            ExprKind::Field {
                                base: Box::new(Expr::new(
                                    ExprKind::Ident("SUPER".to_owned()),
                                    lhs.span,
                                )),
                                field,
                            },
                            sp,
                        );
                    } else if let ExprKind::Ident(ref cls) = lhs.kind
                        && self.fb_names.contains(cls)
                        && let Some(const_expr) = self.lookup_fb_const_init(cls, &field)
                    {
                        // Resolve class-level constant access (`Valve.BASE_OFFSET` -> `7`)
                        lhs = Expr::new(const_expr.kind, sp);
                    } else if let ExprKind::Ident(ref alias) = lhs.kind
                        && let Some(target_mod) = self.module_aliases.get(alias)
                        && !matches!(target_mod.as_str(), "time" | "math" | "machine")
                    {
                        // Resolve module-qualified symbol access (`c.MIN_LEVEL`, `config.LOOP_MS`)
                        let name = self
                            .scoped_globals
                            .get(target_mod)
                            .and_then(|names| names.get(&field))
                            .cloned()
                            .unwrap_or(field);
                        lhs = Expr::new(ExprKind::Ident(name), sp);
                    } else {
                        lhs = Expr::new(
                            ExprKind::Field {
                                base: Box::new(lhs),
                                field,
                            },
                            sp,
                        );
                    }
                }
                comparison_end = None;
                continue;
            }
            if matches!(self.peek().kind, TokenKind::LBracket) {
                let _ = self.bump();
                let index = if matches!(self.peek().kind, TokenKind::Colon | TokenKind::RBracket) {
                    None
                } else {
                    Some(self.parse_expr_bp(0, depth.saturating_add(1)))
                };
                if self.eat(&TokenKind::Colon) {
                    if !matches!(self.peek().kind, TokenKind::Colon | TokenKind::RBracket) {
                        let _ = self.parse_expr_bp(0, depth.saturating_add(1));
                    }
                    if self.eat(&TokenKind::Colon)
                        && !matches!(self.peek().kind, TokenKind::RBracket)
                    {
                        let _ = self.parse_expr_bp(0, depth.saturating_add(1));
                    }
                    let end_sp = self.require_token(&TokenKind::RBracket, "`]`");
                    let sp = lhs.span.merge(end_sp);
                    let raw = self
                        .src
                        .get(
                            usize::try_from(sp.start).unwrap_or(0)
                                ..usize::try_from(sp.end).unwrap_or(0),
                        )
                        .unwrap_or("")
                        .to_owned();
                    lhs = Expr::new(
                        ExprKind::Foreign {
                            language: LanguageId::Micropython.as_str().to_owned(),
                            text: raw,
                        },
                        sp,
                    );
                    comparison_end = None;
                    continue;
                }
                let end_sp = self.require_token(&TokenKind::RBracket, "`]`");
                let sp = lhs.span.merge(end_sp);
                lhs =
                    Expr::new(
                        ExprKind::Index {
                            base: Box::new(lhs),
                            index: Box::new(index.unwrap_or_else(|| {
                                Expr::new(ExprKind::Literal(Literal::Int(0)), sp)
                            })),
                        },
                        sp,
                    );
                comparison_end = None;
                continue;
            }
            if matches!(self.peek().kind, TokenKind::LParen) {
                // Single-element `bytearray([expr])` / `bytes([expr])` -> synthetic `__BYTE_SINGLETON(expr)`
                if let ExprKind::Ident(ref cname) = lhs.kind
                    && matches!(cname.as_str(), "bytearray" | "bytes")
                    && matches!(self.peek_n(1).kind, TokenKind::LBracket)
                {
                    let saved = self.pos;
                    let _ = self.bump(); // `(`
                    let _ = self.bump(); // `[`
                    let elem = self.parse_expr_with_depth(depth.saturating_add(1));
                    if self.eat(&TokenKind::RBracket)
                        && matches!(self.peek().kind, TokenKind::RParen)
                    {
                        let end_sp = self.bump().span;
                        let sp = lhs.span.merge(end_sp);
                        lhs = Expr::new(
                            ExprKind::Call {
                                callee: "__BYTE_SINGLETON".to_owned(),
                                args: vec![CallArg {
                                    name: None,
                                    span: elem.span,
                                    value: elem,
                                }],
                            },
                            sp,
                        );
                        comparison_end = None;
                        continue;
                    }
                    self.pos = saved;
                }
                let _ = self.bump();
                let args = self.parse_call_args(depth);
                let end_sp = self.require_token(&TokenKind::RParen, "`)`");
                let sp = lhs.span.merge(end_sp);
                lhs = self.lower_call_expr(lhs, args, sp);
                comparison_end = None;
                continue;
            }

            let is_identity = matches!(&self.peek().kind, TokenKind::Ident(word) if word == "is");
            let is_membership = matches!(self.peek().kind, TokenKind::KwIn)
                || (matches!(self.peek().kind, TokenKind::KwNot)
                    && matches!(self.peek_n(1).kind, TokenKind::KwIn));
            if min_bp <= 30 && (is_identity || is_membership) {
                let negate = if is_identity {
                    let _ = self.bump();
                    self.eat(&TokenKind::KwNot)
                } else {
                    let not = self.eat(&TokenKind::KwNot);
                    let _ = self.bump(); // `in`
                    not
                };
                if is_membership && let Some(test) = self.literal_membership(&lhs, negate) {
                    lhs = test;
                    comparison_end = None;
                    continue;
                }
                let rhs = self.parse_expr_bp(31, depth.saturating_add(1));
                let sp = lhs.span.merge(rhs.span);
                lhs = if is_identity {
                    binary_expr(
                        if negate { BinaryOp::Ne } else { BinaryOp::Eq },
                        lhs,
                        rhs,
                        sp,
                    )
                } else {
                    let raw = self
                        .src
                        .get(
                            usize::try_from(sp.start).unwrap_or(0)
                                ..usize::try_from(sp.end).unwrap_or(0),
                        )
                        .unwrap_or("")
                        .to_owned();
                    Expr::new(
                        ExprKind::Foreign {
                            language: LanguageId::Micropython.as_str().to_owned(),
                            text: raw,
                        },
                        sp,
                    )
                };
                comparison_end = None;
                continue;
            }
            let Some((l_bp, r_bp, op, is_cmp)) = infix_binding_power(&self.peek().kind) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }
            let op_tok = self.bump();
            let rhs = self.parse_expr_bp(r_bp, depth.saturating_add(1));
            let sp = lhs.span.merge(rhs.span);
            let previous_end = comparison_end.take();
            comparison_end = is_cmp.then(|| rhs.clone());
            if is_cmp && let Some(middle) = previous_end {
                if !matches!(middle.kind, ExprKind::Ident(_) | ExprKind::Literal(_)) {
                    self.push_err(
                        ErrorCode::ErrUnsupportedCapability,
                        middle.span,
                        "MicroPython chained comparison requires a single evaluation of this operand",
                    );
                }
                let cmp_span = middle.span.merge(rhs.span);
                let next_cmp = binary_expr(op, middle, rhs, cmp_span);
                lhs = binary_expr(BinaryOp::And, lhs, next_cmp, sp);
            } else if matches!(op_tok.kind, TokenKind::Slash) {
                lhs = binary_expr(op, promote_expr_to_real(lhs), promote_expr_to_real(rhs), sp);
            } else {
                lhs = binary_expr(op, lhs, rhs, sp);
            }
        }

        lhs
    }

    fn parse_text_literals(&mut self, depth: usize) -> Expr {
        let start = self.peek().span;
        let mut parts = Vec::new();
        loop {
            let token = self.peek().clone();
            if let TokenKind::StrLit(value) = token.kind {
                let _ = self.bump();
                parts.push(string_expr(value, token.span));
            } else if let TokenKind::FormattedStr { template, fields } = token.kind {
                let _ = self.bump();
                let mut args = Vec::new();
                for field in fields {
                    let value = self.parse_format_field(field, depth.saturating_add(1));
                    args.push(CallArg {
                        name: None,
                        span: field,
                        value,
                    });
                }
                let formatted = lower_python_str_format(&template, &args, token.span);
                if let Some(value) = formatted {
                    parts.push(value);
                } else {
                    self.push_err(
                        ErrorCode::ErrUnsupportedCapability,
                        token.span,
                        "MicroPython f-string requires a default or right-aligned decimal format",
                    );
                    return string_expr(String::new(), token.span);
                }
            } else {
                break;
            }
        }
        if matches!(self.peek().kind, TokenKind::TemplateStr { .. }) {
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                self.peek().span,
                "cannot concatenate ordinary and template string literals",
            );
        }
        let span = parts.last().map_or(start, |part| start.merge(part.span));
        join_string_parts(parts, span)
    }

    fn parse_format_field(&mut self, span: Span, depth: usize) -> Expr {
        let raw = span.slice(self.src).unwrap_or_default();
        let expression = raw.trim_start();
        let start = span
            .start
            .saturating_add(u32::try_from(raw.len() - expression.len()).unwrap_or(u32::MAX));
        let mut lexed = match lex_micropython(expression.trim_end()) {
            Ok(lexed) => lexed,
            Err(mut diagnostics) => {
                for diagnostic in &mut diagnostics {
                    diagnostic.span = diagnostic.span.map(|span| span.shift(start));
                    diagnostic.board_id = Some(self.ctx.board_id.clone());
                }
                self.diagnostics.extend(diagnostics);
                return string_expr(String::new(), span);
            }
        };
        for token in &mut lexed.tokens {
            token.span = token.span.shift(start);
            if let TokenKind::FormattedStr { fields, .. } = &mut token.kind {
                for field in fields {
                    *field = field.shift(start);
                }
            } else if let TokenKind::TemplateStr { fields, .. } = &mut token.kind {
                for field in fields {
                    field.expression = field.expression.shift(start);
                    for part in &mut field.format_spec {
                        if let TemplateFormatPart::Field(span) = part {
                            *span = span.shift(start);
                        }
                    }
                }
            }
        }
        let saved_tokens = std::mem::replace(&mut self.tokens, lexed.tokens);
        let saved_pos = std::mem::replace(&mut self.pos, 0);
        let value = self.parse_expr_with_depth(depth);
        self.skip_newlines();
        if !self.is_eof() {
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                self.peek().span,
                "unexpected token in MicroPython interpolated string field",
            );
        }
        self.tokens = saved_tokens;
        self.pos = saved_pos;
        value
    }

    fn parse_template_literals(&mut self, depth: usize) -> Expr {
        let mut args: Vec<CallArg> = Vec::new();
        let mut span = self.peek().span;
        while let TokenKind::TemplateStr { strings, fields } = self.peek().kind.clone() {
            let token_span = self.bump().span;
            span = span.merge(token_span);
            let mut strings = strings.into_iter();
            if let Some(first) = strings.next() {
                if let Some(last) = args.last_mut()
                    && let ExprKind::Literal(Literal::String(text)) = &mut last.value.kind
                {
                    text.push_str(&first);
                } else {
                    args.push(positional_arg(string_expr(first, token_span)));
                }
            }
            for (field, text) in fields.into_iter().zip(strings) {
                let source = field
                    .expression
                    .slice(self.src)
                    .unwrap_or_default()
                    .trim_end()
                    .to_owned();
                let value = if source.trim_start() == "None" {
                    call_expr("TEMPLATE_NONE", [], field.expression)
                } else {
                    self.parse_format_field(field.expression, depth.saturating_add(1))
                };
                let mut spec = Vec::new();
                for part in field.format_spec {
                    spec.push(match part {
                        TemplateFormatPart::Text(text) => string_expr(text, token_span),
                        TemplateFormatPart::Field(span) => {
                            let value = self.parse_format_field(span, depth.saturating_add(1));
                            format_default(&positional_arg(value), span)
                        }
                    });
                }
                let interpolation = Expr::new(
                    ExprKind::Call {
                        callee: "TEMPLATE_INTERPOLATION".to_owned(),
                        args: vec![
                            positional_arg(value),
                            positional_arg(string_expr(source, field.expression)),
                            positional_arg(string_expr(
                                field.conversion.map_or_else(String::new, |c| c.to_string()),
                                token_span,
                            )),
                            positional_arg(join_string_parts(spec, token_span)),
                        ],
                    },
                    token_span,
                );
                args.push(positional_arg(interpolation));
                args.push(positional_arg(string_expr(text, token_span)));
            }
        }
        if matches!(
            self.peek().kind,
            TokenKind::StrLit(_) | TokenKind::FormattedStr { .. }
        ) {
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                self.peek().span,
                "cannot concatenate template and ordinary string literals",
            );
        }
        Expr::new(
            ExprKind::Call {
                callee: "TEMPLATE".to_owned(),
                args,
            },
            span,
        )
    }

    fn parse_prefix(&mut self, depth: usize) -> Expr {
        let tok = self.peek().clone();
        if let TokenKind::IntLit(v) = tok.kind {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Int(v)), tok.span)
        } else if let TokenKind::FloatLit(v) = tok.kind {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Float(v)), tok.span)
        } else if matches!(tok.kind, TokenKind::TemplateStr { .. }) {
            self.parse_template_literals(depth)
        } else if matches!(
            tok.kind,
            TokenKind::StrLit(_) | TokenKind::FormattedStr { .. }
        ) {
            self.parse_text_literals(depth)
        } else if matches!(tok.kind, TokenKind::KwTrue) {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Bool(true)), tok.span)
        } else if matches!(tok.kind, TokenKind::KwFalse) {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Bool(false)), tok.span)
        } else if matches!(tok.kind, TokenKind::KwNone) {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Int(0)), tok.span)
        } else if let TokenKind::Ident(name) = tok.kind {
            let _ = self.bump();
            let mapped = if name == "self" && self.in_method_owner.is_some() {
                "THIS".to_owned()
            } else if let Some(orig) = self.symbol_aliases.get(&name) {
                orig.clone()
            } else {
                name
            };
            Expr::new(ExprKind::Ident(mapped), tok.span)
        } else if matches!(tok.kind, TokenKind::Minus) {
            let _ = self.bump();
            let operand = self.parse_expr_bp(90, depth.saturating_add(1));
            let sp = tok.span.merge(operand.span);
            Expr::new(
                ExprKind::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                },
                sp,
            )
        } else if matches!(tok.kind, TokenKind::Plus) {
            let _ = self.bump();
            self.parse_expr_bp(90, depth.saturating_add(1))
        } else if matches!(tok.kind, TokenKind::Tilde) {
            let _ = self.bump();
            let operand = self.parse_expr_bp(90, depth.saturating_add(1));
            let sp = tok.span.merge(operand.span);
            Expr::new(
                ExprKind::Unary {
                    op: UnaryOp::BitNot,
                    operand: Box::new(operand),
                },
                sp,
            )
        } else if matches!(tok.kind, TokenKind::KwNot) {
            let _ = self.bump();
            let operand = self.parse_expr_bp(25, depth.saturating_add(1));
            let sp = tok.span.merge(operand.span);
            Expr::new(
                ExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                },
                sp,
            )
        } else if matches!(tok.kind, TokenKind::LParen) {
            let _ = self.bump();
            if matches!(self.peek().kind, TokenKind::RParen) {
                let span = tok.span.merge(self.bump().span);
                return Expr::new(
                    ExprKind::Foreign {
                        language: LanguageId::Micropython.as_str().to_owned(),
                        text: "()".to_owned(),
                    },
                    span,
                );
            }
            let mut inner = self.parse_expr_with_depth(depth.saturating_add(1));
            if self.eat(&TokenKind::Comma) {
                while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                    let _ = self.parse_expr_bp(0, depth.saturating_add(1));
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let end_sp = self.require_token(&TokenKind::RParen, "`)`");
                let sp = tok.span.merge(end_sp);
                let raw = self
                    .src
                    .get(
                        usize::try_from(sp.start).unwrap_or(0)
                            ..usize::try_from(sp.end).unwrap_or(0),
                    )
                    .unwrap_or("()")
                    .to_owned();
                return Expr::new(
                    ExprKind::Foreign {
                        language: LanguageId::Micropython.as_str().to_owned(),
                        text: raw,
                    },
                    sp,
                );
            }
            let end = self.require_token(&TokenKind::RParen, "`)`");
            // Include grouping in a surrounding verbatim expression, e.g.
            // (n + 1) in choices. Omitting the opening delimiter corrupts it.
            inner.span = tok.span.merge(end);
            inner
        } else if matches!(tok.kind, TokenKind::LBrace) {
            let _ = self.bump();
            let mut depth_b = 1usize;
            while !self.is_eof() && depth_b > 0 {
                if matches!(self.peek().kind, TokenKind::LBrace) {
                    let _ = self.bump();
                    depth_b = depth_b.saturating_add(1);
                } else if matches!(self.peek().kind, TokenKind::RBrace) {
                    depth_b = depth_b.saturating_sub(1);
                    if depth_b > 0 {
                        let _ = self.bump();
                    }
                } else {
                    let _ = self.bump();
                }
            }
            let end_sp = self.require_token(&TokenKind::RBrace, "`}`");
            let sp = tok.span.merge(end_sp);
            let raw = self
                .src
                .get(usize::try_from(sp.start).unwrap_or(0)..usize::try_from(sp.end).unwrap_or(0))
                .unwrap_or("{}")
                .to_owned();
            Expr::new(
                ExprKind::Foreign {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    text: raw,
                },
                sp,
            )
        } else if matches!(tok.kind, TokenKind::LBracket) {
            let _ = self.bump();
            let mut depth_b = 1usize;
            while !self.is_eof() && depth_b > 0 {
                if matches!(self.peek().kind, TokenKind::LBracket) {
                    let _ = self.bump();
                    depth_b = depth_b.saturating_add(1);
                } else if matches!(self.peek().kind, TokenKind::RBracket) {
                    depth_b = depth_b.saturating_sub(1);
                    if depth_b > 0 {
                        let _ = self.bump();
                    }
                } else {
                    let _ = self.bump();
                }
            }
            let end_sp = self.require_token(&TokenKind::RBracket, "`]`");
            let sp = tok.span.merge(end_sp);
            let raw = self
                .src
                .get(usize::try_from(sp.start).unwrap_or(0)..usize::try_from(sp.end).unwrap_or(0))
                .unwrap_or("[]")
                .to_owned();
            Expr::new(
                ExprKind::Foreign {
                    language: LanguageId::Micropython.as_str().to_owned(),
                    text: raw,
                },
                sp,
            )
        } else {
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                tok.span,
                format!(
                    "unexpected token `{:?}` in MicroPython expression",
                    tok.kind
                ),
            );
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Int(0)), tok.span)
        }
    }

    fn parse_call_args(&mut self, depth: usize) -> Vec<CallArg> {
        let mut args = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
            let name = if matches!(self.peek().kind, TokenKind::Ident(_))
                && matches!(self.peek_n(1).kind, TokenKind::Assign)
            {
                let (k, _) = self.expect_ident("argument name");
                let _ = self.bump();
                Some(k)
            } else {
                None
            };
            let value = self.parse_expr_with_depth(depth.saturating_add(1));
            let sp = value.span;
            args.push(CallArg {
                name,
                value,
                span: sp,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        args
    }

    fn lower_call_expr(&mut self, callee_expr: Expr, mut args: Vec<CallArg>, span: Span) -> Expr {
        let ExprKind::Ident(callee) = callee_expr.kind else {
            return Expr::new(
                ExprKind::Call {
                    callee: "_call".to_owned(),
                    args,
                },
                span,
            );
        };
        if self.module_aliases.contains_key("string.templatelib") {
            match callee.as_str() {
                "Template" => {
                    if args.is_empty() {
                        args.push(positional_arg(string_expr(String::new(), span)));
                    }
                    return Expr::new(
                        ExprKind::Call {
                            callee: "TEMPLATE".to_owned(),
                            args,
                        },
                        span,
                    );
                }
                "Interpolation" if args.len() == 4 => {
                    if let Some(value) = args.first_mut()
                        && value.value.span.slice(self.src) == Some("None")
                    {
                        value.value = call_expr("TEMPLATE_NONE", [], value.value.span);
                    }
                    if let Some(conversion) = args.get_mut(2)
                        && conversion.value.span.slice(self.src) == Some("None")
                    {
                        conversion.value = string_expr(String::new(), conversion.value.span);
                    }
                    return Expr::new(
                        ExprKind::Call {
                            callee: "TEMPLATE_INTERPOLATION".to_owned(),
                            args,
                        },
                        span,
                    );
                }
                _ => {}
            }
        }
        if self.arithmetic_helpers.contains(&callee)
            && let [left, right] = args.as_slice()
            && left.name.is_none()
            && right.name.is_none()
        {
            if callee == crate::arithmetic::TIME_DIFF {
                self.imports.insert("std.mpy.*".to_owned());
                let operands = [left.value.clone(), right.value.clone()].map(|value| {
                    if matches!(&value.kind, ExprKind::Call { callee, .. } if callee == "TO_DINT") {
                        wrap_to_udint(value)
                    } else {
                        value
                    }
                });
                return call_expr("TIME_DIFF", operands, span);
            }
            let op = if callee == crate::arithmetic::TRUNC_DIV {
                BinaryOp::Div
            } else {
                BinaryOp::Mod
            };
            return Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left.value.clone()),
                    right: Box::new(right.value.clone()),
                },
                span,
            );
        }
        if let Some(pou) = self.pous.iter().find(|pou| pou.name == callee) {
            for (index, arg) in args.iter_mut().enumerate() {
                let param = if let Some(name) = &arg.name {
                    pou.params.iter().find(|param| param.name == *name)
                } else {
                    pou.params.get(index)
                };
                if param.is_some_and(|param| param.ty == TypeRef::scalar(ScalarType::Bool))
                    && let ExprKind::Literal(Literal::Int(value)) = arg.value.kind
                {
                    arg.value.kind = ExprKind::Literal(Literal::Bool(value != 0));
                }
            }
        }
        match callee.as_str() {
            "const" if args.len() == 1 => {
                if let Some(first) = args.into_iter().next() {
                    Expr::new(first.value.kind, span)
                } else {
                    Expr::new(ExprKind::Literal(Literal::Int(0)), span)
                }
            }
            "print" => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "Serial.println".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "sleep" if args.len() == 1 => {
                self.imports.insert("std.mpy.*".to_owned());
                let ms_arg = scale_seconds_arg_to_ms(args, span);
                Expr::new(
                    ExprKind::Call {
                        callee: "WAIT_TIME".to_owned(),
                        args: vec![ms_arg],
                    },
                    span,
                )
            }
            "sleep_ms" => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "WAIT_TIME".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "sleep_us" => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "WAIT_TIME_US".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "ticks_ms" if args.is_empty() => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "MILLIS".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "ticks_us" if args.is_empty() => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "MICROS".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "ticks_diff" | "ticks_add" if args.len() == 2 => {
                self.imports.insert("std.mpy.*".to_owned());
                lower_tick_operation(&callee, args, span)
            }
            "abs" => Expr::new(
                ExprKind::Call {
                    callee: "ABS".to_owned(),
                    args,
                },
                span,
            ),
            "min" => Expr::new(
                ExprKind::Call {
                    callee: "MIN".to_owned(),
                    args,
                },
                span,
            ),
            "max" => Expr::new(
                ExprKind::Call {
                    callee: "MAX".to_owned(),
                    args,
                },
                span,
            ),
            "int" if args.len() == 1 => Expr::new(
                ExprKind::Call {
                    callee: "TO_DINT".to_owned(),
                    args,
                },
                span,
            ),
            "float" if args.len() == 1 => Expr::new(
                ExprKind::Call {
                    callee: "DINT_TO_REAL".to_owned(),
                    args,
                },
                span,
            ),
            "bool" if args.len() == 1 => Expr::new(
                ExprKind::Call {
                    callee: "TO_BOOL".to_owned(),
                    args,
                },
                span,
            ),
            "time_pulse_us" if args.len() == 3 => {
                self.imports.insert("std.mpy.*".to_owned());
                let mut it = args.into_iter();
                let pin_a = it.next().map_or_else(
                    || Expr::new(ExprKind::Literal(Literal::Int(0)), span),
                    |a| unwrap_pin_ctor_expr(a.value),
                );
                let lvl_a = it.next().map_or_else(
                    || Expr::new(ExprKind::Literal(Literal::Bool(true)), span),
                    |a| simplify_pin_bool_arg(a.value),
                );
                let to_a = it.next().map_or_else(
                    || Expr::new(ExprKind::Literal(Literal::Int(30_000)), span),
                    |a| a.value,
                );
                Expr::new(
                    ExprKind::Call {
                        callee: "PULSE_IN_US".to_owned(),
                        args: vec![
                            CallArg {
                                name: None,
                                span: pin_a.span,
                                value: pin_a,
                            },
                            CallArg {
                                name: None,
                                span: lvl_a.span,
                                value: lvl_a,
                            },
                            CallArg {
                                name: None,
                                span: to_a.span,
                                value: to_a,
                            },
                        ],
                    },
                    span,
                )
            }
            "I2C" if !args.is_empty() => {
                self.imports.insert("std.mpy.*".to_owned());
                let (bus_e, sda_e, scl_e, freq_e) = extract_i2c_ctor_args(args, span);
                Expr::new(
                    ExprKind::Call {
                        callee: "I2C_INIT".to_owned(),
                        args: vec![
                            CallArg {
                                name: None,
                                span: bus_e.span,
                                value: bus_e,
                            },
                            CallArg {
                                name: None,
                                span: sda_e.span,
                                value: sda_e,
                            },
                            CallArg {
                                name: None,
                                span: scl_e.span,
                                value: scl_e,
                            },
                            CallArg {
                                name: None,
                                span: freq_e.span,
                                value: freq_e,
                            },
                        ],
                    },
                    span,
                )
            }
            "i2c_write_byte" | "I2C_WRITE_BYTE" => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "I2C_WRITE_BYTE".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "len" | "str_len" | "STR_LEN" if args.len() == 1 => Expr::new(
                ExprKind::Call {
                    callee: "STR_LEN".to_owned(),
                    args,
                },
                span,
            ),
            "ord" | "str_ord" | "STR_ORD" if args.len() == 1 => Expr::new(
                ExprKind::Call {
                    callee: "STR_ORD".to_owned(),
                    args,
                },
                span,
            ),
            "str_char_at" | "STR_CHAR_AT" if args.len() == 2 => Expr::new(
                ExprKind::Call {
                    callee: "STR_CHAR_AT".to_owned(),
                    args,
                },
                span,
            ),
            "str_concat" | "STR_CONCAT" if args.len() == 2 => Expr::new(
                ExprKind::Call {
                    callee: "STR_CONCAT".to_owned(),
                    args,
                },
                span,
            ),
            "int_to_str_pad" | "INT_TO_STR_PAD" if args.len() == 2 => Expr::new(
                ExprKind::Call {
                    callee: "INT_TO_STR_PAD".to_owned(),
                    args,
                },
                span,
            ),
            "PIN_CONFIG" | "PWM_SET_FREQ" | "PWM_WRITE_U16" | "ADC_READ_U16" | "PULSE_IN_US"
            | "I2C_INIT" | "IRQ_ATTACH" | "DIGITAL_READ" | "DIGITAL_WRITE" => {
                self.imports.insert("std.mpy.*".to_owned());
                Expr::new(ExprKind::Call { callee, args }, span)
            }
            _ => Expr::new(ExprKind::Call { callee, args }, span),
        }
    }

    fn lower_method_call_expr(
        &mut self,
        receiver: Expr,
        method: String,
        args: Vec<CallArg>,
        span: Span,
    ) -> Expr {
        // `super().method(args)` inside an FB method -> `SUPER.method(args)` (`__init__` -> `init`)
        if self.in_method_owner.is_some()
            && matches!(&receiver.kind, ExprKind::Call { callee, args: sargs } if callee == "super" && sargs.is_empty())
        {
            let mapped = if method == "__init__" {
                "init".to_owned()
            } else {
                method
            };
            return Expr::new(
                ExprKind::MethodCall {
                    receiver: Box::new(Expr::new(
                        ExprKind::Ident("SUPER".to_owned()),
                        receiver.span,
                    )),
                    method: mapped,
                    args,
                },
                span,
            );
        }

        // Explicit base-class dispatch `BaseClass.method(self, args...)` -> `SUPER.method(args...)`
        if self.in_method_owner.is_some()
            && let ExprKind::Ident(ref cls) = receiver.kind
            && self.fb_names.contains(cls)
            && args
                .first()
                .is_some_and(|a| matches!(&a.value.kind, ExprKind::Ident(n) if n == "THIS"))
        {
            let mapped = if method == "__init__" {
                "init".to_owned()
            } else {
                method
            };
            let rest: Vec<CallArg> = args.into_iter().skip(1).collect();
            return Expr::new(
                ExprKind::MethodCall {
                    receiver: Box::new(Expr::new(
                        ExprKind::Ident("SUPER".to_owned()),
                        receiver.span,
                    )),
                    method: mapped,
                    args: rest,
                },
                span,
            );
        }

        // Resolve module aliases (`import utime`, `import time as t`, `import math as m`, `import board`)
        let resolved_mod = if let ExprKind::Ident(ref rname) = receiver.kind {
            self.module_aliases
                .get(rname)
                .map(String::as_str)
                .or(Some(rname.as_str()))
        } else {
            None
        };

        // `time.*` and MicroPython `utime.*` calls
        if matches!(resolved_mod, Some("time" | "utime")) {
            self.imports.insert("std.mpy.*".to_owned());
            if method == "sleep" && args.len() == 1 {
                let ms_arg = scale_seconds_arg_to_ms(args, span);
                return Expr::new(
                    ExprKind::Call {
                        callee: "WAIT_TIME".to_owned(),
                        args: vec![ms_arg],
                    },
                    span,
                );
            }
            if matches!(method.as_str(), "ticks_diff" | "ticks_add") && args.len() == 2 {
                return lower_tick_operation(&method, args, span);
            }
            let mapped = match method.as_str() {
                "sleep_ms" => Some("WAIT_TIME"),
                "sleep_us" => Some("WAIT_TIME_US"),
                "ticks_ms" => Some("MILLIS"),
                "ticks_us" => Some("MICROS"),
                _ => None,
            };
            if let Some(callee) = mapped {
                return Expr::new(
                    ExprKind::Call {
                        callee: callee.to_owned(),
                        args,
                    },
                    span,
                );
            }
        }

        // `math.*` calls
        if matches!(resolved_mod, Some("math")) {
            let mapped = match method.as_str() {
                "sin" => Some("SIN"),
                "cos" => Some("COS"),
                "tan" => Some("TAN"),
                "sqrt" => Some("SQRT"),
                "exp" => Some("EXP"),
                "log" => Some("LN"),
                "fabs" => Some("ABS"),
                "floor" => Some("FLOOR"),
                "ceil" => Some("CEIL"),
                _ => None,
            };
            if let Some(callee) = mapped {
                return Expr::new(
                    ExprKind::Call {
                        callee: callee.to_owned(),
                        args,
                    },
                    span,
                );
            }
        }

        // Local project module function calls (`mod_alias.helper(x)`)
        if let ExprKind::Ident(ref rname) = receiver.kind
            && let Some(target_mod) = self.module_aliases.get(rname)
            && !matches!(target_mod.as_str(), "time" | "math" | "machine")
        {
            return self.lower_call_expr(Expr::new(ExprKind::Ident(method), span), args, span);
        }

        // Hardware Pin/ADC read calls (`btn.value()`, `pot.read_u16()`, `pot.read()`)
        if let ExprKind::Ident(ref label) = receiver.kind
            && let Some(&hw_kind) = self.hw_by_label.get(label)
        {
            match (hw_kind, method.as_str()) {
                (
                    HardwareKind::DigitalIn
                    | HardwareKind::DigitalOut
                    | HardwareKind::DigitalBidirectional,
                    "value",
                ) if args.is_empty() => {
                    return Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_READ".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: receiver,
                                span,
                            }],
                        },
                        span,
                    );
                }
                (HardwareKind::AnalogIn, "read_u16") if args.is_empty() => {
                    let codec_id = default_mpy_adc_u16_codec_id(self.ctx);
                    if codec_id != "mpy_adc_u16" {
                        return call_expr("ADC_READ_U16", [receiver], span);
                    }

                    return Expr::new(
                        ExprKind::Call {
                            callee: "ANALOG_TO_CODE".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    value: receiver,
                                    span,
                                },
                                CallArg {
                                    name: None,
                                    value: Expr::new(
                                        ExprKind::Literal(Literal::String(codec_id)),
                                        span,
                                    ),
                                    span,
                                },
                            ],
                        },
                        span,
                    );
                }
                (HardwareKind::AnalogIn, "read") if args.is_empty() => {
                    let codec_id = default_raw_adc_codec_id(self.ctx);
                    return Expr::new(
                        ExprKind::Call {
                            callee: "ANALOG_TO_CODE".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    value: receiver,
                                    span,
                                },
                                CallArg {
                                    name: None,
                                    value: Expr::new(
                                        ExprKind::Literal(Literal::String(codec_id)),
                                        span,
                                    ),
                                    span,
                                },
                            ],
                        },
                        span,
                    );
                }
                _ => {}
            }
        }

        // Phase 3: Dynamic hardware handle methods on `self.<field>`, inline `Pin(...)`/`PWM(...)`/`ADC(...)`,
        // or local hardware handles (`self._pwm.freq(50)`, `self._pwm.duty_u16(...)`, `self._led.value(...)`,
        // `self._adc.read_u16()`, `self._pin.irq(...)`, `self.i2c.writeto(addr, bytearray([b]))`).
        if let Some((handle_kind, pin_or_bus_expr)) = self.resolve_dynamic_hw_receiver(&receiver) {
            match (handle_kind, method.as_str()) {
                (MpyHandleKind::Pin, "init")
                    if (1..=2).contains(&args.len())
                        && args.iter().all(|arg| arg.name.is_none())
                        && let Some(mode) = args
                            .first()
                            .and_then(|arg| parse_mpy_pin_mode_expr(&arg.value))
                        && let Some(pull) = args
                            .get(1)
                            .map_or(Some(0), |arg| parse_mpy_pin_pull_expr(&arg.value)) =>
                {
                    self.imports.insert("std.mpy.*".to_owned());
                    return call_expr(
                        "PIN_CONFIG",
                        [
                            pin_or_bus_expr,
                            Expr::new(ExprKind::Literal(Literal::Int(mode)), span),
                            Expr::new(ExprKind::Literal(Literal::Int(pull)), span),
                        ],
                        span,
                    );
                }
                (MpyHandleKind::Pin, "value") if args.is_empty() => {
                    self.imports.insert("std.mpy.*".to_owned());
                    return Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_READ".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                span: pin_or_bus_expr.span,
                                value: pin_or_bus_expr,
                            }],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pin, "value") if args.len() == 1 => {
                    self.imports.insert("std.mpy.*".to_owned());
                    let val_expr = args.into_iter().next().map_or_else(
                        || Expr::new(ExprKind::Literal(Literal::Bool(false)), span),
                        |a| simplify_pin_bool_arg(a.value),
                    );
                    return Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_WRITE".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span: val_expr.span,
                                    value: val_expr,
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pin, "on") if args.is_empty() => {
                    self.imports.insert("std.mpy.*".to_owned());
                    return Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_WRITE".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span,
                                    value: Expr::new(ExprKind::Literal(Literal::Bool(true)), span),
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pin, "off") if args.is_empty() => {
                    self.imports.insert("std.mpy.*".to_owned());
                    return Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_WRITE".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span,
                                    value: Expr::new(ExprKind::Literal(Literal::Bool(false)), span),
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pin, "toggle") if args.is_empty() => {
                    self.imports.insert("std.mpy.*".to_owned());
                    let read_call = Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_READ".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                span: pin_or_bus_expr.span,
                                value: pin_or_bus_expr.clone(),
                            }],
                        },
                        span,
                    );
                    let inverted = Expr::new(
                        ExprKind::Unary {
                            op: UnaryOp::Not,
                            operand: Box::new(read_call),
                        },
                        span,
                    );
                    return Expr::new(
                        ExprKind::Call {
                            callee: "DIGITAL_WRITE".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span,
                                    value: inverted,
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pin, "irq") => {
                    self.imports.insert("std.mpy.*".to_owned());
                    let (edge_expr, handler_name) = extract_dynamic_irq_args(&args, span);
                    return Expr::new(
                        ExprKind::Call {
                            callee: "IRQ_ATTACH".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span: edge_expr.span,
                                    value: edge_expr,
                                },
                                CallArg {
                                    name: None,
                                    span,
                                    value: Expr::new(
                                        ExprKind::Literal(Literal::String(handler_name)),
                                        span,
                                    ),
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pwm, "freq") if args.len() == 1 => {
                    self.imports.insert("std.mpy.*".to_owned());
                    let freq_expr = args.into_iter().next().map_or_else(
                        || Expr::new(ExprKind::Literal(Literal::Int(50)), span),
                        |a| a.value,
                    );
                    return Expr::new(
                        ExprKind::Call {
                            callee: "PWM_SET_FREQ".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span: freq_expr.span,
                                    value: freq_expr,
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Pwm, "duty_u16") if args.len() == 1 => {
                    self.imports.insert("std.mpy.*".to_owned());
                    let duty_expr = args.into_iter().next().map_or_else(
                        || Expr::new(ExprKind::Literal(Literal::Int(0)), span),
                        |a| a.value,
                    );
                    return Expr::new(
                        ExprKind::Call {
                            callee: "PWM_WRITE_U16".to_owned(),
                            args: vec![
                                CallArg {
                                    name: None,
                                    span: pin_or_bus_expr.span,
                                    value: pin_or_bus_expr,
                                },
                                CallArg {
                                    name: None,
                                    span: duty_expr.span,
                                    value: duty_expr,
                                },
                            ],
                        },
                        span,
                    );
                }
                (MpyHandleKind::Adc, "read_u16") if args.is_empty() => {
                    self.imports.insert("std.mpy.*".to_owned());
                    return Expr::new(
                        ExprKind::Call {
                            callee: "ADC_READ_U16".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                span: pin_or_bus_expr.span,
                                value: pin_or_bus_expr,
                            }],
                        },
                        span,
                    );
                }
                _ => {}
            }
        }

        // `bus.writeto(addr, bytearray([b]))` / `bus.writeto(addr, bytes([b]))` -> `I2C_WRITE_BYTE(bus, addr, b)`
        if method == "writeto"
            && args.len() == 2
            && let Some(data_arg) = args.get(1)
            && let ExprKind::Call {
                callee: ref bc,
                args: ref bargs,
            } = data_arg.value.kind
            && bc == "__BYTE_SINGLETON"
            && let Some(byte_arg) = bargs.first()
        {
            self.imports.insert("std.mpy.*".to_owned());
            let addr_expr = args.first().map_or_else(
                || Expr::new(ExprKind::Literal(Literal::Int(0)), span),
                |a| a.value.clone(),
            );
            let byte_expr = byte_arg.value.clone();
            return Expr::new(
                ExprKind::Call {
                    callee: "I2C_WRITE_BYTE".to_owned(),
                    args: vec![
                        CallArg {
                            name: None,
                            span: receiver.span,
                            value: receiver,
                        },
                        CallArg {
                            name: None,
                            span: addr_expr.span,
                            value: addr_expr,
                        },
                        CallArg {
                            name: None,
                            span: byte_expr.span,
                            value: byte_expr,
                        },
                    ],
                },
                span,
            );
        }

        // Deterministic Python string `.format(...)` lowering:
        // `"Pret: {:>3}cm".format(sp)` -> `STR_CONCAT(STR_CONCAT("Pret: ", INT_TO_STR_PAD(sp, 3)), "cm")`
        if method == "format"
            && let ExprKind::Literal(Literal::String(ref template)) = receiver.kind
            && let Some(lowered) = lower_python_str_format(template, &args, span)
        {
            return lowered;
        }

        Expr::new(
            ExprKind::MethodCall {
                receiver: Box::new(receiver),
                method,
                args,
            },
            span,
        )
    }

    fn parse_type_annotation_with_final(&mut self) -> (TypeRef, bool) {
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Final")
            && matches!(self.peek_n(1).kind, TokenKind::LBracket)
        {
            let _ = self.bump();
            let _ = self.bump();
            let inner = self.parse_type_annotation();
            let _ = self.require_token(&TokenKind::RBracket, "`]`");
            return (inner, true);
        }
        (self.parse_type_annotation(), false)
    }

    fn parse_type_annotation(&mut self) -> TypeRef {
        if self.eat(&TokenKind::KwNone) {
            return TypeRef::Void;
        }
        // A string annotation preserves the ASL width without requiring a Python type alias.
        if let TokenKind::StrLit(name) = &self.peek().kind {
            let scalar = match name.as_str() {
                "int8" => Some(ScalarType::Sint),
                "int16" => Some(ScalarType::Int),
                "int64" => Some(ScalarType::Lint),
                "uint8" => Some(ScalarType::Usint),
                "uint16" => Some(ScalarType::Uint),
                "uint32" => Some(ScalarType::Udint),
                "uint64" => Some(ScalarType::Ulint),
                "float64" => Some(ScalarType::Lreal),
                "TIME" => Some(ScalarType::Time),
                "BYTE" => Some(ScalarType::Byte),
                "WORD" => Some(ScalarType::Word),
                "DWORD" => Some(ScalarType::Dword),
                "LWORD" => Some(ScalarType::Lword),
                _ => None,
            };
            if let Some(scalar) = scalar {
                let _ = self.bump();
                return TypeRef::scalar(scalar);
            }
        }
        let (name, span) = self.expect_ident("type annotation");
        match name.as_str() {
            "bool" => TypeRef::scalar(ScalarType::Bool),
            "int" => TypeRef::scalar(MPY_INT),
            "int8" => TypeRef::scalar(ScalarType::Sint),
            "int16" => TypeRef::scalar(ScalarType::Int),
            "int32" => TypeRef::scalar(ScalarType::Dint),
            "int64" => TypeRef::scalar(ScalarType::Lint),
            "uint8" => TypeRef::scalar(ScalarType::Usint),
            "uint16" => TypeRef::scalar(ScalarType::Uint),
            "uint32" => TypeRef::scalar(ScalarType::Udint),
            "uint64" => TypeRef::scalar(ScalarType::Ulint),
            "float" => TypeRef::scalar(ScalarType::Real),
            "float64" => TypeRef::scalar(ScalarType::Lreal),
            "str" => TypeRef::scalar(ScalarType::String { max_len: 128 }),
            "Template" if self.module_aliases.contains_key("string.templatelib") => {
                TypeRef::scalar(ScalarType::Template)
            }
            "list" => {
                if self.eat(&TokenKind::LBracket) {
                    let elem = self.parse_type_annotation();
                    let len = if self.eat(&TokenKind::Comma) {
                        if let TokenKind::IntLit(n) = self.peek().kind {
                            let _ = self.bump();
                            u32::try_from(n.max(0)).unwrap_or(0)
                        } else {
                            0
                        }
                    } else {
                        0
                    };
                    let _ = self.require_token(&TokenKind::RBracket, "`]`");
                    TypeRef::Array {
                        elem: Box::new(elem),
                        len,
                    }
                } else {
                    TypeRef::Array {
                        elem: Box::new(TypeRef::scalar(MPY_INT)),
                        len: 0,
                    }
                }
            }
            "" => {
                let _ = span;
                TypeRef::scalar(MPY_INT)
            }
            other => {
                if self.fb_names.contains(other) {
                    TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: other.to_owned(),
                        },
                    }
                } else if let Some(fb_kind) = standard_fb_kind(other) {
                    TypeRef::Fb { fb_kind }
                } else {
                    TypeRef::Named {
                        name: other.to_owned(),
                    }
                }
            }
        }
    }

    /// Parses a declaration initializer, cleanly recognizing fixed-size list literals
    /// (`[0, 0, 0, 0]`) and zero-argument FB/Struct constructors (`Motor()`, `Point()`).
    fn parse_decl_initializer(&mut self, declared_ty: TypeRef) -> (TypeRef, Option<Expr>) {
        if let TypeRef::Array { ref elem, len } = declared_ty
            && matches!(self.peek().kind, TokenKind::LBracket)
            && !self.is_list_comprehension_ahead()
        {
            let elems = self.parse_plain_list_elements();
            let resolved_len = if len == 0 {
                u32::try_from(elems.len()).unwrap_or(0)
            } else {
                len
            };
            return (
                TypeRef::Array {
                    elem: elem.clone(),
                    len: resolved_len,
                },
                None,
            );
        }
        let mut expr = self.parse_expr();
        if matches!(
            declared_ty,
            TypeRef::Scalar {
                ty: ScalarType::String { .. }
            }
        ) {
            let env = self.build_pou_type_env(&[], &[], &BTreeMap::new(), &[]);
            coerce_mixed_numeric_expr(&mut expr, &env, MPY_INT);
        }
        if matches!(
            declared_ty,
            TypeRef::Scalar {
                ty: ScalarType::Time
            }
        ) {
            contextualize_time_literal(&mut expr);
        }
        if let TypeRef::Fb { fb_kind } = &declared_ty
            && !matches!(fb_kind, FbKind::User { .. })
        {
            let ctor = matches!(&expr.kind, ExprKind::Call { callee, args }
                if standard_fb_kind(callee).as_ref() == Some(fb_kind)
                    && (args.is_empty() || (matches!(fb_kind, FbKind::Ton | FbKind::Tof | FbKind::Tp)
                        && matches!(args.as_slice(), [CallArg { name: None, value: Expr { kind: ExprKind::Literal(Literal::Int(_)), .. }, .. }]))));
            if ctor || matches!(expr.kind, ExprKind::Literal(Literal::Int(0))) {
                return (declared_ty, None);
            }
        }
        if self.is_zero_arg_type_ctor(&expr) {
            return (declared_ty, None);
        }
        (declared_ty, Some(expr))
    }

    fn is_zero_arg_type_ctor(&self, expr: &Expr) -> bool {
        matches!(
            &expr.kind,
            ExprKind::Call { callee, args }
                if args.is_empty()
                    && (self.fb_names.contains(callee) || self.struct_names.contains(callee))
        )
    }

    fn expr_is_pure_asl_init(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Literal(_) => true,
            ExprKind::Ident(name) => {
                self.data.iter().any(|d| d.name == *name) || self.hw_by_label.contains_key(name)
            }
            ExprKind::Unary { operand, .. } => self.expr_is_pure_asl_init(operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr_is_pure_asl_init(left) && self.expr_is_pure_asl_init(right)
            }
            ExprKind::Call { callee, args } => {
                self.is_zero_arg_type_ctor(expr)
                    || (matches!(
                        callee.as_str(),
                        "STR_CONCAT"
                            | "INT_TO_STR_PAD"
                            | "SEL"
                            | "TEMPLATE"
                            | "TEMPLATE_INTERPOLATION"
                            | "TEMPLATE_NONE"
                    ) && args
                        .iter()
                        .all(|arg| self.expr_is_pure_asl_init(&arg.value)))
            }
            ExprKind::Index { .. }
            | ExprKind::Field { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::Foreign { .. } => false,
        }
    }

    fn is_list_comprehension_ahead(&self) -> bool {
        let mut idx = self.pos;
        let mut depth = 0usize;
        while let Some(tok) = self.tokens.get(idx) {
            if matches!(tok.kind, TokenKind::LBracket) {
                depth = depth.saturating_add(1);
            } else if matches!(tok.kind, TokenKind::RBracket) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return false;
                }
            } else if matches!(tok.kind, TokenKind::KwFor) && depth == 1 {
                return true;
            } else if matches!(tok.kind, TokenKind::Eof) {
                return false;
            }
            idx = idx.saturating_add(1);
        }
        false
    }

    fn parse_plain_list_elements(&mut self) -> Vec<Expr> {
        let _ = self.require_token(&TokenKind::LBracket, "`[`");
        let mut elems = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBracket) {
            elems.push(self.parse_expr());
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let _ = self.require_token(&TokenKind::RBracket, "`]`");
        elems
    }

    fn lookup_method_return_type(&self, owner: &str, method: &str) -> Option<TypeRef> {
        let mut visited = BTreeSet::new();
        let mut cur = Some(owner.to_owned());
        while let Some(name) = cur {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(ty) = self.method_returns.get(&(name.clone(), method.to_owned())) {
                return Some(ty.clone());
            }
            cur = self.fb_extends.get(&name).cloned();
        }
        None
    }

    fn lookup_field_type(&self, owner: &str, field: &str) -> Option<TypeRef> {
        let mut visited = BTreeSet::new();
        let mut cur = Some(owner.to_owned());
        while let Some(name) = cur {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(fields) = self.fb_fields.get(&name)
                && let Some(ty) = fields.get(field)
            {
                return Some(ty.clone());
            }
            cur = self.fb_extends.get(&name).cloned();
        }
        None
    }

    fn infer_expr_type(&self, expr: &Expr, locals: &[DataDecl]) -> TypeRef {
        match &expr.kind {
            ExprKind::Literal(Literal::Bool(_)) => TypeRef::scalar(ScalarType::Bool),
            ExprKind::Literal(Literal::Int(_)) => TypeRef::scalar(MPY_INT),
            ExprKind::Literal(Literal::Float(_)) => TypeRef::scalar(ScalarType::Real),
            ExprKind::Literal(Literal::String(_)) => {
                TypeRef::scalar(ScalarType::String { max_len: 128 })
            }
            ExprKind::Ident(name) => {
                if name == "THIS"
                    && let Some(ref owner) = self.in_method_owner
                {
                    return TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: owner.clone(),
                        },
                    };
                }
                if name == "SUPER"
                    && let Some(ref owner) = self.in_method_owner
                    && let Some(base) = self.fb_extends.get(owner)
                {
                    return TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: base.clone(),
                        },
                    };
                }
                if let Some(l) = locals.iter().find(|l| l.name == *name) {
                    return l.ty.clone();
                }
                if let Some(d) = self.data.iter().find(|d| d.name == *name) {
                    return d.ty.clone();
                }
                TypeRef::scalar(MPY_INT)
            }
            ExprKind::Field { base, field } => {
                let base_ty = self.infer_expr_type(base, locals);
                let owner_name = match &base_ty {
                    TypeRef::Fb {
                        fb_kind: FbKind::User { fb_name },
                    } => Some(fb_name.as_str()),
                    TypeRef::Named { name } => Some(name.as_str()),
                    TypeRef::Void
                    | TypeRef::Scalar { .. }
                    | TypeRef::Array { .. }
                    | TypeRef::Fb { .. } => None,
                };
                if let Some(owner) = owner_name
                    && let Some(fty) = self.lookup_field_type(owner, field)
                {
                    return fty;
                }
                TypeRef::scalar(MPY_INT)
            }
            ExprKind::Unary {
                op: UnaryOp::Not, ..
            } => TypeRef::scalar(ScalarType::Bool),
            ExprKind::Unary { operand, .. } => self.infer_expr_type(operand, locals),
            ExprKind::Binary { op, left, right } => match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or
                | BinaryOp::Xor => TypeRef::scalar(ScalarType::Bool),
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Mod
                | BinaryOp::FloorDiv
                | BinaryOp::FloorMod
                | BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr => {
                    let lt = self.infer_expr_type(left, locals);
                    if matches!(
                        lt,
                        TypeRef::Scalar {
                            ty: ScalarType::Real | ScalarType::Lreal
                        }
                    ) {
                        lt
                    } else {
                        self.infer_expr_type(right, locals)
                    }
                }
            },
            ExprKind::Call { callee, args } => {
                if callee == "TEMPLATE" {
                    return TypeRef::scalar(ScalarType::Template);
                }
                if matches!(
                    callee.as_str(),
                    "STR_CONCAT" | "INT_TO_STR_PAD" | DEFAULT_TEXT_FORMAT
                ) {
                    return TypeRef::scalar(ScalarType::String { max_len: 128 });
                }
                if matches!(
                    callee.as_str(),
                    "MILLIS" | "MICROS" | "TIME_DIFF" | "TO_UDINT"
                ) {
                    return TypeRef::scalar(ScalarType::Udint);
                }
                if matches!(
                    callee.as_str(),
                    "DIGITAL_READ" | "TO_BOOL" | "I2C_WRITE_BYTE"
                ) {
                    return TypeRef::scalar(ScalarType::Bool);
                }
                if callee == "SEL"
                    && let Some(branch) = args.get(2).or_else(|| args.get(1))
                {
                    return self.infer_expr_type(&branch.value, locals);
                }
                if matches!(
                    callee.as_str(),
                    "SIN" | "COS" | "TAN" | "SQRT" | "EXP" | "LN" | "DINT_TO_REAL" | "TO_REAL"
                ) {
                    return TypeRef::scalar(ScalarType::Real);
                }
                if self.fb_names.contains(callee) {
                    return TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: callee.clone(),
                        },
                    };
                }
                if self.struct_names.contains(callee) {
                    return TypeRef::Named {
                        name: callee.clone(),
                    };
                }
                TypeRef::scalar(MPY_INT)
            }
            ExprKind::MethodCall {
                receiver, method, ..
            } => {
                let recv_ty = self.infer_expr_type(receiver, locals);
                let owner_name = match &recv_ty {
                    TypeRef::Fb {
                        fb_kind: FbKind::User { fb_name },
                    } => Some(fb_name.as_str()),
                    TypeRef::Named { name } => Some(name.as_str()),
                    TypeRef::Void
                    | TypeRef::Scalar { .. }
                    | TypeRef::Array { .. }
                    | TypeRef::Fb { .. } => None,
                };
                if let Some(owner) = owner_name
                    && let Some(ret) = self.lookup_method_return_type(owner, method)
                {
                    return ret;
                }
                TypeRef::scalar(MPY_INT)
            }
            ExprKind::Literal(Literal::TimeUs(_))
            | ExprKind::Index { .. }
            | ExprKind::Foreign { .. } => TypeRef::scalar(MPY_INT),
        }
    }

    fn resolve_dynamic_hw_receiver(&self, receiver: &Expr) -> Option<(MpyHandleKind, Expr)> {
        if let ExprKind::Field { base, field } = &receiver.kind
            && matches!(&base.kind, ExprKind::Ident(n) if n == "THIS")
            && let Some(ref owner) = self.in_method_owner
        {
            let mut visited = BTreeSet::new();
            let mut cur = Some(owner.clone());
            while let Some(fb) = cur {
                if !visited.insert(fb.clone()) {
                    break;
                }
                if let Some(&kind) = self.fb_hw_handles.get(&(fb.clone(), field.clone())) {
                    return Some((kind, receiver.clone()));
                }
                cur = self.fb_extends.get(&fb).cloned();
            }
        }
        if let ExprKind::Call { callee, args } = &receiver.kind {
            if callee == "Pin"
                && let Some(first) = args.first()
            {
                return Some((MpyHandleKind::Pin, first.value.clone()));
            }
            if callee == "PWM"
                && let Some((pin_val, _)) = extract_pwm_ctor_args(args)
            {
                return Some((MpyHandleKind::Pwm, pin_val));
            }
            if callee == "ADC"
                && let Some(pin_val) = extract_adc_ctor_arg(args)
            {
                return Some((MpyHandleKind::Adc, pin_val));
            }
        }
        if let ExprKind::Ident(name) = &receiver.kind
            && let Some(&kind) = self.local_hw_handles.get(name)
        {
            return Some((kind, receiver.clone()));
        }
        None
    }

    fn build_pou_type_env(
        &self,
        params: &[ParamDecl],
        fb_locals: &[DataDecl],
        inherited_fields: &BTreeMap<String, TypeRef>,
        locals: &[DataDecl],
    ) -> BTreeMap<String, TypeRef> {
        let mut env = BTreeMap::new();
        for d in &self.data {
            env.insert(d.name.clone(), d.ty.clone());
        }
        if let Some(ref owner) = self.in_method_owner {
            env.insert(
                "THIS".to_owned(),
                TypeRef::Fb {
                    fb_kind: FbKind::User {
                        fb_name: owner.clone(),
                    },
                },
            );
        }
        for pou in &self.pous {
            if let PouKind::Fc { return_type } = &pou.kind {
                env.insert(format!("__ret__:{}", pou.name), return_type.clone());
            }
        }
        for ((owner, mname), rty) in &self.method_returns {
            env.insert(format!("__ret__:{owner}.{mname}"), rty.clone());
        }
        for (fname, fty) in inherited_fields {
            env.insert(format!("THIS.{fname}"), fty.clone());
        }
        for d in fb_locals {
            env.insert(format!("THIS.{}", d.name), d.ty.clone());
        }
        for p in params {
            env.insert(p.name.clone(), p.ty.clone());
        }
        for l in locals {
            env.insert(l.name.clone(), l.ty.clone());
        }
        env
    }

    fn auto_declare_untyped_locals(
        &mut self,
        params: &[ParamDecl],
        locals: &mut Vec<DataDecl>,
        body: &[Stmt],
        fb_locals: &[DataDecl],
        inherited_fields: &BTreeMap<String, TypeRef>,
        declared_globals: &BTreeSet<String>,
    ) {
        let mut for_counters = Vec::new();
        collect_for_counters(body, &mut for_counters);
        let for_counter_names: BTreeSet<String> =
            for_counters.into_iter().map(|(n, _)| n).collect();

        let mut known: BTreeSet<String> = BTreeSet::new();
        for p in params {
            known.insert(p.name.clone());
        }
        for l in locals.iter() {
            known.insert(l.name.clone());
        }
        for d in &self.data {
            known.insert(d.name.clone());
        }
        for h in &self.hardware {
            known.insert(h.label.clone());
        }
        for g in &self.external_globals {
            known.insert(g.clone());
        }
        for g in declared_globals {
            known.insert(g.clone());
        }
        for c in &for_counter_names {
            known.insert(c.clone());
        }

        let mut env = self.build_pou_type_env(params, fb_locals, inherited_fields, locals);
        let mut assigned: Vec<(String, Span, Expr)> = Vec::new();
        collect_bare_var_assigns(body, &mut assigned);

        for (vname, vspan, rhs) in assigned {
            if !known.insert(vname.clone()) {
                continue;
            }
            let ty = infer_expr_type_with_env(&rhs, &env, MPY_INT);
            let initial = default_literal_expr_for_type(&ty, vspan);
            env.insert(vname.clone(), ty.clone());
            let id = self.fresh_id();
            locals.push(DataDecl {
                id,
                name: vname,
                scope: StorageScope::Var,
                ty,
                initial,
                span: vspan,
            });
        }
    }

    fn rewrite_mutated_in_params(
        &mut self,
        params: &[ParamDecl],
        locals: &mut Vec<DataDecl>,
        body: &mut Vec<Stmt>,
    ) {
        let mut assigned = BTreeSet::new();
        collect_assigned_var_names(body, &mut assigned);
        let mut prepend_stmts = Vec::new();

        for p in params {
            if p.direction != ParamDirection::In || !assigned.contains(&p.name) {
                continue;
            }
            let shadow = format!("_mut_{}", p.name);
            if !locals.iter().any(|l| l.name == shadow) {
                let lid = self.fresh_id();
                locals.push(DataDecl {
                    id: lid,
                    name: shadow.clone(),
                    scope: StorageScope::Var,
                    ty: p.ty.clone(),
                    initial: default_literal_expr_for_type(&p.ty, Span::default()),
                    span: Span::default(),
                });
            }
            rewrite_ident_in_stmts(body, &p.name, &shadow);
            let sid = self.fresh_id();
            prepend_stmts.push(Stmt::new(
                sid,
                StmtKind::Assign {
                    target: LValue::Var {
                        name: shadow,
                        span: Span::default(),
                    },
                    value: Expr::new(ExprKind::Ident(p.name.clone()), Span::default()),
                },
                Span::default(),
            ));
        }

        if !prepend_stmts.is_empty() {
            prepend_stmts.append(body);
            *body = prepend_stmts;
        }
    }

    fn consume_line_as_foreign_text(&mut self) -> String {
        let start = self.peek().span.start;
        let mut end = start;
        let mut consumed = false;
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Newline | TokenKind::Dedent)
        {
            end = self.bump().span.end;
            consumed = true;
        }
        if !self.eat(&TokenKind::Newline) && !consumed && !self.is_eof() {
            end = self.bump().span.end;
        }
        self.src
            .get(usize::try_from(start).unwrap_or(0)..usize::try_from(end).unwrap_or(0))
            .unwrap_or("")
            .trim()
            .to_owned()
    }

    fn skip_block_and_get_end_span(&mut self) -> Span {
        let mut end = self.peek().span;
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Newline) {
            end = self.bump().span;
        }
        let _ = self.eat(&TokenKind::Newline);
        if self.eat(&TokenKind::Indent) {
            let mut depth = 1usize;
            while !self.is_eof() && depth > 0 {
                let t = self.bump();
                end = t.span;
                if matches!(t.kind, TokenKind::Indent) {
                    depth = depth.saturating_add(1);
                } else if matches!(t.kind, TokenKind::Dedent) {
                    depth = depth.saturating_sub(1);
                }
            }
        }
        end
    }
}

static EOF_TOKEN: Token = Token {
    kind: TokenKind::Eof,
    span: Span { start: 0, end: 0 },
    line: 1,
};

fn standard_fb_kind(name: &str) -> Option<FbKind> {
    match name {
        "TON" => Some(FbKind::Ton),
        "TOF" => Some(FbKind::Tof),
        "TP" => Some(FbKind::Tp),
        "CTU" => Some(FbKind::Ctu),
        "CTD" => Some(FbKind::Ctd),
        "CTUD" => Some(FbKind::Ctud),
        "R_TRIG" => Some(FbKind::RTrig),
        "F_TRIG" => Some(FbKind::FTrig),
        "SR" => Some(FbKind::Sr),
        "RS" => Some(FbKind::Rs),
        "UART_SEND" => Some(FbKind::UartSend),
        "UART_RECV" => Some(FbKind::UartRecv),
        "I2C_XFER" => Some(FbKind::I2cXfer),
        "SPI_XFER" => Some(FbKind::SpiXfer),
        "MB_CLIENT" => Some(FbKind::MbClient),
        "MB_SERVER" => Some(FbKind::MbServer),
        _ => None,
    }
}

const fn infix_binding_power(kind: &TokenKind) -> Option<(u8, u8, BinaryOp, bool)> {
    if matches!(kind, TokenKind::KwOr) {
        Some((10, 11, BinaryOp::Or, false))
    } else if matches!(kind, TokenKind::KwAnd) {
        Some((20, 21, BinaryOp::And, false))
    } else if matches!(kind, TokenKind::EqEq) {
        Some((30, 31, BinaryOp::Eq, true))
    } else if matches!(kind, TokenKind::BangEq) {
        Some((30, 31, BinaryOp::Ne, true))
    } else if matches!(kind, TokenKind::Lt) {
        Some((30, 31, BinaryOp::Lt, true))
    } else if matches!(kind, TokenKind::Le) {
        Some((30, 31, BinaryOp::Le, true))
    } else if matches!(kind, TokenKind::Gt) {
        Some((30, 31, BinaryOp::Gt, true))
    } else if matches!(kind, TokenKind::Ge) {
        Some((30, 31, BinaryOp::Ge, true))
    } else if matches!(kind, TokenKind::Pipe) {
        Some((40, 41, BinaryOp::BitOr, false))
    } else if matches!(kind, TokenKind::Caret) {
        Some((45, 46, BinaryOp::BitXor, false))
    } else if matches!(kind, TokenKind::Amp) {
        Some((50, 51, BinaryOp::BitAnd, false))
    } else if matches!(kind, TokenKind::Shl) {
        Some((60, 61, BinaryOp::Shl, false))
    } else if matches!(kind, TokenKind::Shr) {
        Some((60, 61, BinaryOp::Shr, false))
    } else if matches!(kind, TokenKind::Plus) {
        Some((70, 71, BinaryOp::Add, false))
    } else if matches!(kind, TokenKind::Minus) {
        Some((70, 71, BinaryOp::Sub, false))
    } else if matches!(kind, TokenKind::Star) {
        Some((80, 81, BinaryOp::Mul, false))
    } else if matches!(kind, TokenKind::Slash) {
        Some((80, 81, BinaryOp::Div, false))
    } else if matches!(kind, TokenKind::FloorDiv) {
        Some((80, 81, BinaryOp::FloorDiv, false))
    } else if matches!(kind, TokenKind::Percent) {
        Some((80, 81, BinaryOp::FloorMod, false))
    } else {
        None
    }
}

fn expr_to_lvalue(expr: &Expr) -> Option<LValue> {
    match &expr.kind {
        ExprKind::Ident(name) => Some(LValue::Var {
            name: name.clone(),
            span: expr.span,
        }),
        ExprKind::Field { base, field } => Some(LValue::Field {
            base: Box::new(expr_to_lvalue(base)?),
            field: field.clone(),
            span: expr.span,
        }),
        ExprKind::Index { base, index } => Some(LValue::Index {
            base: Box::new(expr_to_lvalue(base)?),
            index: index.clone(),
            span: expr.span,
        }),
        ExprKind::Literal(_)
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => None,
    }
}

fn extract_field_tail(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Field { field, .. } => Some(field.clone()),
        ExprKind::Ident(s) => Some(s.clone()),
        ExprKind::Literal(_)
        | ExprKind::Index { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => None,
    }
}

fn eval_const_int(expr: &Expr) -> Option<i128> {
    match &expr.kind {
        ExprKind::Literal(Literal::Int(n)) => Some(*n),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => eval_const_int(operand).and_then(|v| v.checked_neg()),
        ExprKind::Unary {
            op: UnaryOp::Pos,
            operand,
        } => eval_const_int(operand),
        ExprKind::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => eval_const_int(operand).map(|v| !v),
        ExprKind::Binary { op, left, right } => {
            let l = eval_const_int(left)?;
            let r = eval_const_int(right)?;
            match op {
                BinaryOp::Add => l.checked_add(r),
                BinaryOp::Sub => l.checked_sub(r),
                BinaryOp::Mul => l.checked_mul(r),
                BinaryOp::Div => l.checked_div(r),
                BinaryOp::Mod => l.checked_rem(r),
                BinaryOp::FloorDiv => dendri_ast::numeric::floor_div_rem(l, r).map(|(q, _)| q),
                BinaryOp::FloorMod => dendri_ast::numeric::floor_div_rem(l, r).map(|(_, r)| r),
                BinaryOp::BitAnd => Some(l & r),
                BinaryOp::BitOr => Some(l | r),
                BinaryOp::BitXor => Some(l ^ r),
                BinaryOp::Shl => u32::try_from(r).ok().and_then(|s| l.checked_shl(s)),
                BinaryOp::Shr => u32::try_from(r).ok().and_then(|s| l.checked_shr(s)),
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Xor
                | BinaryOp::Or => None,
            }
        }
        ExprKind::Literal(
            Literal::Bool(_) | Literal::Float(_) | Literal::TimeUs(_) | Literal::String(_),
        )
        | ExprKind::Ident(_)
        | ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary {
            op: UnaryOp::Not, ..
        }
        | ExprKind::Foreign { .. } => None,
    }
}

fn extract_const_default_literal(expr: &Expr) -> Option<Literal> {
    match &expr.kind {
        ExprKind::Literal(lit) => match lit {
            Literal::Bool(_) | Literal::Int(_) | Literal::Float(_) | Literal::String(_) => {
                Some(lit.clone())
            }
            Literal::TimeUs(_) => None,
        },
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => match &operand.kind {
            ExprKind::Literal(Literal::Int(n)) => n.checked_neg().map(Literal::Int),
            ExprKind::Literal(Literal::Float(f)) => Some(Literal::Float(-f)),
            ExprKind::Literal(_)
            | ExprKind::Ident(_)
            | ExprKind::Index { .. }
            | ExprKind::Field { .. }
            | ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Foreign { .. } => eval_const_int(expr).map(Literal::Int),
        },
        ExprKind::Unary { .. } | ExprKind::Binary { .. } => eval_const_int(expr).map(Literal::Int),
        ExprKind::Ident(_)
        | ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Foreign { .. } => None,
    }
}

fn type_from_literal(lit: &Literal, default_int: ScalarType) -> TypeRef {
    match lit {
        Literal::Bool(_) => TypeRef::scalar(ScalarType::Bool),
        Literal::Int(_) => TypeRef::scalar(default_int),
        Literal::Float(_) => TypeRef::scalar(ScalarType::Real),
        Literal::String(_) => TypeRef::scalar(ScalarType::String { max_len: 128 }),
        Literal::TimeUs(_) => TypeRef::scalar(ScalarType::Time),
    }
}

fn default_literal_expr_for_type(ty: &TypeRef, span: Span) -> Option<Expr> {
    match ty {
        TypeRef::Scalar {
            ty: ScalarType::Template,
        } => None,
        TypeRef::Scalar {
            ty: ScalarType::Bool,
        } => Some(Expr::new(ExprKind::Literal(Literal::Bool(false)), span)),
        TypeRef::Scalar {
            ty: ScalarType::Real | ScalarType::Lreal,
        } => Some(Expr::new(ExprKind::Literal(Literal::Float(0.0)), span)),
        TypeRef::Scalar {
            ty: ScalarType::String { .. },
        } => Some(Expr::new(
            ExprKind::Literal(Literal::String(String::new())),
            span,
        )),
        TypeRef::Scalar {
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
        } => Some(Expr::new(ExprKind::Literal(Literal::Int(0)), span)),
        TypeRef::Void | TypeRef::Array { .. } | TypeRef::Named { .. } | TypeRef::Fb { .. } => None,
    }
}

fn infer_param_type_from_name(name: &str) -> Option<TypeRef> {
    if matches!(
        name,
        "opened" | "active" | "enabled" | "state" | "on" | "flag" | "valve_open" | "backlight"
    ) || name.starts_with("is_")
        || name.starts_with("has_")
    {
        Some(TypeRef::scalar(ScalarType::Bool))
    } else if matches!(
        name,
        "text" | "msg" | "message" | "label" | "name" | "title"
    ) {
        Some(TypeRef::scalar(ScalarType::String { max_len: 128 }))
    } else {
        None
    }
}

fn collect_field_assigned_param_types(
    stmts: &[Stmt],
    field_types: &BTreeMap<String, TypeRef>,
    out: &mut BTreeMap<String, TypeRef>,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Assign {
                target: LValue::Field { base, field, .. },
                value:
                    Expr {
                        kind: ExprKind::Ident(pname),
                        ..
                    },
            } if matches!(base.as_ref(), LValue::Var { name, .. } if name == "THIS") => {
                if let Some(fty) = field_types.get(field) {
                    out.entry(pname.clone()).or_insert_with(|| fty.clone());
                }
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_field_assigned_param_types(then_body, field_types, out);
                for arm in elif_arms {
                    collect_field_assigned_param_types(&arm.body, field_types, out);
                }
                collect_field_assigned_param_types(else_body, field_types, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_field_assigned_param_types(body, field_types, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_field_assigned_param_types(&c.body, field_types, out);
                }
                if let Some(d) = default {
                    collect_field_assigned_param_types(d, field_types, out);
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

/// Scans a MicroPython module source for static wiring factory functions of the form
/// `def <fn>(): return { "<key>": <Class>(<args...>), ... }` (such as `board.build()`),
/// resolving local module aliases (`import config as c` -> `c.PIN` => `PIN`) using the
/// same expression parser as `MpyParser`.
pub(crate) fn extract_wiring_factories(
    mod_name: &str,
    src: &str,
    ctx: &BoardContext,
    local_modules: &BTreeMap<String, String>,
    external_types: &ExternalMpyTypes,
    out: &mut BTreeMap<(String, String), BTreeMap<String, WiringEntry>>,
) {
    let Ok(lexed) = lex_micropython(src) else {
        return;
    };
    let mut parser = MpyParser::new(
        src,
        lexed.tokens,
        Vec::new(),
        ctx,
        local_modules,
        external_types,
    );
    while !parser.is_eof() {
        parser.skip_newlines();
        if parser.is_eof() {
            break;
        }
        if matches!(parser.peek().kind, TokenKind::KwImport | TokenKind::KwFrom) {
            parser.parse_import();
            continue;
        }
        if matches!(parser.peek().kind, TokenKind::KwDef) {
            let _ = parser.bump(); // `def`
            let TokenKind::Ident(fn_name) = parser.peek().kind.clone() else {
                let _ = parser.skip_block_and_get_end_span();
                continue;
            };
            let _ = parser.bump();
            if !parser.eat(&TokenKind::LParen) || !parser.eat(&TokenKind::RParen) {
                let _ = parser.skip_block_and_get_end_span();
                continue;
            }
            if parser.eat(&TokenKind::Arrow) {
                let _ = parser.parse_type_annotation();
            }
            if !parser.eat(&TokenKind::Colon) {
                let _ = parser.skip_block_and_get_end_span();
                continue;
            }
            let _ = parser.eat(&TokenKind::Newline);
            if !parser.eat(&TokenKind::Indent) {
                continue;
            }
            let mut depth = 1usize;
            while !parser.is_eof() && depth > 0 {
                parser.skip_newlines();
                if matches!(parser.peek().kind, TokenKind::Dedent) {
                    let _ = parser.bump();
                    depth = depth.saturating_sub(1);
                    continue;
                }
                if matches!(parser.peek().kind, TokenKind::Indent) {
                    let _ = parser.bump();
                    depth = depth.saturating_add(1);
                    continue;
                }
                if depth == 1
                    && matches!(parser.peek().kind, TokenKind::KwReturn)
                    && matches!(parser.peek_n(1).kind, TokenKind::LBrace)
                {
                    let _ = parser.bump(); // `return`
                    let _ = parser.bump(); // `{`
                    let mut entries: BTreeMap<String, WiringEntry> = BTreeMap::new();
                    let saved_diag = parser.diagnostics.len();
                    while !parser.is_eof() && !matches!(parser.peek().kind, TokenKind::RBrace) {
                        parser.skip_newlines();
                        if matches!(parser.peek().kind, TokenKind::RBrace) {
                            break;
                        }
                        let TokenKind::StrLit(key) = parser.peek().kind.clone() else {
                            break;
                        };
                        let _ = parser.bump();
                        if !parser.eat(&TokenKind::Colon) {
                            break;
                        }
                        let val_expr = parser.parse_expr();
                        if let ExprKind::Call { callee, args } = val_expr.kind {
                            entries.insert(
                                key,
                                WiringEntry {
                                    class_name: callee,
                                    args,
                                },
                            );
                        }
                        let _ = parser.eat(&TokenKind::Comma);
                    }
                    let _ = parser.eat(&TokenKind::RBrace);
                    if parser.diagnostics.len() == saved_diag && !entries.is_empty() {
                        out.insert((mod_name.to_owned(), fn_name.clone()), entries);
                    }
                    continue;
                }
                let _ = parser.bump();
            }
            continue;
        }
        let _ = parser.bump();
    }
}

fn find_blocking_calls(stmts: &[Stmt], out: &mut Vec<Span>) {
    for st in stmts {
        match &st.kind {
            StmtKind::Call { callee, .. }
                if matches!(callee.as_str(), "WAIT_TIME" | "WAIT_TIME_US") =>
            {
                out.push(st.span);
            }
            StmtKind::Wait { .. } => {
                out.push(st.span);
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                find_blocking_calls(then_body, out);
                for arm in elif_arms {
                    find_blocking_calls(&arm.body, out);
                }
                find_blocking_calls(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                find_blocking_calls(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    find_blocking_calls(&c.body, out);
                }
                if let Some(d) = default {
                    find_blocking_calls(d, out);
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return { .. }
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn extract_analog_to_code_codec(expr: &Expr) -> Option<String> {
    if let ExprKind::Call { callee, args } = &expr.kind
        && callee == "ANALOG_TO_CODE"
        && let Some(arg1) = args.get(1)
        && let ExprKind::Literal(Literal::String(codec_id)) = &arg1.value.kind
    {
        return Some(codec_id.clone());
    }
    None
}

fn collect_code_assigned_vars(stmts: &[Stmt], out: &mut BTreeMap<String, String>) {
    for st in stmts {
        match &st.kind {
            StmtKind::Assign {
                target: LValue::Var { name, .. },
                value,
            } => {
                if let Some(codec_id) = extract_analog_to_code_codec(value) {
                    out.entry(name.clone()).or_insert(codec_id);
                }
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_code_assigned_vars(then_body, out);
                for arm in elif_arms {
                    collect_code_assigned_vars(&arm.body, out);
                }
                collect_code_assigned_vars(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_code_assigned_vars(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_code_assigned_vars(&c.body, out);
                }
                if let Some(d) = default {
                    collect_code_assigned_vars(d, out);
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

fn collect_for_counters(stmts: &[Stmt], out: &mut Vec<(String, Span)>) {
    for st in stmts {
        match &st.kind {
            StmtKind::For { counter, body, .. } => {
                out.push((counter.clone(), st.span));
                collect_for_counters(body, out);
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_for_counters(then_body, out);
                for arm in elif_arms {
                    collect_for_counters(&arm.body, out);
                }
                collect_for_counters(else_body, out);
            }
            StmtKind::While { body, .. } => collect_for_counters(body, out),
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_for_counters(&c.body, out);
                }
                if let Some(d) = default {
                    collect_for_counters(d, out);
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

fn dedent_foreign_block(raw: &str) -> String {
    let lines: Vec<&str> = raw.lines().collect();
    if lines.len() <= 1 {
        return raw.trim().to_owned();
    }
    // Line 0 starts at token column (no leading spaces in slice); measure minimum indent
    // of subsequent lines minus one indent level (4 spaces) if line 0 wasn't indented.
    let mut min_sub_indent = usize::MAX;
    for l in lines.iter().skip(1) {
        if !l.trim().is_empty() {
            let spaces = l.chars().take_while(|&c| c == ' ').count();
            min_sub_indent = min_sub_indent.min(spaces);
        }
    }
    let strip = if min_sub_indent == usize::MAX {
        0
    } else {
        min_sub_indent.saturating_sub(4)
    };
    let mut out = Vec::with_capacity(lines.len());
    for (idx, l) in lines.iter().enumerate() {
        if idx == 0 {
            out.push((*l).trim_end().to_owned());
        } else if l.len() >= strip && l.chars().take(strip).all(|c| c == ' ') {
            out.push(l.get(strip..).unwrap_or("").trim_end().to_owned());
        } else {
            out.push((*l).trim_end().to_owned());
        }
    }
    out.join("\n")
}

struct InferPouCtx<'a> {
    annotated_params: &'a BTreeSet<String>,
    has_explicit_ret: bool,
    fb_locals: &'a [DataDecl],
    inherited_fields: &'a BTreeMap<String, TypeRef>,
    locals: &'a [DataDecl],
    body: &'a [Stmt],
}

fn expr_contains_foreign(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Foreign { .. } => true,
        ExprKind::Literal(_) | ExprKind::Ident(_) => false,
        ExprKind::Field { base, .. } => expr_contains_foreign(base),
        ExprKind::Index { base, index } => {
            expr_contains_foreign(base) || expr_contains_foreign(index)
        }
        ExprKind::Unary { operand, .. } => expr_contains_foreign(operand),
        ExprKind::Binary { left, right, .. } => {
            expr_contains_foreign(left) || expr_contains_foreign(right)
        }
        ExprKind::Call { args, .. } => args.iter().any(|a| expr_contains_foreign(&a.value)),
        ExprKind::MethodCall { receiver, args, .. } => {
            expr_contains_foreign(receiver) || args.iter().any(|a| expr_contains_foreign(&a.value))
        }
    }
}

fn is_all_caps_const_name(name: &str) -> bool {
    let mut has_upper = false;
    let mut len = 0usize;
    for ch in name.chars() {
        len = len.saturating_add(1);
        if ch.is_ascii_uppercase() {
            has_upper = true;
        } else if !ch.is_ascii_digit() && ch != '_' {
            return false;
        }
    }
    has_upper && len >= 2 && !name.starts_with('_')
}

fn collect_assigned_var_names(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Assign { target, .. } => {
                out.insert(target.root_name().to_owned());
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_assigned_var_names(then_body, out);
                for arm in elif_arms {
                    collect_assigned_var_names(&arm.body, out);
                }
                collect_assigned_var_names(else_body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_assigned_var_names(&c.body, out);
                }
                if let Some(d) = default {
                    collect_assigned_var_names(d, out);
                }
            }
            StmtKind::For { counter, body, .. } => {
                out.insert(counter.clone());
                collect_assigned_var_names(body, out);
            }
            StmtKind::While { body, .. } => collect_assigned_var_names(body, out),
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

#[derive(Default)]
struct ParamHints {
    bool_params: BTreeSet<String>,
    float_params: BTreeSet<String>,
    string_params: BTreeSet<String>,
    array_params: BTreeMap<String, u32>,
}

fn collect_inferred_param_hints(
    stmts: &[Stmt],
    loop_bounds: &BTreeMap<String, u32>,
    hints: &mut ParamHints,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                mark_bool_expr(condition, &mut hints.bool_params);
                scan_expr_param_hints(condition, loop_bounds, hints);
                collect_inferred_param_hints(then_body, loop_bounds, hints);
                for arm in elif_arms {
                    mark_bool_expr(&arm.condition, &mut hints.bool_params);
                    scan_expr_param_hints(&arm.condition, loop_bounds, hints);
                    collect_inferred_param_hints(&arm.body, loop_bounds, hints);
                }
                collect_inferred_param_hints(else_body, loop_bounds, hints);
            }
            StmtKind::While { condition, body } => {
                mark_bool_expr(condition, &mut hints.bool_params);
                scan_expr_param_hints(condition, loop_bounds, hints);
                collect_inferred_param_hints(body, loop_bounds, hints);
            }
            StmtKind::For {
                counter,
                from,
                to,
                step,
                inclusive,
                body,
            } => {
                scan_expr_param_hints(from, loop_bounds, hints);
                scan_expr_param_hints(to, loop_bounds, hints);
                scan_expr_param_hints(step, loop_bounds, hints);
                let mut inner_bounds = loop_bounds.clone();
                if let Some(n) = eval_const_int(to)
                    && n > 0
                {
                    let len = if *inclusive { n.saturating_add(1) } else { n };
                    if let Ok(len_u32) = u32::try_from(len) {
                        inner_bounds.insert(counter.clone(), len_u32);
                    }
                }
                collect_inferred_param_hints(body, &inner_bounds, hints);
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                scan_expr_param_hints(scrutinee, loop_bounds, hints);
                for c in cases {
                    collect_inferred_param_hints(&c.body, loop_bounds, hints);
                }
                if let Some(d) = default {
                    collect_inferred_param_hints(d, loop_bounds, hints);
                }
            }
            StmtKind::Assign { value, .. } => {
                scan_expr_param_hints(value, loop_bounds, hints);
            }
            StmtKind::Return { value: Some(v) } => {
                scan_expr_param_hints(v, loop_bounds, hints);
            }
            StmtKind::Call { callee, args } => {
                scan_call_param_hints(callee, args, loop_bounds, hints);
            }
            StmtKind::MethodCall { args, .. } => {
                for a in args {
                    scan_expr_param_hints(&a.value, loop_bounds, hints);
                }
            }
            StmtKind::FbInvoke { inputs, .. } => {
                for (_, v) in inputs {
                    scan_expr_param_hints(v, loop_bounds, hints);
                }
            }
            StmtKind::Wait { duration } => {
                scan_expr_param_hints(duration, loop_bounds, hints);
            }
            StmtKind::Return { value: None }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn scan_call_param_hints(
    callee: &str,
    args: &[CallArg],
    loop_bounds: &BTreeMap<String, u32>,
    hints: &mut ParamHints,
) {
    if callee == "SEL"
        && let Some(cond_arg) = args.first()
    {
        mark_bool_expr(&cond_arg.value, &mut hints.bool_params);
    }
    if matches!(callee, "DIGITAL_WRITE" | "PULSE_IN_US")
        && let Some(val_arg) = args.get(1)
    {
        mark_bool_expr(&val_arg.value, &mut hints.bool_params);
    }
    if matches!(callee, "STR_LEN" | "STR_ORD" | "STR_CHAR_AT")
        && let Some(arg0) = args.first()
        && let ExprKind::Ident(n) = &arg0.value.kind
    {
        hints.string_params.insert(n.clone());
    }
    if callee == "STR_CONCAT" {
        for a in args.iter().take(2) {
            if let ExprKind::Ident(n) = &a.value.kind {
                hints.string_params.insert(n.clone());
            }
        }
    }
    for a in args {
        scan_expr_param_hints(&a.value, loop_bounds, hints);
    }
}

fn mark_bool_expr(expr: &Expr, bool_params: &mut BTreeSet<String>) {
    match &expr.kind {
        ExprKind::Ident(n) => {
            bool_params.insert(n.clone());
        }
        ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => {
            mark_bool_expr(operand, bool_params);
        }
        ExprKind::Binary {
            op: BinaryOp::And | BinaryOp::Or | BinaryOp::Xor,
            left,
            right,
        } => {
            mark_bool_expr(left, bool_params);
            mark_bool_expr(right, bool_params);
        }
        ExprKind::Literal(_)
        | ExprKind::Field { .. }
        | ExprKind::Index { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Foreign { .. } => {}
    }
}

fn scan_expr_param_hints(expr: &Expr, loop_bounds: &BTreeMap<String, u32>, hints: &mut ParamHints) {
    match &expr.kind {
        ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => {
            mark_bool_expr(operand, &mut hints.bool_params);
            scan_expr_param_hints(operand, loop_bounds, hints);
        }
        ExprKind::Unary { operand, .. } => {
            scan_expr_param_hints(operand, loop_bounds, hints);
        }
        ExprKind::Binary { op, left, right } => {
            if matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Xor) {
                mark_bool_expr(left, &mut hints.bool_params);
                mark_bool_expr(right, &mut hints.bool_params);
            }
            if matches!(left.kind, ExprKind::Literal(Literal::Float(_)))
                && let ExprKind::Ident(n) = &right.kind
            {
                hints.float_params.insert(n.clone());
            }
            if matches!(right.kind, ExprKind::Literal(Literal::Float(_)))
                && let ExprKind::Ident(n) = &left.kind
            {
                hints.float_params.insert(n.clone());
            }
            if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
                if matches!(left.kind, ExprKind::Literal(Literal::String(_)))
                    && let ExprKind::Ident(n) = &right.kind
                {
                    hints.string_params.insert(n.clone());
                }
                if matches!(right.kind, ExprKind::Literal(Literal::String(_)))
                    && let ExprKind::Ident(n) = &left.kind
                {
                    hints.string_params.insert(n.clone());
                }
            }
            scan_expr_param_hints(left, loop_bounds, hints);
            scan_expr_param_hints(right, loop_bounds, hints);
        }
        ExprKind::Call { callee, args } => {
            scan_call_param_hints(callee, args, loop_bounds, hints);
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            scan_expr_param_hints(receiver, loop_bounds, hints);
            for a in args {
                scan_expr_param_hints(&a.value, loop_bounds, hints);
            }
        }
        ExprKind::Field { base, .. } => scan_expr_param_hints(base, loop_bounds, hints),
        ExprKind::Index { base, index } => {
            if let ExprKind::Ident(pname) = &base.kind {
                let bound_len = if let ExprKind::Ident(idx_var) = &index.kind {
                    loop_bounds.get(idx_var).copied().unwrap_or(8)
                } else if let Some(k) = eval_const_int(index)
                    && k >= 0
                {
                    u32::try_from(k.saturating_add(1)).unwrap_or(8)
                } else {
                    8
                };
                let entry = hints.array_params.entry(pname.clone()).or_insert(bound_len);
                if bound_len > *entry {
                    *entry = bound_len;
                }
            }
            scan_expr_param_hints(base, loop_bounds, hints);
            scan_expr_param_hints(index, loop_bounds, hints);
        }
        ExprKind::Literal(_) | ExprKind::Ident(_) | ExprKind::Foreign { .. } => {}
    }
}

fn infer_return_type_from_stmts(
    stmts: &[Stmt],
    env: &BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) -> Option<TypeRef> {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Return { value: Some(v) } => {
                return Some(infer_expr_type_with_env(v, env, default_int));
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                if let Some(t) = infer_return_type_from_stmts(then_body, env, default_int.clone()) {
                    return Some(t);
                }
                for arm in elif_arms {
                    if let Some(t) =
                        infer_return_type_from_stmts(&arm.body, env, default_int.clone())
                    {
                        return Some(t);
                    }
                }
                if let Some(t) = infer_return_type_from_stmts(else_body, env, default_int.clone()) {
                    return Some(t);
                }
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                if let Some(t) = infer_return_type_from_stmts(body, env, default_int.clone()) {
                    return Some(t);
                }
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    if let Some(t) = infer_return_type_from_stmts(&c.body, env, default_int.clone())
                    {
                        return Some(t);
                    }
                }
                if let Some(d) = default
                    && let Some(t) = infer_return_type_from_stmts(d, env, default_int.clone())
                {
                    return Some(t);
                }
            }
            StmtKind::Return { value: None }
            | StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Wait { .. }
            | StmtKind::Foreign { .. } => {}
        }
    }
    None
}

fn infer_expr_type_with_env(
    expr: &Expr,
    env: &BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) -> TypeRef {
    match &expr.kind {
        ExprKind::Literal(Literal::Bool(_)) => TypeRef::scalar(ScalarType::Bool),
        ExprKind::Literal(Literal::Float(_)) => TypeRef::scalar(ScalarType::Real),
        ExprKind::Literal(Literal::String(_)) => {
            TypeRef::scalar(ScalarType::String { max_len: 128 })
        }
        ExprKind::Literal(Literal::Int(_)) => TypeRef::scalar(default_int),
        ExprKind::Literal(Literal::TimeUs(_)) => TypeRef::scalar(ScalarType::Time),
        ExprKind::Ident(n) => env
            .get(n)
            .cloned()
            .unwrap_or_else(|| TypeRef::scalar(default_int)),
        ExprKind::Field { base, field } => {
            if let ExprKind::Ident(name) = &base.kind {
                if let Some(t) = env.get(&format!("{name}.{field}")) {
                    return t.clone();
                }
                if let Some(TypeRef::Fb { fb_kind }) = env.get(name)
                    && !matches!(fb_kind, FbKind::User { .. })
                {
                    if matches!(field.as_str(), "Q" | "Q1" | "QU" | "QD") {
                        return TypeRef::scalar(ScalarType::Bool);
                    }
                    if matches!(field.as_str(), "PT" | "ET") {
                        return TypeRef::scalar(ScalarType::Time);
                    }
                }
            }
            TypeRef::scalar(default_int)
        }
        ExprKind::Unary {
            op: UnaryOp::Not, ..
        } => TypeRef::scalar(ScalarType::Bool),
        ExprKind::Unary { operand, .. } => infer_expr_type_with_env(operand, env, default_int),
        ExprKind::Binary { op, left, right } => match op {
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
            | BinaryOp::And
            | BinaryOp::Or
            | BinaryOp::Xor => TypeRef::scalar(ScalarType::Bool),
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::FloorDiv
            | BinaryOp::FloorMod
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr => {
                let lt = infer_expr_type_with_env(left, env, default_int.clone());
                let rt = infer_expr_type_with_env(right, env, default_int.clone());
                if matches!(
                    lt,
                    TypeRef::Scalar {
                        ty: ScalarType::Real | ScalarType::Lreal
                    }
                ) {
                    lt
                } else if matches!(
                    rt,
                    TypeRef::Scalar {
                        ty: ScalarType::Real | ScalarType::Lreal
                    }
                ) {
                    rt
                } else if lt == TypeRef::scalar(ScalarType::Bool)
                    && rt == TypeRef::scalar(ScalarType::Bool)
                {
                    TypeRef::scalar(default_int)
                } else if lt == TypeRef::scalar(ScalarType::Bool) {
                    rt
                } else if rt == TypeRef::scalar(ScalarType::Bool) {
                    lt
                } else {
                    rt
                }
            }
        },
        ExprKind::Call { callee, args } => {
            if let Some(ret) = env.get(&format!("__ret__:{callee}")) {
                return ret.clone();
            }
            if callee == "DINT_TO_LREAL" || callee == "REAL_TO_LREAL" {
                return TypeRef::scalar(ScalarType::Lreal);
            }
            if callee == "LREAL_TO_REAL" {
                return TypeRef::scalar(ScalarType::Real);
            }
            if callee == "TEMPLATE" {
                return TypeRef::scalar(ScalarType::Template);
            }
            if matches!(
                callee.as_str(),
                "MILLIS" | "MICROS" | "TIME_DIFF" | "TO_UDINT"
            ) {
                return TypeRef::scalar(ScalarType::Udint);
            }
            if matches!(
                callee.as_str(),
                "DIGITAL_READ" | "TO_BOOL" | "I2C_WRITE_BYTE"
            ) {
                return TypeRef::scalar(ScalarType::Bool);
            }
            if matches!(
                callee.as_str(),
                "STR_CHAR_AT" | "STR_CONCAT" | "INT_TO_STR_PAD" | DEFAULT_TEXT_FORMAT
            ) {
                return TypeRef::scalar(ScalarType::String { max_len: 128 });
            }
            if matches!(callee.as_str(), "STR_LEN" | "STR_ORD") {
                return TypeRef::scalar(ScalarType::Dint);
            }
            if callee == "SEL"
                && let Some(branch) = args.get(2).or_else(|| args.get(1))
            {
                return infer_expr_type_with_env(&branch.value, env, default_int);
            }
            if matches!(
                callee.as_str(),
                "SIN" | "COS" | "TAN" | "SQRT" | "EXP" | "LN" | "DINT_TO_REAL" | "TO_REAL"
            ) {
                return TypeRef::scalar(ScalarType::Real);
            }
            TypeRef::scalar(default_int)
        }
        ExprKind::Index { base, .. } => {
            if let TypeRef::Array { elem, .. } =
                infer_expr_type_with_env(base, env, default_int.clone())
            {
                *elem
            } else {
                TypeRef::scalar(default_int)
            }
        }
        ExprKind::MethodCall {
            receiver, method, ..
        } => {
            let rty = infer_expr_type_with_env(receiver, env, default_int.clone());
            let owner = match rty {
                TypeRef::Fb {
                    fb_kind: FbKind::User { fb_name },
                } => Some(fb_name),
                TypeRef::Named { name } => Some(name),
                TypeRef::Void
                | TypeRef::Scalar { .. }
                | TypeRef::Array { .. }
                | TypeRef::Fb { .. } => None,
            };
            if let Some(o) = owner
                && let Some(ret) = env.get(&format!("__ret__:{o}.{method}"))
            {
                return ret.clone();
            }
            TypeRef::scalar(default_int)
        }
        ExprKind::Foreign { .. } => TypeRef::scalar(default_int),
    }
}

fn scale_seconds_arg_to_ms(args: Vec<CallArg>, span: Span) -> CallArg {
    let Some(first) = args.into_iter().next() else {
        return CallArg {
            name: None,
            value: Expr::new(ExprKind::Literal(Literal::Int(0)), span),
            span,
        };
    };
    let val = match first.value.kind {
        ExprKind::Literal(Literal::Int(sec)) => Expr::new(
            ExprKind::Literal(Literal::Int(sec.saturating_mul(1000))),
            first.span,
        ),
        ExprKind::Literal(Literal::Float(sec)) => {
            let ms = (sec * 1000.0).round();
            let ms_i = format!("{ms:.0}").parse::<i128>().unwrap_or(0);
            Expr::new(ExprKind::Literal(Literal::Int(ms_i)), first.span)
        }
        ExprKind::Literal(_)
        | ExprKind::Ident(_)
        | ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => Expr::new(
            ExprKind::Binary {
                op: BinaryOp::Mul,
                left: Box::new(first.value),
                right: Box::new(Expr::new(ExprKind::Literal(Literal::Int(1000)), span)),
            },
            span,
        ),
    };
    CallArg {
        name: None,
        value: val,
        span: first.span,
    }
}

fn expr_uses_only_known(
    expr: &Expr,
    known_vars: &BTreeSet<String>,
    known_fns: &BTreeSet<String>,
) -> bool {
    match &expr.kind {
        ExprKind::Literal(_) => true,
        ExprKind::Ident(name) => known_vars.contains(name),
        ExprKind::Index { base, index } => {
            expr_uses_only_known(base, known_vars, known_fns)
                && expr_uses_only_known(index, known_vars, known_fns)
        }
        ExprKind::Field { base, .. } => expr_uses_only_known(base, known_vars, known_fns),
        ExprKind::Call { callee, args } => {
            known_fns.contains(callee)
                && args
                    .iter()
                    .all(|a| expr_uses_only_known(&a.value, known_vars, known_fns))
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            expr_uses_only_known(receiver, known_vars, known_fns)
                && args
                    .iter()
                    .all(|a| expr_uses_only_known(&a.value, known_vars, known_fns))
        }
        ExprKind::Unary { operand, .. } => expr_uses_only_known(operand, known_vars, known_fns),
        ExprKind::Binary { left, right, .. } => {
            expr_uses_only_known(left, known_vars, known_fns)
                && expr_uses_only_known(right, known_vars, known_fns)
        }
        ExprKind::Foreign { .. } => false,
    }
}

fn is_udint_time_expr(expr: &Expr) -> bool {
    matches!(
        &expr.kind,
        ExprKind::Call { callee, .. }
            if matches!(callee.as_str(), "MILLIS" | "MICROS" | "TIME_DIFF")
    )
}

fn collect_udint_assigned_vars(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Assign {
                target: LValue::Var { name, .. },
                value,
            } => {
                if is_udint_time_expr(value) {
                    out.insert(name.clone());
                } else if let ExprKind::Ident(rhs) = &value.kind
                    && out.contains(rhs)
                {
                    out.insert(name.clone());
                }
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_udint_assigned_vars(then_body, out);
                for arm in elif_arms {
                    collect_udint_assigned_vars(&arm.body, out);
                }
                collect_udint_assigned_vars(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_udint_assigned_vars(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_udint_assigned_vars(&c.body, out);
                }
                if let Some(d) = default {
                    collect_udint_assigned_vars(d, out);
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn lvalue_uses_only_known(
    lv: &LValue,
    known_vars: &BTreeSet<String>,
    known_fns: &BTreeSet<String>,
) -> bool {
    match lv {
        LValue::Var { name, .. } => known_vars.contains(name),
        LValue::Index { base, index, .. } => {
            lvalue_uses_only_known(base, known_vars, known_fns)
                && expr_uses_only_known(index, known_vars, known_fns)
        }
        LValue::Field { base, .. } => lvalue_uses_only_known(base, known_vars, known_fns),
    }
}

fn unwrap_pin_ctor_expr(expr: Expr) -> Expr {
    if let ExprKind::Call { callee, args } = &expr.kind
        && callee == "Pin"
        && let Some(first) = args.first()
    {
        return first.value.clone();
    }
    expr
}

fn parse_mpy_pin_mode_expr(expr: &Expr) -> Option<i128> {
    if let ExprKind::Field { field, .. } = &expr.kind {
        return match field.as_str() {
            "IN" => Some(0),
            "OUT" => Some(1),
            "OPEN_DRAIN" => Some(2),
            _ => None,
        };
    }
    if let ExprKind::Literal(Literal::Int(n)) = &expr.kind {
        return Some(*n);
    }
    None
}

fn parse_mpy_pin_pull_expr(expr: &Expr) -> Option<i128> {
    if let ExprKind::Field { field, .. } = &expr.kind {
        return match field.as_str() {
            "PULL_UP" => Some(1),
            "PULL_DOWN" => Some(2),
            _ => Some(0),
        };
    }
    if let ExprKind::Literal(Literal::Int(n)) = &expr.kind {
        return Some(*n);
    }
    None
}

fn extract_pin_ctor_args(args: &[CallArg]) -> Option<(Expr, Option<(i128, i128)>)> {
    let pin_expr = unwrap_pin_ctor_expr(args.first()?.value.clone());
    let mut mode: Option<i128> = None;
    let mut pull: Option<i128> = None;
    for (idx, a) in args.iter().enumerate().skip(1) {
        match a.name.as_deref() {
            Some("mode") => mode = parse_mpy_pin_mode_expr(&a.value),
            Some("pull") => pull = parse_mpy_pin_pull_expr(&a.value),
            None if idx == 1 => mode = parse_mpy_pin_mode_expr(&a.value),
            None if idx == 2 => pull = parse_mpy_pin_pull_expr(&a.value),
            _ => {}
        }
    }
    let cfg = mode.map(|m| (m, pull.unwrap_or(0)));
    Some((pin_expr, cfg))
}

fn extract_pwm_ctor_args(args: &[CallArg]) -> Option<(Expr, Option<Expr>)> {
    let pin_expr = unwrap_pin_ctor_expr(args.first()?.value.clone());
    let mut freq: Option<Expr> = None;
    for (idx, a) in args.iter().enumerate().skip(1) {
        if a.name.as_deref() == Some("freq") || (a.name.is_none() && idx == 1) {
            freq = Some(a.value.clone());
        }
    }
    Some((pin_expr, freq))
}

fn extract_adc_ctor_arg(args: &[CallArg]) -> Option<Expr> {
    let pin_expr = unwrap_pin_ctor_expr(args.first()?.value.clone());
    Some(pin_expr)
}

fn extract_i2c_ctor_args(args: Vec<CallArg>, span: Span) -> (Expr, Expr, Expr, Expr) {
    let mut bus_e = Expr::new(ExprKind::Literal(Literal::Int(0)), span);
    let mut sda_e = Expr::new(ExprKind::Literal(Literal::Int(0)), span);
    let mut scl_e = Expr::new(ExprKind::Literal(Literal::Int(1)), span);
    let mut freq_e = Expr::new(ExprKind::Literal(Literal::Int(400_000)), span);

    let mut pos_idx = 0usize;
    for a in args {
        match a.name.as_deref() {
            Some("id") => bus_e = a.value,
            Some("sda") => sda_e = unwrap_pin_ctor_expr(a.value),
            Some("scl") => scl_e = unwrap_pin_ctor_expr(a.value),
            Some("freq") => freq_e = a.value,
            _ => {
                match pos_idx {
                    0 => bus_e = a.value,
                    1 => sda_e = unwrap_pin_ctor_expr(a.value),
                    2 => scl_e = unwrap_pin_ctor_expr(a.value),
                    3 => freq_e = a.value,
                    _ => {}
                }
                pos_idx = pos_idx.saturating_add(1);
            }
        }
    }
    (bus_e, sda_e, scl_e, freq_e)
}

fn extract_dynamic_irq_args(args: &[CallArg], span: Span) -> (Expr, String) {
    let mut edge_expr = Expr::new(ExprKind::Literal(Literal::Int(1)), span);
    let mut handler = String::new();
    for a in args {
        match a.name.as_deref() {
            Some("trigger") => {
                edge_expr = parse_mpy_irq_trigger_expr(&a.value, span);
            }
            Some("handler") => {
                handler = extract_irq_handler_name(&a.value);
            }
            _ => {
                if let ExprKind::Field { base, field } = &a.value.kind
                    && matches!(&base.kind, ExprKind::Ident(n) if n == "Pin")
                    && field.starts_with("IRQ_")
                {
                    edge_expr = parse_mpy_irq_trigger_expr(&a.value, span);
                } else if handler.is_empty() {
                    let candidate = extract_irq_handler_name(&a.value);
                    if !candidate.is_empty() {
                        handler = candidate;
                    }
                }
            }
        }
    }
    (edge_expr, handler)
}

fn parse_mpy_irq_trigger_expr(expr: &Expr, span: Span) -> Expr {
    if let ExprKind::Binary {
        op: BinaryOp::BitOr,
        ..
    } = &expr.kind
    {
        return Expr::new(ExprKind::Literal(Literal::Int(2)), span);
    }
    if let ExprKind::Field { field, .. } = &expr.kind {
        let code = match field.as_str() {
            "IRQ_FALLING" => 0_i128,
            "IRQ_CHANGE" => 2_i128,
            _ => 1_i128,
        };
        return Expr::new(ExprKind::Literal(Literal::Int(code)), span);
    }
    expr.clone()
}

fn extract_irq_handler_name(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Field { field, .. } => field.clone(),
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Literal(Literal::String(s)) => s.clone(),
        ExprKind::Literal(_)
        | ExprKind::Index { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Foreign { .. } => String::new(),
    }
}

fn simplify_pin_bool_arg(expr: Expr) -> Expr {
    let sp = expr.span;
    match expr.kind {
        ExprKind::Literal(Literal::Int(0)) => {
            Expr::new(ExprKind::Literal(Literal::Bool(false)), sp)
        }
        ExprKind::Literal(Literal::Int(1)) => Expr::new(ExprKind::Literal(Literal::Bool(true)), sp),
        ExprKind::Call {
            ref callee,
            ref args,
        } if callee == "SEL" && args.len() == 3 => {
            if let (Some(cond_a), Some(else_a), Some(then_a)) =
                (args.first(), args.get(1), args.get(2))
            {
                if matches!(else_a.value.kind, ExprKind::Literal(Literal::Int(0)))
                    && matches!(then_a.value.kind, ExprKind::Literal(Literal::Int(1)))
                {
                    return cond_a.value.clone();
                }
                if matches!(else_a.value.kind, ExprKind::Literal(Literal::Int(1)))
                    && matches!(then_a.value.kind, ExprKind::Literal(Literal::Int(0)))
                {
                    return Expr::new(
                        ExprKind::Unary {
                            op: UnaryOp::Not,
                            operand: Box::new(cond_a.value.clone()),
                        },
                        sp,
                    );
                }
            }
            expr
        }
        ExprKind::Literal(_)
        | ExprKind::Ident(_)
        | ExprKind::Field { .. }
        | ExprKind::Index { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Foreign { .. } => expr,
    }
}

fn expr_syntactically_float(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Literal(Literal::Float(_)) => true,
        ExprKind::Call { callee, .. } => matches!(
            callee.as_str(),
            "DINT_TO_REAL" | "TO_REAL" | "SIN" | "COS" | "TAN" | "SQRT" | "EXP" | "LN"
        ),
        ExprKind::Binary { left, right, .. } => {
            expr_syntactically_float(left) || expr_syntactically_float(right)
        }
        ExprKind::Unary { operand, .. } => expr_syntactically_float(operand),
        ExprKind::Literal(_)
        | ExprKind::Ident(_)
        | ExprKind::Field { .. }
        | ExprKind::Index { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Foreign { .. } => false,
    }
}

fn promote_expr_to_real(expr: Expr) -> Expr {
    if expr_syntactically_float(&expr) {
        return expr;
    }
    let sp = expr.span;
    if let ExprKind::Literal(Literal::Int(n)) = expr.kind {
        return Expr::new(ExprKind::Literal(Literal::Float(n as f64)), sp);
    }
    Expr::new(
        ExprKind::Call {
            callee: "TO_REAL".to_owned(),
            args: vec![CallArg {
                name: None,
                span: sp,
                value: expr,
            }],
        },
        sp,
    )
}

fn is_real_type(ty: &TypeRef) -> bool {
    matches!(
        ty,
        TypeRef::Scalar {
            ty: ScalarType::Real | ScalarType::Lreal
        }
    )
}

fn is_signed_int_type(ty: &TypeRef) -> bool {
    matches!(
        ty,
        TypeRef::Scalar {
            ty: ScalarType::Sint | ScalarType::Int | ScalarType::Dint | ScalarType::Lint
        }
    )
}

fn is_any_int_type(ty: &TypeRef) -> bool {
    matches!(
        ty,
        TypeRef::Scalar {
            ty: ScalarType::Sint
                | ScalarType::Int
                | ScalarType::Dint
                | ScalarType::Lint
                | ScalarType::Usint
                | ScalarType::Uint
                | ScalarType::Udint
                | ScalarType::Ulint
        }
    )
}

fn wrap_dint_to_real(expr: Expr) -> Expr {
    let sp = expr.span;
    if let ExprKind::Literal(Literal::Int(n)) = expr.kind {
        return Expr::new(ExprKind::Literal(Literal::Float(n as f64)), sp);
    }
    Expr::new(
        ExprKind::Call {
            callee: "DINT_TO_REAL".to_owned(),
            args: vec![CallArg {
                name: None,
                span: sp,
                value: expr,
            }],
        },
        sp,
    )
}

fn wrap_to_udint(expr: Expr) -> Expr {
    let sp = expr.span;
    if matches!(expr.kind, ExprKind::Literal(Literal::Int(_))) {
        return expr;
    }
    if let ExprKind::Call { callee, mut args } = expr.kind {
        if callee == "TO_DINT" && args.len() == 1 {
            return Expr::new(
                ExprKind::Call {
                    callee: "TO_UDINT".to_owned(),
                    args,
                },
                sp,
            );
        }
        return Expr::new(
            ExprKind::Call {
                callee: "TO_UDINT".to_owned(),
                args: vec![CallArg {
                    name: None,
                    span: sp,
                    value: Expr::new(
                        ExprKind::Call {
                            callee,
                            args: std::mem::take(&mut args),
                        },
                        sp,
                    ),
                }],
            },
            sp,
        );
    }
    Expr::new(
        ExprKind::Call {
            callee: "TO_UDINT".to_owned(),
            args: vec![CallArg {
                name: None,
                span: sp,
                value: expr,
            }],
        },
        sp,
    )
}

fn contextualize_time_literal(value: &mut Expr) {
    let micros = if let ExprKind::Literal(Literal::Int(n)) = value.kind {
        Some(n)
    } else if let ExprKind::Unary {
        op: UnaryOp::Neg,
        operand,
    } = &value.kind
        && let ExprKind::Literal(Literal::Int(n)) = operand.kind
    {
        n.checked_neg()
    } else {
        None
    };
    if let Some(us) = micros.and_then(|n| i64::try_from(n).ok()) {
        value.kind = ExprKind::Literal(Literal::TimeUs(us));
    }
}

fn coerce_mixed_numeric_stmts(
    stmts: &mut [Stmt],
    env: &BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Assign { target, value } => {
                coerce_mixed_numeric_expr(value, env, default_int.clone());
                if let LValue::Var { name, .. } = target
                    && env.get(name) == Some(&TypeRef::scalar(ScalarType::Time))
                {
                    contextualize_time_literal(value);
                }
            }
            StmtKind::Call { callee, args } => {
                for a in args.iter_mut() {
                    coerce_mixed_numeric_expr(&mut a.value, env, default_int.clone());
                }
                if let Some(TypeRef::Fb { fb_kind }) = env.get(callee)
                    && args.iter().all(|arg| arg.name.is_some())
                {
                    let instance = LValue::Var {
                        name: callee.clone(),
                        span: stmt.span,
                    };
                    let inputs = std::mem::take(args)
                        .into_iter()
                        .filter_map(|arg| {
                            let name = arg.name?;
                            let mut value = arg.value;
                            if name == "PT"
                                && matches!(fb_kind, FbKind::Ton | FbKind::Tof | FbKind::Tp)
                            {
                                contextualize_time_literal(&mut value);
                            }
                            Some((name, value))
                        })
                        .collect();
                    stmt.kind = StmtKind::FbInvoke { instance, inputs };
                    continue;
                }
                if matches!(callee.as_str(), "DIGITAL_WRITE" | "PULSE_IN_US")
                    && let Some(val_arg) = args.get_mut(1)
                {
                    let vt = infer_expr_type_with_env(&val_arg.value, env, default_int.clone());
                    if vt != TypeRef::scalar(ScalarType::Bool) {
                        let sp = val_arg.value.span;
                        let inner = std::mem::replace(
                            &mut val_arg.value,
                            Expr::new(ExprKind::Literal(Literal::Bool(false)), sp),
                        );
                        val_arg.value = Expr::new(
                            ExprKind::Call {
                                callee: "TO_BOOL".to_owned(),
                                args: vec![CallArg {
                                    name: None,
                                    span: sp,
                                    value: inner,
                                }],
                            },
                            sp,
                        );
                    }
                }
            }
            StmtKind::MethodCall { args, .. } => {
                for a in args.iter_mut() {
                    coerce_mixed_numeric_expr(&mut a.value, env, default_int.clone());
                }
            }
            StmtKind::FbInvoke { inputs, .. } => {
                for (_, v) in inputs.iter_mut() {
                    coerce_mixed_numeric_expr(v, env, default_int.clone());
                }
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                coerce_mixed_numeric_expr(condition, env, default_int.clone());
                coerce_int_cond_to_bool(condition, env, default_int.clone());
                coerce_mixed_numeric_stmts(then_body, env, default_int.clone());
                for arm in elif_arms.iter_mut() {
                    coerce_mixed_numeric_expr(&mut arm.condition, env, default_int.clone());
                    coerce_int_cond_to_bool(&mut arm.condition, env, default_int.clone());
                    coerce_mixed_numeric_stmts(&mut arm.body, env, default_int.clone());
                }
                coerce_mixed_numeric_stmts(else_body, env, default_int.clone());
            }
            StmtKind::While { condition, body } => {
                coerce_mixed_numeric_expr(condition, env, default_int.clone());
                coerce_int_cond_to_bool(condition, env, default_int.clone());
                coerce_mixed_numeric_stmts(body, env, default_int.clone());
            }
            StmtKind::For {
                from,
                to,
                step,
                body,
                ..
            } => {
                coerce_mixed_numeric_expr(from, env, default_int.clone());
                coerce_mixed_numeric_expr(to, env, default_int.clone());
                coerce_mixed_numeric_expr(step, env, default_int.clone());
                coerce_mixed_numeric_stmts(body, env, default_int.clone());
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                coerce_mixed_numeric_expr(scrutinee, env, default_int.clone());
                for c in cases.iter_mut() {
                    coerce_mixed_numeric_stmts(&mut c.body, env, default_int.clone());
                }
                if let Some(d) = default {
                    coerce_mixed_numeric_stmts(d, env, default_int.clone());
                }
            }
            StmtKind::Return { value: Some(v) } => {
                coerce_mixed_numeric_expr(v, env, default_int.clone());
            }
            StmtKind::Return { value: None }
            | StmtKind::Wait { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn coerce_mixed_numeric_expr(
    expr: &mut Expr,
    env: &BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) {
    match &mut expr.kind {
        ExprKind::Unary { op, operand } => {
            coerce_mixed_numeric_expr(operand, env, default_int.clone());
            if *op == UnaryOp::Not {
                coerce_int_cond_to_bool(operand, env, default_int);
            }
        }
        ExprKind::Index { base, index } => {
            coerce_mixed_numeric_expr(base, env, default_int.clone());
            coerce_mixed_numeric_expr(index, env, default_int);
        }
        ExprKind::Field { base, .. } => {
            coerce_mixed_numeric_expr(base, env, default_int);
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            coerce_mixed_numeric_expr(receiver, env, default_int.clone());
            for a in args.iter_mut() {
                coerce_mixed_numeric_expr(&mut a.value, env, default_int.clone());
            }
        }
        ExprKind::Call { callee, args } => {
            for a in args.iter_mut() {
                coerce_mixed_numeric_expr(&mut a.value, env, default_int.clone());
            }
            if callee == DEFAULT_TEXT_FORMAT
                && let Some(arg) = args.first()
            {
                let ty = infer_expr_type_with_env(&arg.value, env, default_int.clone());
                if matches!(
                    ty,
                    TypeRef::Scalar {
                        ty: ScalarType::String { .. }
                    }
                ) {
                    *expr = arg.value.clone();
                } else if ty == TypeRef::scalar(ScalarType::Bool) {
                    let span = expr.span;
                    *callee = "SEL".to_owned();
                    for value in ["False", "True"] {
                        args.push(CallArg {
                            name: None,
                            span,
                            value: string_expr(value.to_owned(), span),
                        });
                    }
                } else {
                    *callee = "INT_TO_STR_PAD".to_owned();
                    let span = expr.span;
                    args.push(CallArg {
                        name: None,
                        span,
                        value: Expr::new(ExprKind::Literal(Literal::Int(0)), span),
                    });
                }
                return;
            }
            if callee == "TO_REAL"
                && args.len() == 1
                && let Some(arg0) = args.first()
            {
                let inner_ty = infer_expr_type_with_env(&arg0.value, env, default_int.clone());
                if is_real_type(&inner_ty) {
                    let unwrapped = arg0.value.clone();
                    *expr = unwrapped;
                    return;
                }
                if let ExprKind::Literal(Literal::Int(n)) = arg0.value.kind {
                    *expr = Expr::new(ExprKind::Literal(Literal::Float(n as f64)), expr.span);
                    return;
                }
                *callee = "DINT_TO_REAL".to_owned();
                return;
            }
            if matches!(callee.as_str(), "DIGITAL_WRITE" | "PULSE_IN_US")
                && let Some(val_arg) = args.get_mut(1)
            {
                let vt = infer_expr_type_with_env(&val_arg.value, env, default_int);
                if vt != TypeRef::scalar(ScalarType::Bool) {
                    let sp = val_arg.value.span;
                    let inner = std::mem::replace(
                        &mut val_arg.value,
                        Expr::new(ExprKind::Literal(Literal::Bool(false)), sp),
                    );
                    val_arg.value = Expr::new(
                        ExprKind::Call {
                            callee: "TO_BOOL".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                span: sp,
                                value: inner,
                            }],
                        },
                        sp,
                    );
                }
            }
        }
        ExprKind::Binary { op, left, right } => {
            coerce_mixed_numeric_expr(left, env, default_int.clone());
            coerce_mixed_numeric_expr(right, env, default_int.clone());
            if matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Xor) {
                coerce_int_cond_to_bool(left, env, default_int.clone());
                coerce_int_cond_to_bool(right, env, default_int);
                return;
            }
            let mut lt = infer_expr_type_with_env(left, env, default_int.clone());
            let mut rt = infer_expr_type_with_env(right, env, default_int.clone());
            if matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Gt
                    | BinaryOp::Ge
                    | BinaryOp::Lt
                    | BinaryOp::Le
            ) {
                if lt == TypeRef::scalar(ScalarType::Time) {
                    contextualize_time_literal(right);
                } else if rt == TypeRef::scalar(ScalarType::Time) {
                    contextualize_time_literal(left);
                }
            }
            if *op == BinaryOp::BitXor && lt == TypeRef::scalar(ScalarType::Bool) && rt == lt {
                *op = BinaryOp::Xor;
                return;
            }
            // String concatenation `a + b` -> `STR_CONCAT(a, b)`
            if *op == BinaryOp::Add
                && matches!(
                    lt,
                    TypeRef::Scalar {
                        ty: ScalarType::String { .. }
                    }
                )
                && matches!(
                    rt,
                    TypeRef::Scalar {
                        ty: ScalarType::String { .. }
                    }
                )
            {
                let sp = expr.span;
                let dummy = Expr::new(ExprKind::Literal(Literal::String(String::new())), sp);
                let l_val = std::mem::replace(left.as_mut(), dummy.clone());
                let r_val = std::mem::replace(right.as_mut(), dummy);
                *expr = Expr::new(
                    ExprKind::Call {
                        callee: "STR_CONCAT".to_owned(),
                        args: vec![
                            CallArg {
                                name: None,
                                span: l_val.span,
                                value: l_val,
                            },
                            CallArg {
                                name: None,
                                span: r_val.span,
                                value: r_val,
                            },
                        ],
                    },
                    sp,
                );
                return;
            }
            // Coerce BOOL operands in bitwise/shift/arithmetic ops (`self.backlight << 3` -> `TO_DINT(THIS.backlight) << 3`)
            let is_int_or_bit_op = matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::FloorDiv
                    | BinaryOp::FloorMod
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
            );
            if is_int_or_bit_op {
                if lt == TypeRef::scalar(ScalarType::Bool) {
                    let dummy = Expr::new(ExprKind::Literal(Literal::Int(0)), left.span);
                    let l_val = std::mem::replace(left.as_mut(), dummy);
                    **left = wrap_to_dint(l_val);
                    lt = TypeRef::scalar(default_int.clone());
                }
                if rt == TypeRef::scalar(ScalarType::Bool) {
                    let dummy = Expr::new(ExprKind::Literal(Literal::Int(0)), right.span);
                    let r_val = std::mem::replace(right.as_mut(), dummy);
                    **right = wrap_to_dint(r_val);
                    rt = TypeRef::scalar(default_int);
                }
            }
            let is_numeric_op = matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
            );
            if is_numeric_op {
                if is_real_type(&lt) && is_any_int_type(&rt) {
                    let dummy = Expr::new(ExprKind::Literal(Literal::Float(0.0)), right.span);
                    let r_val = std::mem::replace(right.as_mut(), dummy);
                    **right = wrap_dint_to_real(r_val);
                } else if is_any_int_type(&lt) && is_real_type(&rt) {
                    let dummy = Expr::new(ExprKind::Literal(Literal::Float(0.0)), left.span);
                    let l_val = std::mem::replace(left.as_mut(), dummy);
                    **left = wrap_dint_to_real(l_val);
                } else if lt == TypeRef::scalar(ScalarType::Udint) && is_signed_int_type(&rt) {
                    let dummy = Expr::new(ExprKind::Literal(Literal::Int(0)), right.span);
                    let r_val = std::mem::replace(right.as_mut(), dummy);
                    **right = wrap_to_udint(r_val);
                } else if is_signed_int_type(&lt) && rt == TypeRef::scalar(ScalarType::Udint) {
                    let dummy = Expr::new(ExprKind::Literal(Literal::Int(0)), left.span);
                    let l_val = std::mem::replace(left.as_mut(), dummy);
                    **left = wrap_to_udint(l_val);
                }
            }
        }
        ExprKind::Literal(_) | ExprKind::Ident(_) | ExprKind::Foreign { .. } => {}
    }
}

fn wrap_to_dint(expr: Expr) -> Expr {
    let sp = expr.span;
    Expr::new(
        ExprKind::Call {
            callee: "TO_DINT".to_owned(),
            args: vec![CallArg {
                name: None,
                span: sp,
                value: expr,
            }],
        },
        sp,
    )
}

fn coerce_int_cond_to_bool(
    expr: &mut Expr,
    env: &BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) {
    let ty = infer_expr_type_with_env(expr, env, default_int);
    if is_any_int_type(&ty) {
        let sp = expr.span;
        let inner = std::mem::replace(expr, Expr::new(ExprKind::Literal(Literal::Bool(false)), sp));
        *expr = Expr::new(
            ExprKind::Binary {
                op: BinaryOp::Ne,
                left: Box::new(inner),
                right: Box::new(Expr::new(ExprKind::Literal(Literal::Int(0)), sp)),
            },
            sp,
        );
    }
}

fn extract_list_append_stmt(stmt: &Stmt) -> Option<(String, Expr)> {
    if let StmtKind::MethodCall {
        receiver: LValue::Var { name, .. },
        method,
        args,
    } = &stmt.kind
        && method == "append"
        && args.len() == 1
        && let Some(arg0) = args.first()
    {
        return Some((name.clone(), arg0.value.clone()));
    }
    None
}

fn collect_empty_list_vars(
    stmts: &[Stmt],
    out: &mut BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Assign {
                target: LValue::Var { name, .. },
                value:
                    Expr {
                        kind: ExprKind::Call { callee, .. },
                        ..
                    },
            } if callee == "__EMPTY_LIST" => {
                out.insert(name.clone(), TypeRef::scalar(default_int.clone()));
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_empty_list_vars(then_body, out, default_int.clone());
                for arm in elif_arms {
                    collect_empty_list_vars(&arm.body, out, default_int.clone());
                }
                collect_empty_list_vars(else_body, out, default_int.clone());
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_empty_list_vars(body, out, default_int.clone());
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_empty_list_vars(&c.body, out, default_int.clone());
                }
                if let Some(d) = default {
                    collect_empty_list_vars(d, out, default_int.clone());
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn list_has_real_append(
    stmts: &[Stmt],
    list_name: &str,
    env: &BTreeMap<String, TypeRef>,
    default_int: ScalarType,
) -> bool {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::MethodCall {
                receiver: LValue::Var { name, .. },
                method,
                args,
            } if name == list_name
                && method == "append"
                && args.len() == 1
                && let Some(arg0) = args.first() =>
            {
                let ty = infer_expr_type_with_env(&arg0.value, env, default_int.clone());
                if is_real_type(&ty) {
                    return true;
                }
            }
            StmtKind::Call { callee, args }
                if callee == "__LIST_TRY_APPEND"
                    && args.len() == 3
                    && matches!(
                        args.first().map(|a| &a.value.kind),
                        Some(ExprKind::Ident(n)) if n == list_name
                    ) =>
            {
                if let Some(a1) = args.get(1)
                    && is_real_type(&infer_expr_type_with_env(
                        &a1.value,
                        env,
                        default_int.clone(),
                    ))
                {
                    return true;
                }
                if let Some(a2) = args.get(2)
                    && is_real_type(&infer_expr_type_with_env(
                        &a2.value,
                        env,
                        default_int.clone(),
                    ))
                {
                    return true;
                }
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                if list_has_real_append(then_body, list_name, env, default_int.clone())
                    || elif_arms.iter().any(|arm| {
                        list_has_real_append(&arm.body, list_name, env, default_int.clone())
                    })
                    || list_has_real_append(else_body, list_name, env, default_int.clone())
                {
                    return true;
                }
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                if list_has_real_append(body, list_name, env, default_int.clone()) {
                    return true;
                }
            }
            StmtKind::Switch { cases, default, .. } => {
                if cases
                    .iter()
                    .any(|c| list_has_real_append(&c.body, list_name, env, default_int.clone()))
                    || default.as_ref().is_some_and(|d| {
                        list_has_real_append(d, list_name, env, default_int.clone())
                    })
                {
                    return true;
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
    false
}

fn rewrite_list_acc_expr(expr: &mut Expr, list_vars: &BTreeMap<String, TypeRef>) {
    if let ExprKind::Call { callee, args } = &expr.kind
        && args.len() == 1
        && let Some(Expr {
            kind: ExprKind::Ident(vname),
            ..
        }) = args.first().map(|a| &a.value)
        && list_vars.contains_key(vname)
    {
        if callee == "sum" {
            expr.kind = ExprKind::Ident(format!("_{vname}_sum"));
            return;
        }
        if matches!(callee.as_str(), "STR_LEN" | "len") {
            expr.kind = ExprKind::Ident(format!("_{vname}_cnt"));
            return;
        }
    }
    match &mut expr.kind {
        ExprKind::Unary { operand, .. } | ExprKind::Field { base: operand, .. } => {
            rewrite_list_acc_expr(operand, list_vars);
        }
        ExprKind::Index { base, index } => {
            rewrite_list_acc_expr(base, list_vars);
            rewrite_list_acc_expr(index, list_vars);
        }
        ExprKind::Binary { left, right, .. } => {
            rewrite_list_acc_expr(left, list_vars);
            rewrite_list_acc_expr(right, list_vars);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                rewrite_list_acc_expr(&mut a.value, list_vars);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            rewrite_list_acc_expr(receiver, list_vars);
            for a in args {
                rewrite_list_acc_expr(&mut a.value, list_vars);
            }
        }
        ExprKind::Literal(_) | ExprKind::Ident(_) | ExprKind::Foreign { .. } => {}
    }
}

/// Deterministically lowers Python `"prefix {:>3} suffix".format(arg0, ...)` into nested
/// `STR_CONCAT` and `INT_TO_STR_PAD` calls (`std.iec.string`).
fn lower_python_str_format(template: &str, args: &[CallArg], span: Span) -> Option<Expr> {
    let mut parts: Vec<Expr> = Vec::new();
    let mut lit_buf = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut idx = 0usize;
    let mut next_arg = 0usize;

    while let Some(&ch) = chars.get(idx) {
        if ch == '{' {
            if chars.get(idx.saturating_add(1)) == Some(&'{') {
                lit_buf.push('{');
                idx = idx.saturating_add(2);
                continue;
            }
            if !lit_buf.is_empty() {
                parts.push(Expr::new(
                    ExprKind::Literal(Literal::String(std::mem::take(&mut lit_buf))),
                    span,
                ));
            }
            let close_rel = chars
                .get(idx.saturating_add(1)..)?
                .iter()
                .position(|&c| c == '}')?;
            let spec_slice = chars.get(idx.saturating_add(1)..idx.saturating_add(1 + close_rel))?;
            let spec: String = spec_slice.iter().collect();
            idx = idx.saturating_add(close_rel + 2);

            let (arg_idx_str, fmt_spec) = match spec.split_once(':') {
                Some((a, f)) => (a.trim(), f.trim()),
                None => (spec.trim(), ""),
            };
            let arg_idx = if arg_idx_str.is_empty() {
                let i = next_arg;
                next_arg = next_arg.saturating_add(1);
                i
            } else {
                arg_idx_str.parse::<usize>().ok()?
            };
            let arg = args.get(arg_idx)?;
            let width = if fmt_spec.is_empty() || fmt_spec == "d" {
                0
            } else {
                let digits = fmt_spec.strip_prefix('>').unwrap_or(fmt_spec);
                let digits = digits.strip_suffix('d').unwrap_or(digits);
                if digits.is_empty()
                    || digits.starts_with('0')
                    || !digits.bytes().all(|b| b.is_ascii_digit())
                {
                    return None;
                }
                digits.parse::<u8>().ok().map(i128::from)?
            };
            let formatted = if fmt_spec.is_empty() {
                format_default(arg, span)
            } else {
                Expr::new(
                    ExprKind::Call {
                        callee: "INT_TO_STR_PAD".to_owned(),
                        args: vec![
                            arg.clone(),
                            CallArg {
                                name: None,
                                span,
                                value: Expr::new(ExprKind::Literal(Literal::Int(width)), span),
                            },
                        ],
                    },
                    span,
                )
            };
            parts.push(formatted);
        } else if ch == '}' {
            if chars.get(idx.saturating_add(1)) == Some(&'}') {
                lit_buf.push('}');
                idx = idx.saturating_add(2);
                continue;
            }
            return None;
        } else {
            lit_buf.push(ch);
            idx = idx.saturating_add(1);
        }
    }
    if !lit_buf.is_empty() {
        parts.push(Expr::new(ExprKind::Literal(Literal::String(lit_buf)), span));
    }
    Some(join_string_parts(parts, span))
}

const DEFAULT_TEXT_FORMAT: &str = "<micropython default format>";

fn positional_arg(value: Expr) -> CallArg {
    CallArg {
        name: None,
        span: value.span,
        value,
    }
}

fn call_expr(callee: &str, values: impl IntoIterator<Item = Expr>, span: Span) -> Expr {
    Expr::new(
        ExprKind::Call {
            callee: callee.to_owned(),
            args: values
                .into_iter()
                .map(|value| CallArg {
                    name: None,
                    span: value.span,
                    value,
                })
                .collect(),
        },
        span,
    )
}

// MicroPython's default 30-bit tick ring. Perform signed subtraction only
// after masking the wrapping unsigned difference into the representable range.
fn lower_tick_operation(operation: &str, args: Vec<CallArg>, span: Span) -> Expr {
    const HALF_PERIOD: i128 = 1 << 29;
    const MASK: i128 = (1 << 30) - 1;
    let int = |value| Expr::new(ExprKind::Literal(Literal::Int(value)), span);
    let convert = |kind, value| call_expr(kind, [value], span);
    let mask_dint = |arg: CallArg| {
        let value = convert("TO_DINT", arg.value);
        binary_expr(BinaryOp::BitAnd, value, int(MASK), span)
    };
    if operation == "ticks_add" {
        let mut values = args.into_iter().map(mask_dint);
        if let (Some(tick), Some(delta)) = (values.next(), values.next()) {
            let sum = binary_expr(BinaryOp::Add, tick, delta, span);
            return binary_expr(BinaryOp::BitAnd, sum, int(MASK), span);
        }
    } else {
        let wrapped = call_expr(
            "TIME_DIFF",
            args.into_iter().map(|arg| convert("TO_UDINT", arg.value)),
            span,
        );
        let low = binary_expr(BinaryOp::BitAnd, wrapped, int(MASK), span);
        let signed = binary_expr(
            BinaryOp::BitXor,
            convert("TO_DINT", low),
            int(HALF_PERIOD),
            span,
        );
        return binary_expr(BinaryOp::Sub, signed, int(HALF_PERIOD), span);
    }
    int(0)
}

fn pin_config(pin: Expr, mode: i128, pull: i128, span: Span) -> StmtKind {
    StmtKind::Call {
        callee: "PIN_CONFIG".to_owned(),
        args: [
            pin,
            Expr::new(ExprKind::Literal(Literal::Int(mode)), span),
            Expr::new(ExprKind::Literal(Literal::Int(pull)), span),
        ]
        .into_iter()
        .map(|value| CallArg {
            name: None,
            span: value.span,
            value,
        })
        .collect(),
    }
}

fn binary_expr(op: BinaryOp, left: Expr, right: Expr, span: Span) -> Expr {
    Expr::new(
        ExprKind::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        },
        span,
    )
}

fn string_expr(text: String, span: Span) -> Expr {
    Expr::new(ExprKind::Literal(Literal::String(text)), span)
}

fn format_default(arg: &CallArg, span: Span) -> Expr {
    if matches!(arg.value.kind, ExprKind::Literal(Literal::String(_))) {
        return arg.value.clone();
    }
    Expr::new(
        ExprKind::Call {
            callee: DEFAULT_TEXT_FORMAT.to_owned(),
            args: vec![arg.clone()],
        },
        span,
    )
}

fn join_string_parts(parts: Vec<Expr>, span: Span) -> Expr {
    let mut iter = parts.into_iter();
    let mut acc = iter
        .next()
        .unwrap_or_else(|| Expr::new(ExprKind::Literal(Literal::String(String::new())), span));
    for part in iter {
        acc = Expr::new(
            ExprKind::Call {
                callee: "STR_CONCAT".to_owned(),
                args: vec![
                    CallArg {
                        name: None,
                        span: acc.span,
                        value: acc,
                    },
                    CallArg {
                        name: None,
                        span: part.span,
                        value: part,
                    },
                ],
            },
            span,
        );
    }
    acc
}

fn collect_bare_var_assigns(stmts: &[Stmt], out: &mut Vec<(String, Span, Expr)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Assign {
                target: LValue::Var { name, span },
                value,
            } => {
                out.push((name.clone(), *span, value.clone()));
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                collect_bare_var_assigns(then_body, out);
                for arm in elif_arms {
                    collect_bare_var_assigns(&arm.body, out);
                }
                collect_bare_var_assigns(else_body, out);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_bare_var_assigns(body, out);
            }
            StmtKind::Switch { cases, default, .. } => {
                for c in cases {
                    collect_bare_var_assigns(&c.body, out);
                }
                if let Some(d) = default {
                    collect_bare_var_assigns(d, out);
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::MethodCall { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Return { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

/// Rename a module binding without touching local shadows, attribute names,
/// keyword labels, or the source retained in Python-only declarations.
pub(crate) fn rename_global(program: &mut BoardProgram, from: &str, to: &str) {
    for decl in &mut program.data {
        if decl.name == from {
            decl.name = to.to_owned();
        }
        if let Some(init) = &mut decl.initial {
            rewrite_ident_in_expr(init, from, to);
        }
    }
    for pou in &mut program.pous {
        if pou.params.iter().any(|p| p.name == from) || pou.locals.iter().any(|l| l.name == from) {
            continue;
        }
        for local in &mut pou.locals {
            if let Some(init) = &mut local.initial {
                rewrite_ident_in_expr(init, from, to);
            }
        }
        if let PouBody::Statements(body) = &mut pou.body {
            rewrite_ident_in_stmts(body, from, to);
        }
    }
}

fn rewrite_ident_in_stmts(stmts: &mut [Stmt], from: &str, to: &str) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Assign { target, value } => {
                rewrite_ident_in_lvalue(target, from, to);
                rewrite_ident_in_expr(value, from, to);
            }
            StmtKind::Call { args, .. } => {
                for a in args {
                    rewrite_ident_in_expr(&mut a.value, from, to);
                }
            }
            StmtKind::MethodCall { receiver, args, .. } => {
                rewrite_ident_in_lvalue(receiver, from, to);
                for a in args {
                    rewrite_ident_in_expr(&mut a.value, from, to);
                }
            }
            StmtKind::FbInvoke { instance, inputs } => {
                rewrite_ident_in_lvalue(instance, from, to);
                for (_, v) in inputs {
                    rewrite_ident_in_expr(v, from, to);
                }
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                rewrite_ident_in_expr(condition, from, to);
                rewrite_ident_in_stmts(then_body, from, to);
                for arm in elif_arms {
                    rewrite_ident_in_expr(&mut arm.condition, from, to);
                    rewrite_ident_in_stmts(&mut arm.body, from, to);
                }
                rewrite_ident_in_stmts(else_body, from, to);
            }
            StmtKind::While { condition, body } => {
                rewrite_ident_in_expr(condition, from, to);
                rewrite_ident_in_stmts(body, from, to);
            }
            StmtKind::For {
                from: f,
                to: t,
                step,
                body,
                ..
            } => {
                rewrite_ident_in_expr(f, from, to);
                rewrite_ident_in_expr(t, from, to);
                rewrite_ident_in_expr(step, from, to);
                rewrite_ident_in_stmts(body, from, to);
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                rewrite_ident_in_expr(scrutinee, from, to);
                for c in cases {
                    rewrite_ident_in_stmts(&mut c.body, from, to);
                }
                if let Some(d) = default {
                    rewrite_ident_in_stmts(d, from, to);
                }
            }
            StmtKind::Return { value: Some(v) } => rewrite_ident_in_expr(v, from, to),
            StmtKind::Wait { duration } => rewrite_ident_in_expr(duration, from, to),
            StmtKind::Return { value: None }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn rewrite_ident_in_lvalue(lv: &mut LValue, from: &str, to: &str) {
    match lv {
        LValue::Var { name, .. } => {
            if name == from {
                *name = to.to_owned();
            }
        }
        LValue::Field { base, .. } => rewrite_ident_in_lvalue(base, from, to),
        LValue::Index { base, index, .. } => {
            rewrite_ident_in_lvalue(base, from, to);
            rewrite_ident_in_expr(index, from, to);
        }
    }
}

fn rewrite_ident_in_expr(expr: &mut Expr, from: &str, to: &str) {
    match &mut expr.kind {
        ExprKind::Ident(name) => {
            if name == from {
                *name = to.to_owned();
            }
        }
        ExprKind::Field { base, .. } => rewrite_ident_in_expr(base, from, to),
        ExprKind::Index { base, index } => {
            rewrite_ident_in_expr(base, from, to);
            rewrite_ident_in_expr(index, from, to);
        }
        ExprKind::Unary { operand, .. } => rewrite_ident_in_expr(operand, from, to),
        ExprKind::Binary { left, right, .. } => {
            rewrite_ident_in_expr(left, from, to);
            rewrite_ident_in_expr(right, from, to);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                rewrite_ident_in_expr(&mut a.value, from, to);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            rewrite_ident_in_expr(receiver, from, to);
            for a in args {
                rewrite_ident_in_expr(&mut a.value, from, to);
            }
        }
        ExprKind::Literal(_) | ExprKind::Foreign { .. } => {}
    }
}
