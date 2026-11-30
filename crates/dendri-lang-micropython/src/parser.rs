//! Recursive-descent + Pratt parser & semantic lowering for MicroPython Wave 2
//! (`docs/lbc/micropython.md`, `04-frontends-visual-and-sync.md`).

use crate::board_pins::{
    default_analog_range, default_mpy_adc_u16_codec_id, default_mpy_pwm_u16_codec_id,
    default_raw_adc_codec_id, is_known_port, resolve_pin_from_int, resolve_pin_from_str,
    supports_analog_in, supports_digital_out, supports_pull, supports_pwm,
};
use crate::lexer::{Token, TokenKind, lex_micropython};
use dendri_ast::{
    AccessModifier, BinaryOp, BoardPresentation, BoardProgram, CallArg, Comment, CommentAnchor,
    CommentOrigin, CommentPlacement, DataDecl, ElifArm, EnumVariant, Expr, ExprKind, FbKind,
    ForeignFidelity, HardwareBinding, HardwareKind, InterruptEdge, LValue, Literal,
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

/// Cross-module type names made visible when parsing multi-file MicroPython projects.
#[derive(Debug, Clone, Default)]
pub(crate) struct ExternalMpyTypes {
    pub ifaces: BTreeSet<String>,
    pub fbs: BTreeSet<String>,
    pub structs: BTreeSet<String>,
    pub enums: BTreeSet<String>,
}

/// Parses MicroPython source text into a validated [`BoardProgramBundle`] (ASL IR + verbatim comments).
pub(crate) fn parse_micropython(
    src: &str,
    ctx: &BoardContext,
) -> FrontendResult<BoardProgramBundle> {
    let empty_mods = BTreeMap::new();
    let empty_ext = ExternalMpyTypes::default();
    parse_micropython_with_context(src, ctx, &empty_mods, &empty_ext)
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
    /// Raw import lines recorded in case the file contains `TypeDecl::Foreign` blocks
    /// that rely on exact Python imports (`from machine import I2C, Pin`, `import board`, etc.).
    deferred_imports: Vec<(String, String, Span)>,
    hardware: Vec<HardwareBinding>,
    hw_by_label: BTreeMap<String, HardwareKind>,
    hw_pin_by_label: BTreeMap<String, String>,
    used_pins: BTreeMap<String, Span>,
    types: Vec<TypeDecl>,
    fb_names: BTreeSet<String>,
    struct_names: BTreeSet<String>,
    enum_names: BTreeSet<String>,
    iface_names: BTreeSet<String>,
    data: Vec<DataDecl>,
    pous: Vec<Pou>,
    comments: Vec<Comment>,
    pending_irqs: Vec<PendingIrq>,
    in_method_owner: Option<String>,
    in_loop_depth: usize,
}

impl<'a> MpyParser<'a> {
    fn new(
        src: &'a str,
        tokens: Vec<Token>,
        raw_comments: Vec<RawComment>,
        ctx: &'a BoardContext,
        local_modules: &'a BTreeMap<String, String>,
        external_types: &ExternalMpyTypes,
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
            deferred_imports: Vec::new(),
            hardware: Vec::new(),
            hw_by_label: BTreeMap::new(),
            hw_pin_by_label: BTreeMap::new(),
            used_pins: BTreeMap::new(),
            types: Vec::new(),
            fb_names: external_types.fbs.clone(),
            struct_names: external_types.structs.clone(),
            enum_names: external_types.enums.clone(),
            iface_names: external_types.ifaces.clone(),
            data: Vec::new(),
            pous: Vec::new(),
            comments: Vec::new(),
            pending_irqs: Vec::new(),
            in_method_owner: None,
            in_loop_depth: 0,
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

    fn expect(&mut self, expected: &TokenKind, what: &str) -> Span {
        if &self.peek().kind == expected {
            self.bump().span
        } else {
            let span = self.peek().span;
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                span,
                format!("expected {what}, found `{:?}`", self.peek().kind),
            );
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
            if matches!(start_tok.kind, TokenKind::KwFrom | TokenKind::KwImport) {
                self.parse_import();
            } else if matches!(start_tok.kind, TokenKind::At) {
                self.parse_decorated_item();
            } else if matches!(start_tok.kind, TokenKind::KwClass) {
                self.parse_class_decl(false);
            } else if matches!(start_tok.kind, TokenKind::KwDef) {
                self.parse_top_level_def();
            } else if matches!(
                start_tok.kind,
                TokenKind::KwWhile | TokenKind::KwIf | TokenKind::KwFor
            ) {
                self.parse_top_level_compound_foreign();
            } else if let TokenKind::Ident(ref kw) = start_tok.kind
                && matches!(kw.as_str(), "try" | "with")
            {
                self.parse_top_level_compound_foreign();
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
        }

        // If the module/file relies on verbatim MicroPython `Foreign` declarations
        // (e.g., driver classes, I2C/PWM inside `__init__`, `while True:` scripts),
        // prepend any deferred original `import` / `from ... import ...` lines so
        // re-emitting produces immediately runnable MicroPython without dropping imports.
        let has_foreign_types = self
            .types
            .iter()
            .any(|td| matches!(td, TypeDecl::Foreign { .. }));
        if has_foreign_types && !self.deferred_imports.is_empty() {
            let has_top_hw = !self.hardware.is_empty();
            let deferred = std::mem::take(&mut self.deferred_imports);
            let mut prefix_types = Vec::with_capacity(deferred.len());
            for (name, text, span) in deferred {
                // Avoid duplicating `from machine import Pin/ADC/PWM` when top-level
                // hardware bindings already cause the emitter to synthesize it.
                if has_top_hw
                    && name == "import_machine"
                    && !text.contains("I2C")
                    && !text.contains("time_pulse_us")
                {
                    continue;
                }
                let id = self.fresh_id();
                prefix_types.push(TypeDecl::Foreign {
                    id,
                    name: Some(name),
                    language: LanguageId::Micropython.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                    span,
                });
            }
            prefix_types.append(&mut self.types);
            self.types = prefix_types;
        }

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
            // Optional leading relative dots (`from .base import Valve`)
            let mut leading_dots = 0usize;
            while self.eat(&TokenKind::Dot) {
                leading_dots = leading_dots.saturating_add(1);
            }
            let (module, mut last_span) = if matches!(self.peek().kind, TokenKind::KwImport) {
                (String::new(), start_tok.span)
            } else {
                self.parse_dotted_ident("module")
            };
            let _ = self.expect(&TokenKind::KwImport, "`import`");
            let has_parens = self.eat(&TokenKind::LParen);
            let mut has_alias = false;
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
                    let _ = sym;
                    if self.eat(&TokenKind::KwAs) {
                        has_alias = true;
                        let (_, alias_sp) = self.expect_ident("alias");
                        last_span = alias_sp;
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            if has_parens {
                last_span = self.expect(&TokenKind::RParen, "`)`");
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
                match module.as_str() {
                    "machine" | "time" => {
                        self.imports.insert("std.mpy.*".to_owned());
                        self.deferred_imports.push((foreign_name, raw_text, span));
                        return;
                    }
                    "math" | "typing" | "dataclasses" | "enum" => {
                        self.deferred_imports.push((foreign_name, raw_text, span));
                        return;
                    }
                    _ => {}
                }
            }
            if let Some(resolved_mod) = self.local_modules.get(&module).cloned() {
                self.imports.insert(format!("project.{resolved_mod}"));
                if has_alias {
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
                } else {
                    self.deferred_imports.push((foreign_name, raw_text, span));
                }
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
                name: Some(foreign_name),
                language: LanguageId::Micropython.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text: raw_text,
                pack_hint: None,
                span,
            });
        } else if self.eat(&TokenKind::KwImport) {
            let (module, mut last_span) = self.parse_dotted_ident("module");
            let mut has_alias = false;
            if self.eat(&TokenKind::KwAs) {
                has_alias = true;
                let (_, alias_sp) = self.expect_ident("alias");
                last_span = alias_sp;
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
            match module.as_str() {
                "machine" | "time" => {
                    self.imports.insert("std.mpy.*".to_owned());
                    self.deferred_imports.push((foreign_name, raw_text, span));
                    return;
                }
                "math" | "typing" | "dataclasses" | "enum" => {
                    self.deferred_imports.push((foreign_name, raw_text, span));
                    return;
                }
                _ => {}
            }
            if let Some(resolved_mod) = self.local_modules.get(&module).cloned() {
                self.imports.insert(format!("project.{resolved_mod}"));
                if has_alias {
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
                } else {
                    self.deferred_imports.push((foreign_name, raw_text, span));
                }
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
            let _ = self.expect(&TokenKind::RParen, "`)`");
        }
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline after class header");
        let _ = self.expect(&TokenKind::Indent, "indented class body");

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
            let end_span = self.expect(&TokenKind::Dedent, "dedent");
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
            let end_span = self.expect(&TokenKind::Dedent, "dedent");
            self.types.push(TypeDecl::Enum {
                id,
                name,
                backing: self.ctx.c_int_asl_type(),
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
                if self.eat(&TokenKind::KwPass) {
                    let _ = self.eat(&TokenKind::Newline);
                    continue;
                }
                let (fname, _fspan) = self.expect_ident("struct field");
                let _ = self.expect(&TokenKind::Colon, "`:`");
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
            let end_span = self.expect(&TokenKind::Dedent, "dedent");
            self.types.push(TypeDecl::Struct {
                id,
                name,
                fields,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        // Function Block class (`asl-oop@1`): fields from `__init__` or class annotations,
        // methods from `def m(self, ...)`, optional `def __call__(self, ...)` as FB body.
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
                // Skip standalone docstring inside function / method body
                let _ = self.bump();
                let _ = self.eat(&TokenKind::Newline);
                continue;
            }
            if self.eat(&TokenKind::KwPass) {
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
                let def_tok = self.peek().clone();
                let method_name = if let TokenKind::Ident(n) = self.peek_n(1).kind.clone() {
                    n
                } else {
                    String::new()
                };
                if method_name == "__init__" {
                    if let Some(init_method) = self.parse_fb_init_into_locals(&name, &mut fb_locals)
                    {
                        parsed_methods.push(init_method);
                    }
                } else if method_name == "__call__" {
                    let m = self.parse_method(&name, def_tok.line, &fb_locals);
                    fb_params = m.params;
                    fb_body = m.body;
                } else {
                    let m = self.parse_method(&name, def_tok.line, &fb_locals);
                    parsed_methods.push(m);
                }
            } else if matches!(self.peek().kind, TokenKind::Ident(_)) {
                // Class-level typed field declaration `speed: int = 0`
                let ftok = self.peek().clone();
                let (fname, fspan) = self.expect_ident("field");
                if self.eat(&TokenKind::Colon) {
                    let fty = self.parse_type_annotation();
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
                    fb_locals.push(DataDecl {
                        id: fid,
                        name: fname,
                        scope: StorageScope::Var,
                        ty: fty,
                        initial,
                        span: fspan,
                    });
                } else {
                    let _ = self.consume_line_as_foreign_text();
                }
            } else {
                let _ = self.consume_line_as_foreign_text();
            }
        }
        let end_span = self.expect(&TokenKind::Dedent, "dedent");
        let full_span = start_tok.span.merge(end_span);

        if !bases.is_empty() {
            let impl_id = self.fresh_id();
            self.types.push(TypeDecl::Implements {
                id: impl_id,
                fb_name: name.clone(),
                interfaces: bases,
                span: name_span,
            });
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

    fn parse_protocol_method_sig(&mut self, infer_abstract_hints: bool) -> MethodSignature {
        let start = self.bump().span; // `def`
        let (name, _) = self.expect_ident("protocol method");
        let (mut params, annotated_params) = self.parse_param_list_with_annotated(true);
        if infer_abstract_hints {
            for p in &mut params {
                if !annotated_params.contains(&p.name)
                    && matches!(
                        p.name.as_str(),
                        "text" | "msg" | "message" | "label" | "name" | "title"
                    )
                {
                    p.ty = TypeRef::scalar(ScalarType::String { max_len: 128 });
                }
            }
        }
        let return_type = if self.eat(&TokenKind::Arrow) {
            self.parse_type_annotation()
        } else if infer_abstract_hints && (name.starts_with("read_") || name.starts_with("get_")) {
            TypeRef::scalar(self.ctx.c_int_asl_type())
        } else if infer_abstract_hints
            && (name.starts_with("is_") || name.starts_with("has_") || name.ends_with("_pressed"))
        {
            TypeRef::scalar(ScalarType::Bool)
        } else {
            TypeRef::Void
        };
        let _ = self.expect(&TokenKind::Colon, "`:`");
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
        locals: &mut Vec<DataDecl>,
    ) -> Option<ParsedMethod> {
        let def_tok = self.bump(); // `def`
        let _ = self.expect_ident("__init__");
        let (init_params, _annotated) = self.parse_param_list_with_annotated(true);
        if self.eat(&TokenKind::Arrow) {
            let _ = self.parse_type_annotation();
        }
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline");
        let _ = self.expect(&TokenKind::Indent, "indent");

        let param_types: BTreeMap<String, TypeRef> = init_params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect();
        let has_params = !init_params.is_empty();
        let mut init_stmts: Vec<Stmt> = Vec::new();
        let prev_owner = self.in_method_owner.replace(owner_fb.to_owned());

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
            if self.eat(&TokenKind::KwPass) {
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
            let start_tok = self.peek().clone();
            if matches!(&start_tok.kind, TokenKind::Ident(s) if s == "self")
                && matches!(self.peek_n(1).kind, TokenKind::Dot)
            {
                let _ = self.bump(); // `self`
                let _ = self.bump(); // `.`
                let (fname, fspan) = self.expect_ident("field");
                let explicit_ty = if self.eat(&TokenKind::Colon) {
                    Some(self.parse_type_annotation())
                } else {
                    None
                };
                let rhs_expr = if self.eat(&TokenKind::Assign) {
                    Some(self.parse_expr())
                } else {
                    None
                };
                let _ = self.eat(&TokenKind::Newline);
                let ty = explicit_ty.unwrap_or_else(|| {
                    rhs_expr.as_ref().map_or_else(
                        || TypeRef::scalar(self.ctx.c_int_asl_type()),
                        |e| {
                            if let ExprKind::Ident(pn) = &e.kind
                                && let Some(pt) = param_types.get(pn)
                            {
                                pt.clone()
                            } else {
                                self.infer_expr_type(e)
                            }
                        },
                    )
                });
                let field_initial = if has_params {
                    rhs_expr
                        .as_ref()
                        .filter(|e| matches!(e.kind, ExprKind::Literal(_)))
                        .cloned()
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
                if has_params && let Some(val) = rhs_expr {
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
            } else {
                let _ = self.consume_line_as_foreign_text();
            }
        }
        self.in_method_owner = prev_owner;
        let end_span = self.expect(&TokenKind::Dedent, "dedent");
        if has_params {
            let mid = self.fresh_id();
            Some(ParsedMethod {
                name: "init".to_owned(),
                access: AccessModifier::Public,
                params: init_params,
                return_type: TypeRef::Void,
                locals: Vec::new(),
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
        let (mut params, annotated_params) = self.parse_param_list_with_annotated(true);
        let has_explicit_ret = self.eat(&TokenKind::Arrow);
        let mut return_type = if has_explicit_ret {
            self.parse_type_annotation()
        } else {
            TypeRef::Void
        };
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline");

        let id = self.fresh_id();
        self.attach_leading_comments(def_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(start_line, CommentAnchor::Node { id: id.clone() });

        let prev_owner = self.in_method_owner.replace(owner_fb.to_owned());
        let (locals, body, end_span) = self.parse_indented_body(true);
        self.in_method_owner = prev_owner;

        self.infer_untyped_pou_types(
            &mut params,
            &mut return_type,
            &InferPouCtx {
                annotated_params: &annotated_params,
                has_explicit_ret,
                fb_locals,
                locals: &locals,
                body: &body,
            },
        );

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
    /// fits the native `asl-oop@1` Function Block subset (including pure-logic classes with
    /// parameterized `__init__` and inferable untyped methods) or requires verbatim `Foreign(F0)`.
    fn class_body_is_strict_asl_fb(&self, bases: &[String]) -> bool {
        // Every base class of a native ASL FB must be a declared `Protocol` / abstract interface.
        if bases.iter().any(|b| !self.iface_names.contains(b.as_str())) {
            return false;
        }
        let mut idx = self.pos;
        let mut depth: usize = 1;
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
            } else if matches!(tok.kind, TokenKind::LBrace) {
                return false;
            } else if matches!(tok.kind, TokenKind::KwFor) {
                // Only `for <v> in range(...)` is native ASL; reject `for ch in text:`
                let is_range = matches!(
                    self.tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                    Some(TokenKind::KwIn)
                ) && matches!(
                    self.tokens.get(idx.saturating_add(3)).map(|t| &t.kind),
                    Some(TokenKind::Ident(f)) if f == "range"
                );
                if !is_range {
                    return false;
                }
            } else if depth == 1
                && matches!(tok.kind, TokenKind::Ident(_))
                && matches!(
                    self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                    Some(TokenKind::Assign)
                )
            {
                // Untyped class-level attribute `LCD_CLR = 0x01` or `is_open = False` -> Foreign
                return false;
            } else if let TokenKind::Ident(s) = &tok.kind {
                if matches!(
                    s.as_str(),
                    "try"
                        | "except"
                        | "finally"
                        | "raise"
                        | "with"
                        | "yield"
                        | "I2C"
                        | "time_pulse_us"
                        | "bytearray"
                        | "bytes"
                        | "super"
                ) {
                    return false;
                }
                if matches!(s.as_str(), "Pin" | "PWM" | "ADC")
                    && matches!(
                        self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind),
                        Some(TokenKind::LParen)
                    )
                {
                    return false;
                }
            } else if matches!(tok.kind, TokenKind::KwDef) && depth == 1 {
                let mname = if let Some(TokenKind::Ident(s)) =
                    self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind)
                {
                    s.as_str()
                } else {
                    ""
                };
                if mname == "__init__" {
                    // Verify `__init__` body only contains docstrings, `pass`, and `self.<field> = <expr>`
                    let mut k = idx.saturating_add(2);
                    let mut pdepth = 0usize;
                    while let Some(pt) = self.tokens.get(k) {
                        if matches!(pt.kind, TokenKind::LParen) {
                            pdepth = pdepth.saturating_add(1);
                        } else if matches!(pt.kind, TokenKind::RParen) {
                            pdepth = pdepth.saturating_sub(1);
                        } else if matches!(pt.kind, TokenKind::Colon) && pdepth == 0 {
                            k = k.saturating_add(1);
                            break;
                        } else if matches!(pt.kind, TokenKind::Eof) {
                            return false;
                        }
                        k = k.saturating_add(1);
                    }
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
                    let mut at_line_start = true;
                    while let Some(it) = self.tokens.get(k) {
                        if matches!(it.kind, TokenKind::Dedent | TokenKind::Eof) {
                            break;
                        }
                        if matches!(it.kind, TokenKind::Indent) {
                            // Nested control flow inside `__init__` -> keep as Foreign
                            return false;
                        }
                        if matches!(it.kind, TokenKind::Newline) {
                            at_line_start = true;
                            k = k.saturating_add(1);
                            continue;
                        }
                        if at_line_start {
                            at_line_start = false;
                            let is_doc = matches!(it.kind, TokenKind::StrLit(_))
                                && matches!(
                                    self.tokens.get(k.saturating_add(1)).map(|t| &t.kind),
                                    Some(TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof)
                                );
                            let is_pass = matches!(it.kind, TokenKind::KwPass);
                            let is_self_assign = matches!(&it.kind, TokenKind::Ident(s) if s == "self")
                                && matches!(
                                    self.tokens.get(k.saturating_add(1)).map(|t| &t.kind),
                                    Some(TokenKind::Dot)
                                )
                                && matches!(
                                    self.tokens.get(k.saturating_add(2)).map(|t| &t.kind),
                                    Some(TokenKind::Ident(_))
                                )
                                && matches!(
                                    self.tokens.get(k.saturating_add(3)).map(|t| &t.kind),
                                    Some(TokenKind::Assign | TokenKind::Colon)
                                );
                            if !is_doc && !is_pass && !is_self_assign {
                                return false;
                            }
                        }
                        k = k.saturating_add(1);
                    }
                }
            }
            idx = idx.saturating_add(1);
        }
        true
    }

    /// Read-only lookahead classifying whether a top-level `def` fits strict ASL (`PouKind::Fc`)
    /// or uses dynamic Python features (dicts, untyped non-void returns, `raise`, etc.).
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
        let has_return_annot = matches!(
            self.tokens.get(idx).map(|t| &t.kind),
            Some(TokenKind::Arrow)
        );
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
            } else if matches!(tok.kind, TokenKind::KwReturn) && entered && !has_return_annot {
                let next_k = self.tokens.get(idx.saturating_add(1)).map(|t| &t.kind);
                if !matches!(
                    next_k,
                    Some(TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof) | None
                ) {
                    return false;
                }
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
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline");

        let id = self.fresh_id();
        self.attach_leading_comments(def_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(def_tok.line, CommentAnchor::Node { id: id.clone() });

        let (locals, body, end_span) = self.parse_indented_body(true);

        if name != "setup" && name != "loop" {
            self.infer_untyped_pou_types(
                &mut params,
                &mut return_type,
                &InferPouCtx {
                    annotated_params: &annotated_params,
                    has_explicit_ret,
                    fb_locals: &[],
                    locals: &locals,
                    body: &body,
                },
            );
        }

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
        let _ = self.expect(&TokenKind::LParen, "`(`");
        let mut params = Vec::new();
        let mut annotated = BTreeSet::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
            let (pname, _pspan) = self.expect_ident("parameter");
            let ty = if self.eat(&TokenKind::Colon) {
                annotated.insert(pname.clone());
                self.parse_type_annotation()
            } else {
                TypeRef::scalar(self.ctx.c_int_asl_type())
            };
            if self.eat(&TokenKind::Assign) {
                let _ = self.parse_expr();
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
                });
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let _ = self.expect(&TokenKind::RParen, "`)`");
        (params, annotated)
    }

    fn infer_untyped_pou_types(
        &self,
        params: &mut [ParamDecl],
        return_type: &mut TypeRef,
        ictx: &InferPouCtx<'_>,
    ) {
        let mut bool_params = BTreeSet::new();
        let mut float_params = BTreeSet::new();
        collect_inferred_param_hints(ictx.body, &mut bool_params, &mut float_params);
        for p in params.iter_mut() {
            if !ictx.annotated_params.contains(&p.name) {
                if bool_params.contains(&p.name) {
                    p.ty = TypeRef::scalar(ScalarType::Bool);
                } else if float_params.contains(&p.name) {
                    p.ty = TypeRef::scalar(ScalarType::Real);
                }
            }
        }
        if !ictx.has_explicit_ret {
            let mut env: BTreeMap<String, TypeRef> = BTreeMap::new();
            for d in &self.data {
                env.insert(d.name.clone(), d.ty.clone());
            }
            for d in ictx.fb_locals {
                env.insert(format!("THIS.{}", d.name), d.ty.clone());
            }
            for d in ictx.locals {
                env.insert(d.name.clone(), d.ty.clone());
            }
            for p in params.iter() {
                env.insert(p.name.clone(), p.ty.clone());
            }
            if let Some(inferred) =
                infer_return_type_from_stmts(ictx.body, &env, self.ctx.c_int_asl_type())
            {
                *return_type = inferred;
            }
        }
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
            let _ = self.expect(&TokenKind::LParen, "`(`");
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
            let end_span = self.expect(&TokenKind::RParen, "`)`");
            let _ = self.eat(&TokenKind::Newline);
            self.pending_irqs.push(PendingIrq {
                pin_label: ident,
                edge,
                handler,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        // Case 2: Typed global declaration `x: int = 0` or `MAX_V: Final[int] = 10`
        if matches!(self.peek_n(1).kind, TokenKind::Colon) {
            let _ = self.bump(); // ident
            let _ = self.bump(); // `:`
            let (ty, is_const) = self.parse_type_annotation_with_final();
            let (resolved_ty, initial) = if self.eat(&TokenKind::Assign) {
                self.parse_decl_initializer(ty)
            } else {
                (ty, None)
            };
            let end_span = self.peek().span;
            let _ = self.eat(&TokenKind::Newline);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.data.push(DataDecl {
                id,
                name: ident,
                scope: if is_const {
                    StorageScope::Const
                } else {
                    StorageScope::Var
                },
                ty: resolved_ty,
                initial,
                span: start_tok.span.merge(end_span),
            });
            return;
        }

        // Case 2b: Top-level tuple unpacking (`I2C_ID, I2C_SDA = 0, 0` or `a, b = hw["a"], hw["b"]`)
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
                let ok_clean = self.diagnostics.len() == saved_diag_len
                    && names.len() == exprs.len()
                    && exprs.iter().all(|e| self.expr_is_pure_asl_init(e))
                    && !names
                        .iter()
                        .any(|(n, _)| n.starts_with("__") && n.ends_with("__"));
                if ok_clean {
                    let _ = self.eat(&TokenKind::Newline);
                    let last_idx = names.len().saturating_sub(1);
                    for (idx, ((n, nsp), expr)) in names.into_iter().zip(exprs).enumerate() {
                        let ty = self.infer_expr_type(&expr);
                        let end_sp = expr.span;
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
                        self.data.push(DataDecl {
                            id,
                            name: n,
                            scope: StorageScope::Var,
                            ty,
                            initial: Some(expr),
                            span: nsp.merge(end_sp),
                        });
                    }
                    return;
                }
            }
            self.pos = saved_pos;
            self.diagnostics.truncate(saved_diag_len);
        }

        // Case 3: Hardware binding `led = Pin(2, Pin.OUT)` / `pot = ADC(Pin(32))` / `pwm = PWM(Pin(4))`
        // or untyped global assignment `x = 0`
        if matches!(self.peek_n(1).kind, TokenKind::Assign) {
            // Preserve Python dunder metadata (`__version__`, `__author__`, `__license__`)
            // as verbatim `Foreign(F0)` so multiple drivers never collide on `ErrDuplicateDecl`.
            if ident.starts_with("__") && ident.ends_with("__") {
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
            let (ty, initial, end_span) = self.parse_untyped_decl_initializer();
            let at_eol = matches!(
                self.peek().kind,
                TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
            );
            let is_clean_asl = self.diagnostics.len() == saved_diag_len
                && at_eol
                && initial
                    .as_ref()
                    .is_none_or(|e| self.expr_is_pure_asl_init(e));
            if !is_clean_asl {
                self.pos = saved_pos;
                self.diagnostics.truncate(saved_diag_len);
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
            let _ = self.eat(&TokenKind::Newline);
            let id = self.fresh_id();
            self.attach_leading_comments(
                start_tok.span.start,
                CommentAnchor::Node { id: id.clone() },
            );
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.data.push(DataDecl {
                id,
                name: ident,
                scope: StorageScope::Var,
                ty,
                initial,
                span: start_tok.span.merge(end_span),
            });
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

    fn parse_hardware_binding(&mut self, label: String, label_span: Span, line: u32) {
        let (ctor, ctor_span) = self.expect_ident("hardware constructor");
        let _ = self.expect(&TokenKind::LParen, "`(`");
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
        let end_span = self.expect(&TokenKind::RParen, "`)`");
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
        let int_ty = TypeRef::scalar(self.ctx.c_int_asl_type());

        // 1. Collect global variables assigned from `ANALOG_TO_CODE(_, codec_id)` & mutated globals
        let mut assigned_code_globals: BTreeMap<String, String> = BTreeMap::new();
        let mut mutated_globals: BTreeSet<String> = BTreeSet::new();
        for pou in &self.pous {
            if let PouBody::Statements(stmts) = &pou.body {
                collect_code_assigned_vars(stmts, &mut assigned_code_globals);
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
            let mut loop_counters: Vec<(String, Span)> = Vec::new();
            if let PouBody::Statements(stmts) = &pou.body {
                collect_code_assigned_vars(stmts, &mut local_code_vars);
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
        let _ = self.expect(&TokenKind::Indent, "indented block");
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
                let (resolved_ty, initial) = if self.eat(&TokenKind::Assign) {
                    self.parse_decl_initializer(ty)
                } else {
                    (ty, None)
                };
                let end_span = self.peek().span;
                let _ = self.eat(&TokenKind::Newline);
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
                    name,
                    scope: if is_const {
                        StorageScope::Const
                    } else {
                        StorageScope::Var
                    },
                    ty: resolved_ty,
                    initial,
                    span: start_tok.span.merge(end_span),
                });
                continue;
            }
            if let Some(stmt) = self.parse_stmt() {
                stmts.push(stmt);
            }
        }
        let end_span = self.expect(&TokenKind::Dedent, "dedent");
        (locals, stmts, end_span)
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        let start_tok = self.peek().clone();
        let line = start_tok.line;
        if matches!(start_tok.kind, TokenKind::KwPass) {
            let _ = self.bump();
            let _ = self.eat(&TokenKind::Newline);
            None
        } else if matches!(start_tok.kind, TokenKind::KwGlobal) {
            let _ = self.bump();
            loop {
                let _ = self.expect_ident("global variable");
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
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline");
        let (_, then_body, mut end_span) = self.parse_indented_body(false);

        let mut elif_arms = Vec::new();
        while matches!(self.peek().kind, TokenKind::KwElif) {
            let _ = self.bump();
            let c = self.parse_expr();
            let _ = self.expect(&TokenKind::Colon, "`:`");
            let _ = self.expect(&TokenKind::Newline, "newline");
            let (_, body, sp) = self.parse_indented_body(false);
            end_span = sp;
            elif_arms.push(ElifArm { condition: c, body });
        }

        let else_body = if self.eat(&TokenKind::KwElse) {
            let _ = self.expect(&TokenKind::Colon, "`:`");
            let _ = self.expect(&TokenKind::Newline, "newline");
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
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline");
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
        let (var, _) = self.expect_ident("loop variable");
        let _ = self.expect(&TokenKind::KwIn, "`in`");
        let range_expr = self.parse_expr();
        let is_range = matches!(
            &range_expr.kind,
            ExprKind::Call { callee, .. } if callee == "range"
        );
        if !is_range {
            // Preserve non-`range(...)` Python iteration (`for ch in text:`) verbatim as Foreign(F0).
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
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let _ = self.expect(&TokenKind::Newline, "newline");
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
        } else if matches!(
            self.peek().kind,
            TokenKind::SlashAssign | TokenKind::FloorDivAssign
        ) {
            Some(BinaryOp::Div)
        } else if matches!(self.peek().kind, TokenKind::PercentAssign) {
            Some(BinaryOp::Mod)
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
            let value = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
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
            ExprKind::Call { callee, args } => Stmt::new(id, StmtKind::Call { callee, args }, sp),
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
            let _ = self.expect(&TokenKind::KwElse, "`else`");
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
        let mut last_was_cmp = false;

        loop {
            // Postfix: `.field`, `.method(...)`, `[index]`, `(args...)`
            if matches!(self.peek().kind, TokenKind::Dot) {
                let _ = self.bump();
                let (field, fspan) = self.expect_ident("attribute");
                if self.eat(&TokenKind::LParen) {
                    let args = self.parse_call_args(depth);
                    let end_sp = self.expect(&TokenKind::RParen, "`)`");
                    let sp = lhs.span.merge(end_sp);
                    lhs = self.lower_method_call_expr(lhs, field, args, sp);
                } else {
                    let sp = lhs.span.merge(fspan);
                    lhs = Expr::new(
                        ExprKind::Field {
                            base: Box::new(lhs),
                            field,
                        },
                        sp,
                    );
                }
                last_was_cmp = false;
                continue;
            }
            if matches!(self.peek().kind, TokenKind::LBracket) {
                let _ = self.bump();
                let index = self.parse_expr_bp(0, depth.saturating_add(1));
                let end_sp = self.expect(&TokenKind::RBracket, "`]`");
                let sp = lhs.span.merge(end_sp);
                lhs = Expr::new(
                    ExprKind::Index {
                        base: Box::new(lhs),
                        index: Box::new(index),
                    },
                    sp,
                );
                last_was_cmp = false;
                continue;
            }
            if matches!(self.peek().kind, TokenKind::LParen) {
                let _ = self.bump();
                let args = self.parse_call_args(depth);
                let end_sp = self.expect(&TokenKind::RParen, "`)`");
                let sp = lhs.span.merge(end_sp);
                lhs = self.lower_call_expr(lhs, args, sp);
                last_was_cmp = false;
                continue;
            }

            let Some((l_bp, r_bp, op, is_cmp)) = infix_binding_power(&self.peek().kind) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }
            if is_cmp && last_was_cmp {
                let sp = self.peek().span;
                self.push_err(
                    ErrorCode::ErrTomlSyntax,
                    sp,
                    "chained comparisons (e.g. `a < b < c`) are not allowed; use explicit `and`",
                );
            }
            let _ = self.bump();
            let rhs = self.parse_expr_bp(r_bp, depth.saturating_add(1));
            let sp = lhs.span.merge(rhs.span);
            lhs = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
                sp,
            );
            last_was_cmp = is_cmp;
        }

        lhs
    }

    fn parse_prefix(&mut self, depth: usize) -> Expr {
        let tok = self.peek().clone();
        if let TokenKind::IntLit(v) = tok.kind {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Int(v)), tok.span)
        } else if let TokenKind::FloatLit(v) = tok.kind {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Float(v)), tok.span)
        } else if let TokenKind::StrLit(s) = tok.kind {
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::String(s)), tok.span)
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
            if self.eat(&TokenKind::RParen) {
                return Expr::new(
                    ExprKind::Foreign {
                        language: LanguageId::Micropython.as_str().to_owned(),
                        text: "()".to_owned(),
                    },
                    tok.span,
                );
            }
            let inner = self.parse_expr_with_depth(depth.saturating_add(1));
            if self.eat(&TokenKind::Comma) {
                while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                    let _ = self.parse_expr_bp(0, depth.saturating_add(1));
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let end_sp = self.expect(&TokenKind::RParen, "`)`");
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
            let _ = self.expect(&TokenKind::RParen, "`)`");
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
            let end_sp = self.expect(&TokenKind::RBrace, "`}`");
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
            let end_sp = self.expect(&TokenKind::RBracket, "`]`");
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
            let value = self.parse_expr_bp(0, depth.saturating_add(1));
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

    fn lower_call_expr(&mut self, callee_expr: Expr, args: Vec<CallArg>, span: Span) -> Expr {
        let ExprKind::Ident(callee) = callee_expr.kind else {
            return Expr::new(
                ExprKind::Call {
                    callee: "_call".to_owned(),
                    args,
                },
                span,
            );
        };
        match callee.as_str() {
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
                    callee: "REAL_TO_DINT".to_owned(),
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
            "bool" if args.len() == 1 => {
                if let Some(first) = args.into_iter().next() {
                    Expr::new(
                        ExprKind::Binary {
                            op: BinaryOp::Ne,
                            left: Box::new(first.value),
                            right: Box::new(Expr::new(ExprKind::Literal(Literal::Int(0)), span)),
                        },
                        span,
                    )
                } else {
                    Expr::new(ExprKind::Literal(Literal::Bool(false)), span)
                }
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
        // `time.*` and MicroPython `utime.*` calls
        if let ExprKind::Ident(ref rname) = receiver.kind
            && matches!(rname.as_str(), "time" | "utime")
        {
            self.imports.insert("std.mpy.*".to_owned());
            let mapped = match method.as_str() {
                "sleep_ms" => Some("WAIT_TIME"),
                "sleep_us" => Some("WAIT_TIME_US"),
                "ticks_ms" => Some("MILLIS"),
                "ticks_us" => Some("MICROS"),
                "ticks_diff" => Some("TIME_DIFF"),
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
        if let ExprKind::Ident(ref rname) = receiver.kind
            && rname == "math"
        {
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
            let _ = self.expect(&TokenKind::RBracket, "`]`");
            return (inner, true);
        }
        (self.parse_type_annotation(), false)
    }

    fn parse_type_annotation(&mut self) -> TypeRef {
        if self.eat(&TokenKind::KwNone) {
            return TypeRef::Void;
        }
        let (name, span) = self.expect_ident("type annotation");
        match name.as_str() {
            "bool" => TypeRef::scalar(ScalarType::Bool),
            "int" => TypeRef::scalar(self.ctx.c_int_asl_type()),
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
            "list" => {
                if self.eat(&TokenKind::LBracket) {
                    let elem = self.parse_type_annotation();
                    let _ = self.expect(&TokenKind::RBracket, "`]`");
                    TypeRef::Array {
                        elem: Box::new(elem),
                        len: 0,
                    }
                } else {
                    TypeRef::Array {
                        elem: Box::new(TypeRef::scalar(self.ctx.c_int_asl_type())),
                        len: 0,
                    }
                }
            }
            "" => {
                let _ = span;
                TypeRef::scalar(self.ctx.c_int_asl_type())
            }
            other => {
                if self.fb_names.contains(other) {
                    TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: other.to_owned(),
                        },
                    }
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
        let expr = self.parse_expr();
        if self.is_zero_arg_type_ctor(&expr) {
            return (declared_ty, None);
        }
        (declared_ty, Some(expr))
    }

    fn parse_untyped_decl_initializer(&mut self) -> (TypeRef, Option<Expr>, Span) {
        if matches!(self.peek().kind, TokenKind::LBracket) && !self.is_list_comprehension_ahead() {
            let start = self.peek().span;
            let elems = self.parse_plain_list_elements();
            let end = self.peek().span;
            let elem_ty = elems.first().map_or_else(
                || TypeRef::scalar(self.ctx.c_int_asl_type()),
                |e| self.infer_expr_type(e),
            );
            return (
                TypeRef::Array {
                    elem: Box::new(elem_ty),
                    len: u32::try_from(elems.len()).unwrap_or(0),
                },
                None,
                start.merge(end),
            );
        }
        let expr = self.parse_expr();
        let sp = expr.span;
        let ty = self.infer_expr_type(&expr);
        if self.is_zero_arg_type_ctor(&expr) {
            (ty, None, sp)
        } else {
            (ty, Some(expr), sp)
        }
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
            ExprKind::Call { .. } => self.is_zero_arg_type_ctor(expr),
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
        let _ = self.expect(&TokenKind::LBracket, "`[`");
        let mut elems = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBracket) {
            elems.push(self.parse_expr());
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let _ = self.expect(&TokenKind::RBracket, "`]`");
        elems
    }

    fn infer_expr_type(&self, expr: &Expr) -> TypeRef {
        match &expr.kind {
            ExprKind::Literal(Literal::Bool(_)) => TypeRef::scalar(ScalarType::Bool),
            ExprKind::Literal(Literal::Int(_)) => TypeRef::scalar(self.ctx.c_int_asl_type()),
            ExprKind::Literal(Literal::Float(_)) => TypeRef::scalar(ScalarType::Real),
            ExprKind::Literal(Literal::String(_)) => {
                TypeRef::scalar(ScalarType::String { max_len: 128 })
            }
            ExprKind::Call { callee, .. } if self.fb_names.contains(callee) => TypeRef::Fb {
                fb_kind: FbKind::User {
                    fb_name: callee.clone(),
                },
            },
            ExprKind::Call { callee, .. } if self.struct_names.contains(callee) => TypeRef::Named {
                name: callee.clone(),
            },
            ExprKind::Literal(Literal::TimeUs(_))
            | ExprKind::Ident(_)
            | ExprKind::Index { .. }
            | ExprKind::Field { .. }
            | ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Foreign { .. } => TypeRef::scalar(self.ctx.c_int_asl_type()),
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
    } else if matches!(kind, TokenKind::Slash | TokenKind::FloorDiv) {
        Some((80, 81, BinaryOp::Div, false))
    } else if matches!(kind, TokenKind::Percent) {
        Some((80, 81, BinaryOp::Mod, false))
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
        } => eval_const_int(operand).map(|v| -v),
        ExprKind::Literal(
            Literal::Bool(_) | Literal::Float(_) | Literal::TimeUs(_) | Literal::String(_),
        )
        | ExprKind::Ident(_)
        | ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary {
            op: UnaryOp::Pos | UnaryOp::Not | UnaryOp::BitNot,
            ..
        }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => None,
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

fn collect_inferred_param_hints(
    stmts: &[Stmt],
    bool_params: &mut BTreeSet<String>,
    float_params: &mut BTreeSet<String>,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                mark_bool_expr(condition, bool_params);
                scan_expr_param_hints(condition, bool_params, float_params);
                collect_inferred_param_hints(then_body, bool_params, float_params);
                for arm in elif_arms {
                    mark_bool_expr(&arm.condition, bool_params);
                    scan_expr_param_hints(&arm.condition, bool_params, float_params);
                    collect_inferred_param_hints(&arm.body, bool_params, float_params);
                }
                collect_inferred_param_hints(else_body, bool_params, float_params);
            }
            StmtKind::While { condition, body } => {
                mark_bool_expr(condition, bool_params);
                scan_expr_param_hints(condition, bool_params, float_params);
                collect_inferred_param_hints(body, bool_params, float_params);
            }
            StmtKind::For {
                from,
                to,
                step,
                body,
                ..
            } => {
                scan_expr_param_hints(from, bool_params, float_params);
                scan_expr_param_hints(to, bool_params, float_params);
                scan_expr_param_hints(step, bool_params, float_params);
                collect_inferred_param_hints(body, bool_params, float_params);
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                scan_expr_param_hints(scrutinee, bool_params, float_params);
                for c in cases {
                    collect_inferred_param_hints(&c.body, bool_params, float_params);
                }
                if let Some(d) = default {
                    collect_inferred_param_hints(d, bool_params, float_params);
                }
            }
            StmtKind::Assign { value, .. } => {
                scan_expr_param_hints(value, bool_params, float_params);
            }
            StmtKind::Return { value: Some(v) } => {
                scan_expr_param_hints(v, bool_params, float_params);
            }
            StmtKind::Call { args, .. } | StmtKind::MethodCall { args, .. } => {
                for a in args {
                    scan_expr_param_hints(&a.value, bool_params, float_params);
                }
            }
            StmtKind::FbInvoke { inputs, .. } => {
                for (_, v) in inputs {
                    scan_expr_param_hints(v, bool_params, float_params);
                }
            }
            StmtKind::Wait { duration } => {
                scan_expr_param_hints(duration, bool_params, float_params);
            }
            StmtKind::Return { value: None }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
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

fn scan_expr_param_hints(
    expr: &Expr,
    bool_params: &mut BTreeSet<String>,
    float_params: &mut BTreeSet<String>,
) {
    match &expr.kind {
        ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => {
            mark_bool_expr(operand, bool_params);
            scan_expr_param_hints(operand, bool_params, float_params);
        }
        ExprKind::Unary { operand, .. } => {
            scan_expr_param_hints(operand, bool_params, float_params);
        }
        ExprKind::Binary { op, left, right } => {
            if matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Xor) {
                mark_bool_expr(left, bool_params);
                mark_bool_expr(right, bool_params);
            }
            if matches!(left.kind, ExprKind::Literal(Literal::Float(_)))
                && let ExprKind::Ident(n) = &right.kind
            {
                float_params.insert(n.clone());
            }
            if matches!(right.kind, ExprKind::Literal(Literal::Float(_)))
                && let ExprKind::Ident(n) = &left.kind
            {
                float_params.insert(n.clone());
            }
            scan_expr_param_hints(left, bool_params, float_params);
            scan_expr_param_hints(right, bool_params, float_params);
        }
        ExprKind::Call { callee, args } => {
            if callee == "SEL"
                && let Some(cond_arg) = args.first()
            {
                mark_bool_expr(&cond_arg.value, bool_params);
            }
            for a in args {
                scan_expr_param_hints(&a.value, bool_params, float_params);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            scan_expr_param_hints(receiver, bool_params, float_params);
            for a in args {
                scan_expr_param_hints(&a.value, bool_params, float_params);
            }
        }
        ExprKind::Field { base, .. } => scan_expr_param_hints(base, bool_params, float_params),
        ExprKind::Index { base, index } => {
            scan_expr_param_hints(base, bool_params, float_params);
            scan_expr_param_hints(index, bool_params, float_params);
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
        ExprKind::Literal(Literal::Int(_) | Literal::TimeUs(_)) => TypeRef::scalar(default_int),
        ExprKind::Ident(n) => env
            .get(n)
            .cloned()
            .unwrap_or_else(|| TypeRef::scalar(default_int)),
        ExprKind::Field { base, field } => {
            if matches!(&base.kind, ExprKind::Ident(n) if n == "THIS")
                && let Some(t) = env.get(&format!("THIS.{field}"))
            {
                return t.clone();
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
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr => {
                let lt = infer_expr_type_with_env(left, env, default_int.clone());
                let rt = infer_expr_type_with_env(right, env, default_int);
                if matches!(
                    lt,
                    TypeRef::Scalar {
                        ty: ScalarType::Real | ScalarType::Lreal
                    }
                ) {
                    lt
                } else {
                    rt
                }
            }
        },
        ExprKind::Call { callee, args } => {
            if callee == "SEL"
                && let Some(branch) = args.get(2).or_else(|| args.get(1))
            {
                return infer_expr_type_with_env(&branch.value, env, default_int);
            }
            if matches!(
                callee.as_str(),
                "SIN" | "COS" | "TAN" | "SQRT" | "EXP" | "LN" | "DINT_TO_REAL"
            ) {
                return TypeRef::scalar(ScalarType::Real);
            }
            TypeRef::scalar(default_int)
        }
        ExprKind::Index { .. } | ExprKind::MethodCall { .. } | ExprKind::Foreign { .. } => {
            TypeRef::scalar(default_int)
        }
    }
}
