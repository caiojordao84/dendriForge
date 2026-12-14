//! Recursive-descent + Pratt parser & semantic lowering for the Wave 3 Rust Dendri HAL subset
//! (`docs/lbc/rust.md`, `04-frontends-visual-and-sync.md`).

use crate::board_pins::{
    default_adc_codec_id, default_analog_range, default_pwm_codec_id, is_known_port,
    resolve_pin_variant, supports_analog_in, supports_digital_out, supports_pull, supports_pwm,
};
use crate::lexer::{Token, TokenKind, lex_rust};
use dendri_ast::{
    AccessModifier, AuthoringLanguage, BinaryOp, BoardPresentation, BoardProgram, CallArg,
    CasePattern, Comment, CommentAnchor, CommentOrigin, CommentPlacement, DataDecl, ElifArm,
    EnumVariant, Expr, ExprKind, FbKind, ForeignFidelity, HardwareBinding, HardwareKind,
    InterruptEdge, LValue, Literal, MethodSignature, NodeId, ObKind, ParamDecl, ParamDirection,
    Pou, PouBody, PouKind, PullMode, ScalarType, Stmt, StmtKind, StorageScope, StructField,
    SwitchCase, TypeDecl, TypeRef, UnaryOp,
};
use dendri_frontend_core::{
    BoardContext, BoardProgramBundle, FrontendOutput, FrontendResult, LanguageId, RawComment,
    detect_eol_style,
};
use dendri_span::{Diagnostic, ErrorCode, Span};
use std::collections::{BTreeMap, BTreeSet};

/// Parses Wave 3 Rust Dendri HAL source text into a validated [`BoardProgramBundle`].
pub(crate) fn parse_rust(src: &str, ctx: &BoardContext) -> FrontendResult<BoardProgramBundle> {
    parse_rust_with_context(
        src,
        ctx,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &BTreeSet::new(),
        None,
    )
}

/// Parses Wave 3 Rust Dendri HAL source text with external FB/trait names, known crate module paths,
/// and optional module path (`current_mod_name`, e.g. `"control.regulator"`).
pub(crate) fn parse_rust_with_context(
    src: &str,
    ctx: &BoardContext,
    external_fbs: &BTreeSet<String>,
    external_ifaces: &BTreeSet<String>,
    known_modules: &BTreeSet<String>,
    current_mod_name: Option<&str>,
) -> FrontendResult<BoardProgramBundle> {
    let eol_style = detect_eol_style(src);
    let lexed = lex_rust(src)?;
    let mut parser = RustParser::new(src, lexed.tokens, lexed.comments, ctx);
    for sib in &ctx.sibling_modules {
        parser.known_modules.insert(sib.name.clone());
        for (sname, _) in &sib.structs {
            parser.struct_names.insert(sname.clone());
        }
        for (iname, _, _) in &sib.interfaces {
            parser.iface_names.insert(iname.clone());
        }
        for fb in &sib.fbs {
            parser.fb_names.insert(fb.name.clone());
        }
    }
    parser.fb_names.extend(external_fbs.iter().cloned());
    parser.iface_names.extend(external_ifaces.iter().cloned());
    parser.known_modules.extend(known_modules.iter().cloned());
    parser.current_mod_name = current_mod_name.map(str::to_owned);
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

/// Pre-scans a Rust source file to collect `trait` names and FB `struct` names (those with `impl`).
pub(crate) fn prescan_external_symbols(
    src: &str,
    out_fbs: &mut BTreeSet<String>,
    out_ifaces: &mut BTreeSet<String>,
) {
    let Ok(lexed) = lex_rust(src) else {
        return;
    };
    let tokens = &lexed.tokens;
    let mut structs = BTreeSet::new();
    let mut has_methods = BTreeSet::new();
    let mut idx = 0usize;
    while idx < tokens.len() {
        let kind = tokens.get(idx).map(|t| &t.kind);
        if matches!(kind, Some(TokenKind::KwTrait))
            && let Some(Token {
                kind: TokenKind::Ident(n),
                ..
            }) = tokens.get(idx.saturating_add(1))
        {
            out_ifaces.insert(n.clone());
        } else if matches!(kind, Some(TokenKind::KwStruct))
            && let Some(Token {
                kind: TokenKind::Ident(n),
                ..
            }) = tokens.get(idx.saturating_add(1))
            && n != "Program"
        {
            structs.insert(n.clone());
        } else if matches!(kind, Some(TokenKind::KwImpl))
            && let Some(Token {
                kind: TokenKind::Ident(first),
                ..
            }) = tokens.get(idx.saturating_add(1))
        {
            if matches!(
                tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                Some(TokenKind::KwFor)
            ) && let Some(Token {
                kind: TokenKind::Ident(target),
                ..
            }) = tokens.get(idx.saturating_add(3))
            {
                if target != "Program" && first != "Default" {
                    has_methods.insert(target.clone());
                }
            } else if first != "Program" {
                has_methods.insert(first.clone());
            }
        }
        idx = idx.saturating_add(1);
    }
    for s in structs {
        if has_methods.contains(&s) {
            out_fbs.insert(s);
        }
    }
}

#[derive(Debug, Clone)]
struct ParsedStructField {
    id: NodeId,
    name: String,
    ty: TypeRef,
    span: Span,
}

#[derive(Debug, Clone)]
struct ParsedAttr {
    name: String,
    args: BTreeMap<String, String>,
    span: Span,
}

#[derive(Debug, Clone)]
struct LetBindingSpec {
    full_span: Span,
    line: u32,
    is_mut: bool,
    name: String,
    explicit_ty: Option<TypeRef>,
    init_expr: Option<Expr>,
    name_sp: Span,
    has_prior_stmts: bool,
}

fn fb_extends_ancestor(owner: &str, target: &str, fb_extends: &BTreeMap<String, String>) -> bool {
    let mut visited = BTreeSet::new();
    let mut cur = owner;
    while visited.insert(cur.to_owned()) {
        if let Some(base) = fb_extends.get(cur) {
            if base == target {
                return true;
            }
            cur = base.as_str();
        } else {
            break;
        }
    }
    false
}

fn resolve_fb_const_stmts(
    stmts: &mut [Stmt],
    consts: &BTreeMap<(String, String), Expr>,
    owner_fb: Option<&str>,
    fb_extends: &BTreeMap<String, String>,
) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Assign { value, .. } => {
                resolve_fb_const_expr(value, consts, owner_fb, fb_extends);
            }
            StmtKind::Call { args, .. } | StmtKind::MethodCall { args, .. } => {
                for a in args {
                    resolve_fb_const_expr(&mut a.value, consts, owner_fb, fb_extends);
                }
            }
            StmtKind::FbInvoke { inputs, .. } => {
                for (_, e) in inputs {
                    resolve_fb_const_expr(e, consts, owner_fb, fb_extends);
                }
            }
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            } => {
                resolve_fb_const_expr(condition, consts, owner_fb, fb_extends);
                resolve_fb_const_stmts(then_body, consts, owner_fb, fb_extends);
                for arm in elif_arms {
                    resolve_fb_const_expr(&mut arm.condition, consts, owner_fb, fb_extends);
                    resolve_fb_const_stmts(&mut arm.body, consts, owner_fb, fb_extends);
                }
                resolve_fb_const_stmts(else_body, consts, owner_fb, fb_extends);
            }
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            } => {
                resolve_fb_const_expr(scrutinee, consts, owner_fb, fb_extends);
                for c in cases {
                    resolve_fb_const_stmts(&mut c.body, consts, owner_fb, fb_extends);
                }
                if let Some(d) = default {
                    resolve_fb_const_stmts(d, consts, owner_fb, fb_extends);
                }
            }
            StmtKind::For {
                from,
                to,
                step,
                body,
                ..
            } => {
                resolve_fb_const_expr(from, consts, owner_fb, fb_extends);
                resolve_fb_const_expr(to, consts, owner_fb, fb_extends);
                resolve_fb_const_expr(step, consts, owner_fb, fb_extends);
                resolve_fb_const_stmts(body, consts, owner_fb, fb_extends);
            }
            StmtKind::While { condition, body } => {
                resolve_fb_const_expr(condition, consts, owner_fb, fb_extends);
                resolve_fb_const_stmts(body, consts, owner_fb, fb_extends);
            }
            StmtKind::Return { value } => {
                if let Some(v) = value {
                    resolve_fb_const_expr(v, consts, owner_fb, fb_extends);
                }
            }
            StmtKind::Wait { duration } => {
                resolve_fb_const_expr(duration, consts, owner_fb, fb_extends);
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Foreign { .. } => {}
        }
    }
}

fn resolve_fb_const_expr(
    expr: &mut Expr,
    consts: &BTreeMap<(String, String), Expr>,
    owner_fb: Option<&str>,
    fb_extends: &BTreeMap<String, String>,
) {
    if let ExprKind::Ident(s) = &expr.kind
        && let Some((cls, member)) = s.split_once("::")
    {
        if let Some(val) = consts.get(&(cls.to_owned(), member.to_owned())) {
            expr.kind = val.kind.clone();
            return;
        }
        if let Some(owner) = owner_fb
            && (cls == owner || fb_extends_ancestor(owner, cls, fb_extends))
        {
            expr.kind = ExprKind::Field {
                base: Box::new(Expr::new(ExprKind::Ident("THIS".to_owned()), expr.span)),
                field: member.to_owned(),
            };
            return;
        }
    }
    match &mut expr.kind {
        ExprKind::Index { base, index } => {
            resolve_fb_const_expr(base, consts, owner_fb, fb_extends);
            resolve_fb_const_expr(index, consts, owner_fb, fb_extends);
        }
        ExprKind::Field { base, .. } | ExprKind::Unary { operand: base, .. } => {
            resolve_fb_const_expr(base, consts, owner_fb, fb_extends);
        }
        ExprKind::Binary { left, right, .. } => {
            resolve_fb_const_expr(left, consts, owner_fb, fb_extends);
            resolve_fb_const_expr(right, consts, owner_fb, fb_extends);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                resolve_fb_const_expr(&mut a.value, consts, owner_fb, fb_extends);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            resolve_fb_const_expr(receiver, consts, owner_fb, fb_extends);
            for a in args {
                resolve_fb_const_expr(&mut a.value, consts, owner_fb, fb_extends);
            }
        }
        ExprKind::Literal(_) | ExprKind::Ident(_) | ExprKind::Foreign { .. } => {}
    }
}

struct RawStruct {
    id: NodeId,
    fields: Vec<ParsedStructField>,
    span: Span,
}

struct RustParser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    raw_comments: Vec<RawComment>,
    next_comment: usize,
    ctx: &'a BoardContext,
    next_id: u32,
    diagnostics: Vec<Diagnostic>,

    imports: BTreeSet<String>,
    /// Module path aliases (`use crate::config as c;`, `use crate::config;`) mapped to canonical module names.
    module_aliases: BTreeMap<String, String>,
    /// Symbol aliases (`use crate::config::MIN_LEVEL as MIN;`).
    symbol_aliases: BTreeMap<String, String>,
    known_modules: BTreeSet<String>,
    current_mod_name: Option<String>,
    hardware: Vec<HardwareBinding>,
    hw_by_label: BTreeMap<String, HardwareKind>,
    used_pins: BTreeMap<String, Span>,
    types: Vec<TypeDecl>,
    data: Vec<DataDecl>,
    pous: Vec<Pou>,
    comments: Vec<Comment>,

    /// Pre-scanned type roles so `TypeRef::Fb` vs `TypeRef::Named` resolves cleanly.
    fb_names: BTreeSet<String>,
    struct_names: BTreeSet<String>,
    iface_names: BTreeSet<String>,

    /// Collected non-`Program` structs awaiting final Struct vs FB classification.
    raw_structs: BTreeMap<String, RawStruct>,
    fb_field_inits: BTreeMap<String, BTreeMap<String, Expr>>,
    fb_consts: BTreeMap<String, Vec<DataDecl>>,
    fb_const_values: BTreeMap<(String, String), Expr>,
    fb_implements: BTreeMap<String, Vec<String>>,
    fb_methods: BTreeMap<String, Vec<Pou>>,
    fb_execute: BTreeMap<String, (Vec<ParamDecl>, Vec<Stmt>)>,

    /// Collected `Program` struct fields awaiting `Program::new()` initializers.
    program_hw_fields: Vec<(NodeId, String, HardwareKind, Span)>,
    program_data_fields: Vec<(NodeId, String, TypeRef, Span)>,

    /// Active lowering context inside methods (`impl Program` vs `impl Motor`).
    in_program_impl: bool,
    in_fb_owner: Option<String>,
    in_loop_depth: usize,
    local_var_types: BTreeMap<String, TypeRef>,
    /// Pre-scanned return types for top-level functions and FB methods (Pass 1).
    predeclared_fn_returns: BTreeMap<String, TypeRef>,
    predeclared_method_returns: BTreeMap<(String, String), TypeRef>,
}

impl<'a> RustParser<'a> {
    fn new(
        src: &'a str,
        tokens: Vec<Token>,
        raw_comments: Vec<RawComment>,
        ctx: &'a BoardContext,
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
            next_id: 1,
            diagnostics: Vec::new(),
            imports,
            module_aliases: BTreeMap::new(),
            symbol_aliases: BTreeMap::new(),
            known_modules: BTreeSet::new(),
            current_mod_name: None,
            hardware: Vec::new(),
            hw_by_label: BTreeMap::new(),
            used_pins: BTreeMap::new(),
            types: Vec::new(),
            data: Vec::new(),
            pous: Vec::new(),
            comments: Vec::new(),
            fb_names: BTreeSet::new(),
            struct_names: BTreeSet::new(),
            iface_names: BTreeSet::new(),
            raw_structs: BTreeMap::new(),
            fb_field_inits: BTreeMap::new(),
            fb_consts: BTreeMap::new(),
            fb_const_values: BTreeMap::new(),
            fb_implements: BTreeMap::new(),
            fb_methods: BTreeMap::new(),
            fb_execute: BTreeMap::new(),
            program_hw_fields: Vec::new(),
            program_data_fields: Vec::new(),
            in_program_impl: false,
            in_fb_owner: None,
            in_loop_depth: 0,
            local_var_types: BTreeMap::new(),
            predeclared_fn_returns: BTreeMap::new(),
            predeclared_method_returns: BTreeMap::new(),
        }
    }

    fn fresh_id(&mut self) -> NodeId {
        let id = NodeId::new(format!("rs_{:04}", self.next_id));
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
                    language: LanguageId::Rust.as_str().to_owned(),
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
                    language: LanguageId::Rust.as_str().to_owned(),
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
                    language: LanguageId::Rust.as_str().to_owned(),
                    style: rc.style,
                },
                span: rc.span,
            });
        }
    }

    fn parse_program(&mut self) -> BoardProgramBundle {
        self.prescan_types();
        self.prescan_signatures();

        // Attach header comments appearing before `use dendri_hal::...`
        let board_anchor = CommentAnchor::Board {
            id: self.ctx.board_id.clone(),
        };
        if !self.is_eof() {
            let first_tok = self.peek().clone();
            if matches!(first_tok.kind, TokenKind::KwUse) {
                self.attach_leading_comments(first_tok.span.start, board_anchor);
            }
        }

        while !self.is_eof() {
            let before_pos = self.pos;
            let attrs = self.parse_outer_attributes();
            let item_start = attrs.first().map_or_else(|| self.peek().span, |a| a.span);
            let _vis = self.parse_visibility();

            let tok = self.peek().clone();
            if matches!(tok.kind, TokenKind::KwUse) {
                self.parse_use_decl(item_start);
            } else if matches!(tok.kind, TokenKind::KwMod) {
                let _ = self.bump(); // `mod`
                let _ = self.expect_ident("module");
                let _ = self.eat(&TokenKind::Semi);
            } else if matches!(tok.kind, TokenKind::KwConst) {
                self.parse_const_decl(item_start);
            } else if matches!(tok.kind, TokenKind::KwTrait) {
                self.parse_trait_decl(item_start);
            } else if matches!(tok.kind, TokenKind::KwStruct) {
                self.parse_struct_decl(item_start);
            } else if matches!(tok.kind, TokenKind::KwEnum) {
                self.parse_enum_decl(item_start, &attrs);
            } else if matches!(tok.kind, TokenKind::KwImpl) {
                self.parse_impl_block();
            } else if matches!(tok.kind, TokenKind::KwFn) {
                self.parse_top_level_fn(item_start, &attrs);
            } else if matches!(tok.kind, TokenKind::Eof) {
                break;
            } else {
                // Unknown top-level item preserved verbatim as Decl::Foreign(F0)
                let (text, sp) = self.consume_foreign_item(item_start);
                if !text.is_empty() {
                    let id = self.fresh_id();
                    self.attach_leading_comments(sp.start, CommentAnchor::Node { id: id.clone() });
                    self.types.push(TypeDecl::Foreign {
                        id,
                        name: Some(format!(
                            "rust_foreign_{}",
                            self.types.len().saturating_add(1)
                        )),
                        language: LanguageId::Rust.as_str().to_owned(),
                        fidelity: ForeignFidelity::F0,
                        text,
                        pack_hint: None,
                        span: sp,
                    });
                }
            }

            if self.pos == before_pos && !self.is_eof() {
                let _ = self.bump();
            }
        }

        self.finalize_structs_and_fbs();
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

    /// Pre-scans `trait`, `struct`, and `impl` blocks so FB structs vs plain data structs
    /// are distinguished before parsing fields and function bodies.
    fn prescan_types(&mut self) {
        let mut structs = BTreeSet::new();
        let mut has_methods = BTreeSet::new();
        let mut idx = 0usize;
        while idx < self.tokens.len() {
            let kind = self.tokens.get(idx).map(|t| &t.kind);
            if matches!(kind, Some(TokenKind::KwTrait))
                && let Some(Token {
                    kind: TokenKind::Ident(n),
                    ..
                }) = self.tokens.get(idx.saturating_add(1))
            {
                self.iface_names.insert(n.clone());
            } else if matches!(kind, Some(TokenKind::KwStruct))
                && let Some(Token {
                    kind: TokenKind::Ident(n),
                    ..
                }) = self.tokens.get(idx.saturating_add(1))
                && n != "Program"
            {
                structs.insert(n.clone());
            } else if matches!(kind, Some(TokenKind::KwImpl)) {
                // `impl Trait for Target` or `impl Target`
                if let Some(Token {
                    kind: TokenKind::Ident(first),
                    ..
                }) = self.tokens.get(idx.saturating_add(1))
                {
                    if matches!(
                        self.tokens.get(idx.saturating_add(2)).map(|t| &t.kind),
                        Some(TokenKind::KwFor)
                    ) && let Some(Token {
                        kind: TokenKind::Ident(target),
                        ..
                    }) = self.tokens.get(idx.saturating_add(3))
                    {
                        if target != "Program" && first != "Default" {
                            has_methods.insert(target.clone());
                        }
                    } else if first != "Program" {
                        has_methods.insert(first.clone());
                    }
                }
            }
            idx = idx.saturating_add(1);
        }
        for s in structs {
            if has_methods.contains(&s) {
                self.fb_names.insert(s);
            } else {
                self.struct_names.insert(s);
            }
        }
    }

    fn prescan_signatures(&mut self) {
        let len = self.tokens.len();
        let mut idx = 0usize;
        let mut brace_depth = 0usize;
        let mut cur_impl_target: Option<String> = None;
        let mut impl_brace_depth: Option<usize> = None;

        while idx < len {
            let Some(tok) = self.tokens.get(idx).cloned() else {
                break;
            };
            if matches!(tok.kind, TokenKind::Eof) {
                break;
            }
            if matches!(tok.kind, TokenKind::LBrace) {
                brace_depth = brace_depth.saturating_add(1);
                idx = idx.saturating_add(1);
                continue;
            }
            if matches!(tok.kind, TokenKind::RBrace) {
                brace_depth = brace_depth.saturating_sub(1);
                if impl_brace_depth.is_some_and(|d| brace_depth < d) {
                    cur_impl_target = None;
                    impl_brace_depth = None;
                }
                idx = idx.saturating_add(1);
                continue;
            }
            if brace_depth == 0 && matches!(tok.kind, TokenKind::KwImpl) {
                let mut scan = idx.saturating_add(1);
                let mut first = None;
                while let Some(Token {
                    kind: TokenKind::Ident(seg),
                    ..
                }) = self.tokens.get(scan)
                {
                    first = Some(seg.clone());
                    scan = scan.saturating_add(1);
                    if matches!(
                        self.tokens.get(scan).map(|t| &t.kind),
                        Some(TokenKind::ColonColon)
                    ) {
                        scan = scan.saturating_add(1);
                    } else {
                        break;
                    }
                }
                let target = if matches!(
                    self.tokens.get(scan).map(|t| &t.kind),
                    Some(TokenKind::KwFor)
                ) && let Some(Token {
                    kind: TokenKind::Ident(t),
                    ..
                }) = self.tokens.get(scan.saturating_add(1))
                {
                    scan = scan.saturating_add(2);
                    Some(t.clone())
                } else {
                    first
                };
                while let Some(t) = self.tokens.get(scan) {
                    if matches!(t.kind, TokenKind::LBrace) {
                        cur_impl_target = target.filter(|t| t != "Program");
                        impl_brace_depth = Some(1);
                        break;
                    }
                    if matches!(t.kind, TokenKind::Semi | TokenKind::Eof) {
                        break;
                    }
                    scan = scan.saturating_add(1);
                }
            } else if (brace_depth == 0 || (brace_depth == 1 && cur_impl_target.is_some()))
                && matches!(tok.kind, TokenKind::KwFn)
                && let Some(Token {
                    kind: TokenKind::Ident(fn_name),
                    ..
                }) = self.tokens.get(idx.saturating_add(1)).cloned()
            {
                let mut scan = idx.saturating_add(2);
                let mut pdepth = 0usize;
                while let Some(ptok) = self.tokens.get(scan) {
                    if matches!(ptok.kind, TokenKind::LParen) {
                        pdepth = pdepth.saturating_add(1);
                    } else if matches!(ptok.kind, TokenKind::RParen) {
                        pdepth = pdepth.saturating_sub(1);
                        if pdepth == 0 {
                            scan = scan.saturating_add(1);
                            break;
                        }
                    } else if matches!(ptok.kind, TokenKind::Eof) {
                        break;
                    }
                    scan = scan.saturating_add(1);
                }
                if matches!(
                    self.tokens.get(scan).map(|t| &t.kind),
                    Some(TokenKind::Arrow)
                ) {
                    let saved = self.pos;
                    let saved_diag = self.diagnostics.len();
                    self.pos = scan.saturating_add(1);
                    let ret_ty = if self.eat(&TokenKind::Bang) {
                        TypeRef::Void
                    } else {
                        self.parse_type()
                    };
                    if self.diagnostics.len() == saved_diag {
                        if let Some(ref owner) = cur_impl_target {
                            self.predeclared_method_returns
                                .insert((owner.clone(), fn_name), ret_ty);
                        } else {
                            self.predeclared_fn_returns.insert(fn_name, ret_ty);
                        }
                    }
                    self.diagnostics.truncate(saved_diag);
                    self.pos = saved;
                }
            }
            idx = idx.saturating_add(1);
        }
    }

    fn parse_outer_attributes(&mut self) -> Vec<ParsedAttr> {
        let mut attrs = Vec::new();
        while matches!(self.peek().kind, TokenKind::Hash)
            && matches!(self.peek_n(1).kind, TokenKind::LBracket | TokenKind::Bang)
        {
            let start = self.bump().span; // `#`
            let _inner = self.eat(&TokenKind::Bang);
            let _ = self.expect(&TokenKind::LBracket, "`[`");
            let (name, _) = self.expect_ident("attribute");
            let mut args = BTreeMap::new();
            if self.eat(&TokenKind::LParen) {
                let mut depth = 1usize;
                while !self.is_eof() && depth > 0 {
                    if matches!(self.peek().kind, TokenKind::LParen) {
                        let _ = self.bump();
                        depth = depth.saturating_add(1);
                    } else if matches!(self.peek().kind, TokenKind::RParen) {
                        let _ = self.bump();
                        depth = depth.saturating_sub(1);
                    } else if let TokenKind::Ident(k) = self.peek().kind.clone() {
                        let _ = self.bump();
                        if self.eat(&TokenKind::Eq) {
                            let tok_val = self.bump().kind;
                            let val = if let TokenKind::Ident(v) | TokenKind::StrLit(v) = tok_val {
                                v
                            } else if let TokenKind::IntLit(n) = tok_val {
                                n.to_string()
                            } else if matches!(tok_val, TokenKind::KwTrue) {
                                "true".to_owned()
                            } else if matches!(tok_val, TokenKind::KwFalse) {
                                "false".to_owned()
                            } else {
                                String::new()
                            };
                            args.insert(k, val);
                        } else {
                            args.insert(k, String::new());
                        }
                        let _ = self.eat(&TokenKind::Comma);
                    } else {
                        let _ = self.bump();
                    }
                }
            }
            let end = self.expect(&TokenKind::RBracket, "`]`");
            attrs.push(ParsedAttr {
                name,
                args,
                span: start.merge(end),
            });
        }
        attrs
    }

    fn parse_visibility(&mut self) -> AccessModifier {
        if !self.eat(&TokenKind::KwPub) {
            return AccessModifier::Private;
        }
        if self.eat(&TokenKind::LParen) {
            let is_crate = self.eat(&TokenKind::KwCrate);
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                let _ = self.bump();
            }
            let _ = self.expect(&TokenKind::RParen, "`)`");
            if is_crate {
                return AccessModifier::Protected;
            }
        }
        AccessModifier::Public
    }

    fn parse_use_decl(&mut self, start_span: Span) {
        let _ = self.bump(); // `use`
        let line = self.peek().line;
        let is_crate = matches!(self.peek().kind, TokenKind::KwCrate);
        let is_self_mod = matches!(self.peek().kind, TokenKind::KwSelfLower);
        let is_super = matches!(&self.peek().kind, TokenKind::Ident(s) if s == "super");
        if is_crate || is_self_mod || is_super {
            let mut prefix_segs: Vec<String> = Vec::new();
            if is_crate {
                let _ = self.bump();
            } else if is_self_mod {
                let _ = self.bump();
                if let Some(ref cur) = self.current_mod_name {
                    for s in cur.split('.').filter(|s| !s.is_empty()) {
                        prefix_segs.push(s.to_owned());
                    }
                }
            } else {
                // `super` (may repeat `super::super::...`)
                let mut parent_segs: Vec<String> = self
                    .current_mod_name
                    .as_deref()
                    .map(|cur| {
                        cur.split('.')
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let _ = parent_segs.pop(); // drop current module leaf to reach enclosing package
                let _ = self.bump(); // first `super`
                while matches!(self.peek().kind, TokenKind::ColonColon)
                    && matches!(&self.peek_n(1).kind, TokenKind::Ident(s) if s == "super")
                {
                    let _ = self.bump(); // `::`
                    let _ = self.bump(); // `super`
                    let _ = parent_segs.pop();
                }
                prefix_segs = parent_segs;
            }

            let mut mod_segs: Vec<String> = prefix_segs;
            let mut imported_item: Option<String> = None;
            let mut has_glob_or_group = false;
            while self.eat(&TokenKind::ColonColon) {
                if matches!(self.peek().kind, TokenKind::Star | TokenKind::LBrace) {
                    has_glob_or_group = true;
                    break;
                }
                if let TokenKind::Ident(seg) = self.peek().kind.clone() {
                    let cur_path = mod_segs.join(".");
                    let next_path = if cur_path.is_empty() {
                        seg.clone()
                    } else {
                        format!("{cur_path}.{seg}")
                    };
                    let is_terminal = !matches!(self.peek_n(1).kind, TokenKind::ColonColon);
                    let known_parent_item = is_terminal
                        && !mod_segs.is_empty()
                        && self.known_modules.contains(&cur_path)
                        && !self.known_modules.contains(&next_path);
                    let looks_like_item = !mod_segs.is_empty()
                        && (seg.chars().next().is_some_and(char::is_uppercase)
                            || (seg.len() > 1
                                && seg.chars().all(|c| !c.is_alphabetic() || c.is_uppercase())));
                    if known_parent_item || (looks_like_item && is_terminal) {
                        let _ = self.bump();
                        imported_item = Some(seg);
                        break;
                    }
                    let _ = self.bump();
                    mod_segs.push(seg);
                } else {
                    break;
                }
            }
            let alias = if !has_glob_or_group && self.eat(&TokenKind::KwAs) {
                let (a, _) = self.expect_ident("use alias");
                if a.is_empty() { None } else { Some(a) }
            } else {
                None
            };
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Semi) {
                let _ = self.bump();
            }
            let _ = self.expect(&TokenKind::Semi, "`;`");
            if !mod_segs.is_empty() {
                let full_mod = mod_segs.join(".");
                self.imports.insert(format!("project.{full_mod}"));
                if let Some(item_name) = imported_item {
                    if let Some(a) = alias {
                        self.symbol_aliases.insert(a, item_name);
                    }
                } else if !has_glob_or_group {
                    let bound = alias.unwrap_or_else(|| {
                        mod_segs.last().cloned().unwrap_or_else(|| full_mod.clone())
                    });
                    self.module_aliases.insert(bound, full_mod);
                }
            }
            return;
        }
        let mut root_seg = String::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::Semi) {
            if root_seg.is_empty()
                && let TokenKind::Ident(id) = &self.peek().kind
            {
                root_seg = id.clone();
            }
            let _ = self.bump();
        }
        let end = self.expect(&TokenKind::Semi, "`;`");
        let full_span = start_span.merge(end);
        if root_seg == "dendri_hal" {
            self.imports.insert("std.rust.*".to_owned());
        } else {
            let raw = self
                .src
                .get(
                    usize::try_from(full_span.start).unwrap_or(0)
                        ..usize::try_from(full_span.end).unwrap_or(0),
                )
                .unwrap_or("")
                .trim()
                .to_owned();
            let id = self.fresh_id();
            self.attach_leading_comments(full_span.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            self.types.push(TypeDecl::Foreign {
                id,
                name: Some(format!("use_{root_seg}")),
                language: LanguageId::Rust.as_str().to_owned(),
                fidelity: ForeignFidelity::F0,
                text: raw,
                pack_hint: None,
                span: full_span,
            });
        }
    }

    fn parse_const_decl(&mut self, start_span: Span) {
        let const_tok = self.bump(); // `const`
        let (name, _) = self.expect_ident("const");
        let _ = self.expect(&TokenKind::Colon, "`:`");
        let ty = self.parse_type();
        let _ = self.expect(&TokenKind::Eq, "`=`");
        let mut init = self.parse_expr();
        if ty == TypeRef::scalar(ScalarType::Time) {
            init = coerce_expr_to_time(init);
        }
        let end = self.expect(&TokenKind::Semi, "`;`");
        let id = self.fresh_id();
        self.attach_leading_comments(start_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(const_tok.line, CommentAnchor::Node { id: id.clone() });
        self.data.push(DataDecl {
            id,
            name,
            scope: StorageScope::Const,
            ty,
            initial: Some(init),
            span: start_span.merge(end),
        });
    }

    fn parse_trait_decl(&mut self, start_span: Span) {
        let trait_tok = self.bump(); // `trait`
        let (name, _) = self.expect_ident("trait");
        let mut extends = Vec::new();
        if self.eat(&TokenKind::Colon) {
            loop {
                let (sup, _) = self.expect_ident("supertrait");
                if !sup.is_empty() {
                    extends.push(sup);
                }
                if !self.eat(&TokenKind::Plus) {
                    break;
                }
            }
        }
        let _ = self.expect(&TokenKind::LBrace, "`{`");
        let id = self.fresh_id();
        self.attach_leading_comments(start_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(trait_tok.line, CommentAnchor::Node { id: id.clone() });

        let mut methods = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            let _ = self.parse_outer_attributes();
            let _ = self.parse_visibility();
            if self.eat(&TokenKind::KwFn) {
                let (mname, _) = self.expect_ident("trait method");
                let params = self.parse_param_list();
                let return_type = if self.eat(&TokenKind::Arrow) {
                    self.parse_type()
                } else {
                    TypeRef::Void
                };
                let _ = self.expect(&TokenKind::Semi, "`;`");
                methods.push(MethodSignature {
                    name: mname,
                    params,
                    return_type,
                });
            } else if self.pos == before {
                let _ = self.bump();
            }
        }
        let end = self.expect(&TokenKind::RBrace, "`}`");
        self.types.push(TypeDecl::Interface {
            id,
            name,
            extends,
            methods,
            span: start_span.merge(end),
        });
    }

    fn parse_struct_decl(&mut self, start_span: Span) {
        let st_tok = self.bump(); // `struct`
        let (name, _) = self.expect_ident("struct");
        let _ = self.expect(&TokenKind::LBrace, "`{`");

        if name == "Program" {
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
                let before = self.pos;
                let f_start = self.peek().span;
                let f_line = self.peek().line;
                let _ = self.parse_visibility();
                let (fname, fspan) = self.expect_ident("Program field");
                let _ = self.expect(&TokenKind::Colon, "`:`");
                let fid = self.fresh_id();
                self.attach_leading_comments(
                    f_start.start,
                    CommentAnchor::Node { id: fid.clone() },
                );
                if let TokenKind::Ident(ty_name) = self.peek().kind.clone()
                    && let Some(hw_kind) = parse_hal_hw_type(&ty_name)
                {
                    let _ = self.bump();
                    let _ = self.eat(&TokenKind::Comma);
                    self.attach_trailing_comment(f_line, CommentAnchor::Node { id: fid.clone() });
                    self.program_hw_fields
                        .push((fid, fname.clone(), hw_kind, fspan));
                    self.hw_by_label.insert(fname, hw_kind);
                } else {
                    let fty = self.parse_type();
                    let _ = self.eat(&TokenKind::Comma);
                    self.attach_trailing_comment(f_line, CommentAnchor::Node { id: fid.clone() });
                    self.program_data_fields.push((fid, fname, fty, fspan));
                }
                if self.pos == before {
                    let _ = self.bump();
                }
            }
            let _ = self.expect(&TokenKind::RBrace, "`}`");
            return;
        }

        let id = self.fresh_id();
        self.attach_leading_comments(start_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(st_tok.line, CommentAnchor::Node { id: id.clone() });

        let mut fields = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            let f_start = self.peek().span;
            let f_line = self.peek().line;
            let _ = self.parse_visibility();
            let (fname, fspan) = self.expect_ident("field");
            let _ = self.expect(&TokenKind::Colon, "`:`");
            let fty = self.parse_type();
            let _ = self.eat(&TokenKind::Comma);
            let fid = self.fresh_id();
            self.attach_leading_comments(f_start.start, CommentAnchor::Node { id: fid.clone() });
            self.attach_trailing_comment(f_line, CommentAnchor::Node { id: fid.clone() });
            fields.push(ParsedStructField {
                id: fid,
                name: fname,
                ty: fty,
                span: fspan,
            });
            if self.pos == before {
                let _ = self.bump();
            }
        }
        let end = self.expect(&TokenKind::RBrace, "`}`");
        self.raw_structs.insert(
            name,
            RawStruct {
                id,
                fields,
                span: start_span.merge(end),
            },
        );
    }

    fn parse_enum_decl(&mut self, start_span: Span, attrs: &[ParsedAttr]) {
        let enum_tok = self.bump(); // `enum`
        let (name, _) = self.expect_ident("enum");
        let _ = self.expect(&TokenKind::LBrace, "`{`");

        let backing = attrs
            .iter()
            .find(|a| a.name == "repr")
            .and_then(|a| a.args.keys().next())
            .and_then(|s| parse_scalar_type_name(s))
            .unwrap_or_else(|| self.ctx.c_int_asl_type());

        let id = self.fresh_id();
        self.attach_leading_comments(start_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(enum_tok.line, CommentAnchor::Node { id: id.clone() });

        let mut variants = Vec::new();
        let mut next_val: i64 = 0;
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            let (vname, _) = self.expect_ident("enum variant");
            let val = if self.eat(&TokenKind::Eq) {
                let e = self.parse_expr();
                eval_const_int(&e)
                    .and_then(|n| i64::try_from(n).ok())
                    .unwrap_or(next_val)
            } else {
                next_val
            };
            next_val = val.saturating_add(1);
            let _ = self.eat(&TokenKind::Comma);
            variants.push(EnumVariant {
                name: vname,
                value: val,
            });
            if self.pos == before {
                let _ = self.bump();
            }
        }
        let end = self.expect(&TokenKind::RBrace, "`}`");
        self.types.push(TypeDecl::Enum {
            id,
            name,
            backing,
            variants,
            span: start_span.merge(end),
        });
    }

    fn parse_impl_block(&mut self) {
        let _ = self.bump(); // `impl`
        let (mut first_name, first_span) = self.expect_ident("impl target");
        while self.eat(&TokenKind::ColonColon) {
            let (seg, _) = self.expect_ident("impl path segment");
            if !seg.is_empty() {
                first_name = seg;
            }
        }
        let (trait_name, target_name) = if self.eat(&TokenKind::KwFor) {
            let (t, _) = self.expect_ident("impl target type");
            (Some(first_name), t)
        } else {
            (None, first_name)
        };
        let _ = self.expect(&TokenKind::LBrace, "`{`");

        if trait_name.as_deref() == Some("Default") {
            self.parse_default_impl_body(&target_name);
            let _ = self.expect(&TokenKind::RBrace, "`}`");
            return;
        }

        // Ignore `impl core::ops::Deref` / `impl DerefMut` forwarding helpers cleanly
        if matches!(trait_name.as_deref(), Some("Deref" | "DerefMut")) {
            let mut depth = 1usize;
            while !self.is_eof() && depth > 0 {
                let kind = self.bump().kind;
                if matches!(kind, TokenKind::LBrace) {
                    depth = depth.saturating_add(1);
                } else if matches!(kind, TokenKind::RBrace) {
                    depth = depth.saturating_sub(1);
                }
            }
            return;
        }

        if let Some(ref tr) = trait_name
            && target_name != "Program"
        {
            self.fb_implements
                .entry(target_name.clone())
                .or_default()
                .push(tr.clone());
        }

        if target_name == "Program" {
            self.parse_program_impl_body();
            let _ = self.expect(&TokenKind::RBrace, "`}`");
            return;
        }

        // FB trait or inherent `impl`
        let is_trait_impl = trait_name.is_some();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            let attrs = self.parse_outer_attributes();
            let fn_start = attrs.first().map_or_else(|| self.peek().span, |a| a.span);
            let vis = self.parse_visibility();
            if self.eat(&TokenKind::KwConst) {
                let const_line = self.peek().line;
                let (cname, _) = self.expect_ident("associated constant");
                let _ = self.expect(&TokenKind::Colon, "`:`");
                let cty = self.parse_type();
                let _ = self.expect(&TokenKind::Eq, "`=`");
                let init = self.parse_expr();
                let end = self.expect(&TokenKind::Semi, "`;`");
                let id = self.fresh_id();
                self.attach_leading_comments(
                    fn_start.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                self.attach_trailing_comment(const_line, CommentAnchor::Node { id: id.clone() });
                self.fb_const_values
                    .insert((target_name.clone(), cname.clone()), init.clone());
                self.fb_consts
                    .entry(target_name.clone())
                    .or_default()
                    .push(DataDecl {
                        id,
                        name: cname,
                        scope: StorageScope::Const,
                        ty: cty,
                        initial: Some(init),
                        span: fn_start.merge(end),
                    });
            } else if self.eat(&TokenKind::KwFn) {
                let fn_line = self.peek().line;
                let (mname, _) = self.expect_ident("method");
                let params = self.parse_param_list();
                let return_type = if self.eat(&TokenKind::Arrow) {
                    self.parse_type()
                } else {
                    TypeRef::Void
                };
                let id = self.fresh_id();
                self.attach_leading_comments(
                    fn_start.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                self.attach_trailing_comment(fn_line, CommentAnchor::Node { id: id.clone() });
                let prev_fb = self.in_fb_owner.replace(target_name.clone());
                let prev_vars = std::mem::replace(
                    &mut self.local_var_types,
                    params
                        .iter()
                        .map(|p| (p.name.clone(), p.ty.clone()))
                        .collect(),
                );
                let (locals, body, end_sp) = self.parse_block(true);
                self.local_var_types = prev_vars;
                self.in_fb_owner = prev_fb;

                if mname == "execute" && !is_trait_impl {
                    self.fb_execute.insert(target_name.clone(), (params, body));
                } else {
                    let access = if is_trait_impl {
                        AccessModifier::Public
                    } else {
                        vis
                    };
                    self.fb_methods
                        .entry(target_name.clone())
                        .or_default()
                        .push(Pou {
                            id,
                            name: mname,
                            kind: PouKind::Method {
                                owner_fb: target_name.clone(),
                                access,
                                return_type,
                            },
                            preferred_view: Some(AuthoringLanguage::Rust),
                            params,
                            locals,
                            body: PouBody::Statements(body),
                            span: fn_start.merge(end_sp),
                        });
                }
            } else if self.pos == before {
                let _ = self.bump();
            }
        }
        let _ = first_span;
        let _ = self.expect(&TokenKind::RBrace, "`}`");
    }

    fn parse_default_impl_body(&mut self, target_name: &str) {
        // Parse `fn default() -> Self { Self { field: expr, ... } }`
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            if self.eat(&TokenKind::KwFn) {
                let _ = self.expect_ident("default");
                let _ = self.parse_param_list();
                if self.eat(&TokenKind::Arrow) {
                    let _ = self.parse_type();
                }
                let _ = self.expect(&TokenKind::LBrace, "`{`");
                if self.eat(&TokenKind::KwSelfUpper)
                    || matches!(self.peek().kind, TokenKind::Ident(_))
                {
                    if !matches!(self.peek().kind, TokenKind::LBrace) {
                        let _ = self.bump();
                    }
                    let _ = self.expect(&TokenKind::LBrace, "`{`");
                    let inits = self.parse_struct_field_inits();
                    let _ = self.expect(&TokenKind::RBrace, "`}`");
                    self.fb_field_inits.insert(target_name.to_owned(), inits);
                }
                let _ = self.expect(&TokenKind::RBrace, "`}`");
            } else if self.pos == before {
                let _ = self.bump();
            }
        }
    }

    fn parse_program_impl_body(&mut self) {
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            let attrs = self.parse_outer_attributes();
            let fn_start = attrs.first().map_or_else(|| self.peek().span, |a| a.span);
            let _vis = self.parse_visibility();
            if self.eat(&TokenKind::KwFn) {
                let fn_line = self.peek().line;
                let (mname, _) = self.expect_ident("Program method");
                let params = self.parse_param_list();
                let return_type = if self.eat(&TokenKind::Arrow) {
                    self.parse_type()
                } else {
                    TypeRef::Void
                };

                if mname == "new" {
                    self.parse_program_new_body();
                    continue;
                }

                let id = self.fresh_id();
                self.attach_leading_comments(
                    fn_start.start,
                    CommentAnchor::Node { id: id.clone() },
                );
                self.attach_trailing_comment(fn_line, CommentAnchor::Node { id: id.clone() });

                let prev_in_prog = std::mem::replace(&mut self.in_program_impl, true);
                let prev_vars = std::mem::replace(
                    &mut self.local_var_types,
                    params
                        .iter()
                        .map(|p| (p.name.clone(), p.ty.clone()))
                        .collect(),
                );
                let (locals, body, end_sp) = self.parse_block(true);
                self.local_var_types = prev_vars;
                self.in_program_impl = prev_in_prog;

                let (pou_name, pou_kind) = if let Some(irq) = attrs
                    .iter()
                    .find(|a| a.name == "dendri_irq" || a.name == "irq")
                {
                    let pin_label = irq.args.get("pin").cloned().unwrap_or_default();
                    if !self.hw_by_label.contains_key(&pin_label) {
                        self.push_err(
                            ErrorCode::ErrUnresolvedIsr,
                            irq.span,
                            format!("unknown pin label `{pin_label}` in `#[dendri_irq]`"),
                        );
                    }
                    let edge = match irq.args.get("edge").map(String::as_str) {
                        Some("falling") => InterruptEdge::Falling,
                        Some("change") => InterruptEdge::Change,
                        Some("low") => InterruptEdge::Low,
                        Some("high") => InterruptEdge::High,
                        _ => InterruptEdge::Rising,
                    };
                    let mut bad_spans = Vec::new();
                    find_blocking_calls(&body, &mut bad_spans);
                    for sp in bad_spans {
                        self.push_err(
                            ErrorCode::ErrIsrForbiddenOp,
                            sp,
                            "blocking `delay_ms`/`delay_us` is forbidden inside an interrupt handler",
                        );
                    }
                    (
                        mname,
                        PouKind::Ob {
                            ob: ObKind::HwInt {
                                pin_label,
                                edge,
                                priority: 1,
                            },
                        },
                    )
                } else if mname == "setup" && params.is_empty() {
                    (
                        "OB_STARTUP".to_owned(),
                        PouKind::Ob {
                            ob: ObKind::Startup,
                        },
                    )
                } else if (mname == "loop_tick" || mname == "loop_step") && params.is_empty() {
                    ("OB_MAIN".to_owned(), PouKind::Ob { ob: ObKind::Main })
                } else {
                    (mname, PouKind::Fc { return_type })
                };

                self.pous.push(Pou {
                    id,
                    name: pou_name,
                    kind: pou_kind,
                    preferred_view: Some(AuthoringLanguage::Rust),
                    params,
                    locals,
                    body: PouBody::Statements(body),
                    span: fn_start.merge(end_sp),
                });
            } else if self.pos == before {
                let _ = self.bump();
            }
        }
    }

    fn parse_program_new_body(&mut self) {
        let _ = self.expect(&TokenKind::LBrace, "`{`");
        let mut field_inits: BTreeMap<String, Expr> = BTreeMap::new();
        if self.eat(&TokenKind::KwSelfUpper)
            || matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Program")
        {
            if !matches!(self.peek().kind, TokenKind::LBrace) {
                let _ = self.bump();
            }
            let _ = self.expect(&TokenKind::LBrace, "`{`");
            field_inits = self.parse_struct_field_inits();
            let _ = self.expect(&TokenKind::RBrace, "`}`");
        }
        let _ = self.expect(&TokenKind::RBrace, "`}`");

        // Reconcile hardware bindings from `Program::new()` constructors (`PinOut::new(...)`, etc.)
        let hw_fields = std::mem::take(&mut self.program_hw_fields);
        for (id, label, hw_kind, span) in hw_fields {
            if let Some(init_expr) = field_inits.get(&label) {
                self.register_hw_from_ctor(id, label, hw_kind, init_expr, span);
            }
        }

        // Reconcile non-const board data fields from `Program::new()` initializers
        let data_fields = std::mem::take(&mut self.program_data_fields);
        for (id, name, ty, span) in data_fields {
            let init = field_inits
                .remove(&name)
                .map(|e| {
                    if ty == TypeRef::scalar(ScalarType::Time) {
                        coerce_expr_to_time(e)
                    } else {
                        e
                    }
                })
                .filter(|e| !is_default_or_repeat_array_init(e, &ty));
            self.data.push(DataDecl {
                id,
                name,
                scope: StorageScope::Var,
                ty,
                initial: init,
                span,
            });
        }
    }

    fn register_hw_from_ctor(
        &mut self,
        id: NodeId,
        label: String,
        hw_kind: HardwareKind,
        ctor_expr: &Expr,
        span: Span,
    ) {
        self.imports.insert("std.rust.*".to_owned());
        let ExprKind::Call { args, .. } = &ctor_expr.kind else {
            self.push_err(
                ErrorCode::ErrUnknownPort,
                span,
                format!("expected HAL pin constructor for `{label}`"),
            );
            return;
        };

        let pin_variant = args.first().and_then(|a| extract_path_tail(&a.value));
        let Some(port) = pin_variant
            .as_deref()
            .and_then(|v| resolve_pin_variant(v, self.ctx))
        else {
            self.push_err(
                ErrorCode::ErrUnknownPort,
                ctor_expr.span,
                format!(
                    "unknown hardware pin `{}` for `{label}` on `{}`",
                    pin_variant.as_deref().unwrap_or("<missing>"),
                    self.ctx.profile_id
                ),
            );
            return;
        };

        if !is_known_port(&port, self.ctx) {
            self.push_err(
                ErrorCode::ErrUnknownPort,
                ctor_expr.span,
                format!("unknown port `{port}` on `{}`", self.ctx.profile_id),
            );
            return;
        }

        if self.used_pins.contains_key(&port) {
            self.push_err(
                ErrorCode::ErrHardwarePinConflict,
                ctor_expr.span,
                format!("hardware pin `{port}` is bound more than once"),
            );
        } else {
            self.used_pins.insert(port.clone(), ctor_expr.span);
        }

        let pull = match hw_kind {
            HardwareKind::DigitalIn | HardwareKind::DigitalBidirectional => {
                match args
                    .get(1)
                    .and_then(|a| extract_path_tail(&a.value))
                    .as_deref()
                {
                    Some("Up") => {
                        if !supports_pull(&port, false, self.ctx) {
                            self.push_err(
                                ErrorCode::ErrPinCapabilityMismatch,
                                ctor_expr.span,
                                format!("port `{port}` does not support `Pull::Up`"),
                            );
                        }
                        PullMode::PullUp
                    }
                    Some("Down") => {
                        if !supports_pull(&port, true, self.ctx) {
                            self.push_err(
                                ErrorCode::ErrPinCapabilityMismatch,
                                ctor_expr.span,
                                format!("port `{port}` does not support `Pull::Down`"),
                            );
                        }
                        PullMode::PullDown
                    }
                    _ => PullMode::None,
                }
            }
            HardwareKind::DigitalOut => {
                if !supports_digital_out(&port, self.ctx) {
                    self.push_err(
                        ErrorCode::ErrPinCapabilityMismatch,
                        ctor_expr.span,
                        format!("port `{port}` is input-only and does not support `PinOut`"),
                    );
                }
                PullMode::None
            }
            HardwareKind::AnalogIn => {
                if !supports_analog_in(&port, self.ctx) {
                    self.push_err(
                        ErrorCode::ErrPinCapabilityMismatch,
                        ctor_expr.span,
                        format!("port `{port}` does not support analog input `AdcPin`"),
                    );
                }
                PullMode::None
            }
            HardwareKind::PwmOut => {
                if !supports_pwm(&port, self.ctx) {
                    self.push_err(
                        ErrorCode::ErrPinCapabilityMismatch,
                        ctor_expr.span,
                        format!("port `{port}` does not support PWM output `PwmPin`"),
                    );
                }
                PullMode::None
            }
            HardwareKind::AnalogOut | HardwareKind::BusPin => PullMode::None,
        };

        let (codec, range) = match hw_kind {
            HardwareKind::AnalogIn => (
                Some(default_adc_codec_id(self.ctx)),
                Some(default_analog_range(self.ctx)),
            ),
            HardwareKind::PwmOut => (Some(default_pwm_codec_id(self.ctx)), None),
            HardwareKind::DigitalIn
            | HardwareKind::DigitalOut
            | HardwareKind::DigitalBidirectional
            | HardwareKind::AnalogOut
            | HardwareKind::BusPin => (None, None),
        };

        self.hardware.push(HardwareBinding {
            id,
            label,
            pin: port,
            kind: hw_kind,
            pull,
            active_low: false,
            codec,
            range,
            span,
        });
    }

    fn parse_top_level_fn(&mut self, start_span: Span, _attrs: &[ParsedAttr]) {
        let fn_tok = self.bump(); // `fn`
        let (name, _) = self.expect_ident("function");
        let params = self.parse_param_list();
        let return_type = if self.eat(&TokenKind::Arrow) {
            if self.eat(&TokenKind::Bang) {
                TypeRef::Void
            } else {
                self.parse_type()
            }
        } else {
            TypeRef::Void
        };
        if name == "main" && params.is_empty() {
            self.parse_rust_main_lifecycle(start_span, fn_tok.line);
            return;
        }
        let id = self.fresh_id();
        self.attach_leading_comments(start_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(fn_tok.line, CommentAnchor::Node { id: id.clone() });
        let prev_vars = std::mem::replace(
            &mut self.local_var_types,
            params
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
        );
        let (locals, body, end_sp) = self.parse_block(true);
        self.local_var_types = prev_vars;
        let (pou_name, pou_kind) = if name == "setup" && params.is_empty() {
            (
                "OB_STARTUP".to_owned(),
                PouKind::Ob {
                    ob: ObKind::Startup,
                },
            )
        } else if (name == "loop_tick" || name == "loop_step") && params.is_empty() {
            ("OB_MAIN".to_owned(), PouKind::Ob { ob: ObKind::Main })
        } else {
            (name, PouKind::Fc { return_type })
        };
        self.pous.push(Pou {
            id,
            name: pou_name,
            kind: pou_kind,
            preferred_view: Some(AuthoringLanguage::Rust),
            params,
            locals,
            body: PouBody::Statements(body),
            span: start_span.merge(end_sp),
        });
    }

    /// Lowers embedded-style `fn main() { <init>; loop { <tick> } }` (or `while true { ... }`)
    /// into canonical `OB_STARTUP` + `OB_MAIN`, hoisting prefix `let` state into board `data`.
    fn parse_rust_main_lifecycle(&mut self, start_span: Span, fn_line: u32) {
        let _ = self.expect(&TokenKind::LBrace, "`{`");
        let mut prefix_locals: Vec<DataDecl> = Vec::new();
        let mut prefix_stmts: Vec<Stmt> = Vec::new();
        let mut main_loop: Option<(Vec<DataDecl>, Vec<Stmt>, Span)> = None;

        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            if matches!(self.peek().kind, TokenKind::KwLet) && main_loop.is_none() {
                let (mut decls, mut stmts) = self.parse_local_let_many(!prefix_stmts.is_empty());
                prefix_locals.append(&mut decls);
                prefix_stmts.append(&mut stmts);
            } else if matches!(self.peek().kind, TokenKind::KwLoop)
                && matches!(self.peek_n(1).kind, TokenKind::LBrace)
                && main_loop.is_none()
            {
                let loop_start = self.bump().span; // `loop`
                let (loop_locals, loop_body, loop_end) = self.parse_block(true);
                main_loop = Some((loop_locals, loop_body, loop_start.merge(loop_end)));
            } else if matches!(self.peek().kind, TokenKind::KwWhile)
                && matches!(self.peek_n(1).kind, TokenKind::KwTrue)
                && matches!(self.peek_n(2).kind, TokenKind::LBrace)
                && main_loop.is_none()
            {
                let loop_start = self.bump().span; // `while`
                let _ = self.bump(); // `true`
                let (loop_locals, loop_body, loop_end) = self.parse_block(true);
                main_loop = Some((loop_locals, loop_body, loop_start.merge(loop_end)));
            } else if let Some(st) = self.parse_stmt() {
                prefix_stmts.push(st);
            }
            if self.pos == before {
                let _ = self.bump();
            }
        }
        let end_sp = self.expect(&TokenKind::RBrace, "`}`");
        let full_span = start_span.merge(end_sp);

        if let Some((loop_locals, loop_body, loop_span)) = main_loop {
            for decl in prefix_locals {
                self.data.push(decl);
            }
            if !prefix_stmts.is_empty() {
                let sid = self.fresh_id();
                self.attach_leading_comments(
                    start_span.start,
                    CommentAnchor::Node { id: sid.clone() },
                );
                self.attach_trailing_comment(fn_line, CommentAnchor::Node { id: sid.clone() });
                self.pous.push(Pou {
                    id: sid,
                    name: "OB_STARTUP".to_owned(),
                    kind: PouKind::Ob {
                        ob: ObKind::Startup,
                    },
                    preferred_view: Some(AuthoringLanguage::Rust),
                    params: Vec::new(),
                    locals: Vec::new(),
                    body: PouBody::Statements(prefix_stmts),
                    span: full_span,
                });
            }
            let mid = self.fresh_id();
            if self.pous.is_empty() {
                self.attach_leading_comments(
                    start_span.start,
                    CommentAnchor::Node { id: mid.clone() },
                );
                self.attach_trailing_comment(fn_line, CommentAnchor::Node { id: mid.clone() });
            }
            self.pous.push(Pou {
                id: mid,
                name: "OB_MAIN".to_owned(),
                kind: PouKind::Ob { ob: ObKind::Main },
                preferred_view: Some(AuthoringLanguage::Rust),
                params: Vec::new(),
                locals: loop_locals,
                body: PouBody::Statements(loop_body),
                span: loop_span,
            });
        } else {
            let id = self.fresh_id();
            self.attach_leading_comments(start_span.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(fn_line, CommentAnchor::Node { id: id.clone() });
            self.pous.push(Pou {
                id,
                name: "OB_MAIN".to_owned(),
                kind: PouKind::Ob { ob: ObKind::Main },
                preferred_view: Some(AuthoringLanguage::Rust),
                params: Vec::new(),
                locals: prefix_locals,
                body: PouBody::Statements(prefix_stmts),
                span: full_span,
            });
        }
    }

    fn finalize_structs_and_fbs(&mut self) {
        let structs = std::mem::take(&mut self.raw_structs);
        for (name, rs) in structs {
            if self.fb_names.contains(&name) {
                let mut inits = self.fb_field_inits.remove(&name).unwrap_or_default();
                let mut base_fb_opt: Option<String> = None;
                let mut locals: Vec<DataDecl> = Vec::new();
                for f in rs.fields {
                    if f.name == "base"
                        && let TypeRef::Fb {
                            fb_kind: FbKind::User { fb_name },
                        } = &f.ty
                    {
                        base_fb_opt = Some(fb_name.clone());
                        continue;
                    }
                    let initial = inits
                        .remove(&f.name)
                        .map(|e| {
                            if f.ty == TypeRef::scalar(ScalarType::Time) {
                                coerce_expr_to_time(e)
                            } else {
                                e
                            }
                        })
                        .filter(|e| !is_default_or_repeat_array_init(e, &f.ty));
                    locals.push(DataDecl {
                        id: f.id,
                        name: f.name,
                        scope: StorageScope::Var,
                        ty: f.ty,
                        initial,
                        span: f.span,
                    });
                }
                if let Some(mut consts) = self.fb_consts.remove(&name) {
                    locals.append(&mut consts);
                }
                if let Some(base_fb) = base_fb_opt {
                    let ext_id = self.fresh_id();
                    self.types.push(TypeDecl::Extends {
                        id: ext_id,
                        fb_name: name.clone(),
                        base_fb,
                        span: rs.span,
                    });
                }
                if let Some(ifaces) = self.fb_implements.remove(&name) {
                    let impl_id = self.fresh_id();
                    self.types.push(TypeDecl::Implements {
                        id: impl_id,
                        fb_name: name.clone(),
                        interfaces: ifaces,
                        span: rs.span,
                    });
                }
                let (fb_params, fb_body) = self.fb_execute.remove(&name).unwrap_or_default();
                self.pous.push(Pou {
                    id: rs.id,
                    name: name.clone(),
                    kind: PouKind::Fb,
                    preferred_view: Some(AuthoringLanguage::Rust),
                    params: fb_params,
                    locals,
                    body: PouBody::Statements(fb_body),
                    span: rs.span,
                });
                if let Some(methods) = self.fb_methods.remove(&name) {
                    self.pous.extend(methods);
                }
            } else {
                let fields: Vec<StructField> = rs
                    .fields
                    .into_iter()
                    .map(|f| StructField {
                        name: f.name,
                        ty: f.ty,
                    })
                    .collect();
                self.types.push(TypeDecl::Struct {
                    id: rs.id,
                    name,
                    fields,
                    span: rs.span,
                });
            }
        }
    }

    fn reconcile_loop_vars_and_code_types(&mut self) {
        let mut fb_extends: BTreeMap<String, String> = BTreeMap::new();
        for td in &self.types {
            if let TypeDecl::Extends {
                fb_name, base_fb, ..
            } = td
            {
                fb_extends.insert(fb_name.clone(), base_fb.clone());
            }
        }
        for sib in &self.ctx.sibling_modules {
            for (fb_name, base_fb) in &sib.fb_extends {
                fb_extends
                    .entry(fb_name.clone())
                    .or_insert_with(|| base_fb.clone());
            }
        }
        if !self.fb_const_values.is_empty() || !fb_extends.is_empty() {
            for decl in &mut self.data {
                if let Some(init) = &mut decl.initial {
                    resolve_fb_const_expr(init, &self.fb_const_values, None, &fb_extends);
                }
            }
            for pou in &mut self.pous {
                let owner_fb = match &pou.kind {
                    PouKind::Method { owner_fb, .. } => Some(owner_fb.clone()),
                    PouKind::Fb => Some(pou.name.clone()),
                    PouKind::Ob { .. } | PouKind::Fc { .. } => None,
                };
                for l in &mut pou.locals {
                    if let Some(init) = &mut l.initial {
                        resolve_fb_const_expr(
                            init,
                            &self.fb_const_values,
                            owner_fb.as_deref(),
                            &fb_extends,
                        );
                    }
                }
                if let PouBody::Statements(stmts) = &mut pou.body {
                    resolve_fb_const_stmts(
                        stmts,
                        &self.fb_const_values,
                        owner_fb.as_deref(),
                        &fb_extends,
                    );
                }
            }
        }
        let int_ty = TypeRef::scalar(self.ctx.c_int_asl_type());
        let mut assigned_code_globals: BTreeMap<String, String> = BTreeMap::new();
        for pou in &self.pous {
            if let PouBody::Statements(stmts) = &pou.body {
                collect_code_assigned_vars(stmts, &mut assigned_code_globals);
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
        }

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
                    let id = NodeId::new(format!("rs_{next_id:04}"));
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

    fn parse_struct_field_inits(&mut self) -> BTreeMap<String, Expr> {
        let mut map = BTreeMap::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            let (fname, _) = self.expect_ident("field init");
            let _ = self.expect(&TokenKind::Colon, "`:`");
            let val = self.parse_expr();
            let _ = self.eat(&TokenKind::Comma);
            if !fname.is_empty() {
                map.insert(fname, val);
            }
            if self.pos == before {
                let _ = self.bump();
            }
        }
        map
    }

    fn parse_param_list(&mut self) -> Vec<ParamDecl> {
        let _ = self.expect(&TokenKind::LParen, "`(`");
        let mut params = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
            let before = self.pos;
            // Skip `&self`, `&mut self`, `self`, `mut self`
            if self.eat(&TokenKind::Amp) {
                let _ = self.eat(&TokenKind::KwMut);
                if self.eat(&TokenKind::KwSelfLower) {
                    let _ = self.eat(&TokenKind::Comma);
                    continue;
                }
            } else if (self.eat(&TokenKind::KwMut) && self.eat(&TokenKind::KwSelfLower))
                || self.eat(&TokenKind::KwSelfLower)
            {
                let _ = self.eat(&TokenKind::Comma);
                continue;
            }

            let _ = self.eat(&TokenKind::KwMut);
            let (pname, _) = self.expect_ident("parameter");
            let _ = self.expect(&TokenKind::Colon, "`:`");
            let is_mut_ref = if self.eat(&TokenKind::Amp) {
                self.eat(&TokenKind::KwMut)
            } else {
                false
            };
            let ty = self.parse_type();
            if !pname.is_empty() {
                let dir = if is_mut_ref || matches!(ty, TypeRef::Fb { .. }) {
                    ParamDirection::InOut
                } else {
                    ParamDirection::In
                };
                params.push(ParamDecl {
                    name: pname,
                    direction: dir,
                    ty,
                    default_value: None,
                });
            }
            let _ = self.eat(&TokenKind::Comma);
            if self.pos == before {
                let _ = self.bump();
            }
        }
        let _ = self.expect(&TokenKind::RParen, "`)`");
        params
    }

    fn parse_block(&mut self, collect_locals: bool) -> (Vec<DataDecl>, Vec<Stmt>, Span) {
        let _ = self.expect(&TokenKind::LBrace, "`{`");
        let mut locals = Vec::new();
        let mut stmts = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            if collect_locals && matches!(self.peek().kind, TokenKind::KwLet) {
                let (mut decls, mut init_stmts) = self.parse_local_let_many(!stmts.is_empty());
                for d in &decls {
                    self.local_var_types.insert(d.name.clone(), d.ty.clone());
                }
                locals.append(&mut decls);
                stmts.append(&mut init_stmts);
            } else if let Some(st) = self.parse_stmt() {
                stmts.push(st);
            }
            if self.pos == before {
                let _ = self.bump();
            }
        }
        let end = self.expect(&TokenKind::RBrace, "`}`");
        (locals, stmts, end)
    }

    fn parse_local_let_many(&mut self, has_prior_stmts: bool) -> (Vec<DataDecl>, Vec<Stmt>) {
        let let_tok = self.bump(); // `let`
        // Tuple destructuring: `let (a, mut b) = (e1, e2);`
        if self.eat(&TokenKind::LParen) {
            let mut bindings: Vec<(bool, String, Span)> = Vec::new();
            while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                let is_mut = self.eat(&TokenKind::KwMut);
                let (bname, bsp) = self.expect_ident("tuple binding");
                if !bname.is_empty() {
                    bindings.push((is_mut, bname, bsp));
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let _ = self.expect(&TokenKind::RParen, "`)`");
            let _ = self.expect(&TokenKind::Eq, "`=`");
            let mut exprs: Vec<Expr> = Vec::new();
            if self.eat(&TokenKind::LParen) {
                while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
                    let e = self.parse_expr();
                    exprs.push(e);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let _ = self.expect(&TokenKind::RParen, "`)`");
            } else {
                exprs.push(self.parse_expr());
            }
            let end = self.expect(&TokenKind::Semi, "`;`");
            let mut decls = Vec::with_capacity(bindings.len());
            let mut stmts = Vec::new();
            for (idx, (is_mut, name, bsp)) in bindings.into_iter().enumerate() {
                let init_expr = exprs.get(idx).cloned();
                let (decl, init_stmt) = self.build_let_decl_and_ctor(LetBindingSpec {
                    full_span: let_tok.span.merge(end),
                    line: let_tok.line,
                    is_mut,
                    name,
                    explicit_ty: None,
                    init_expr,
                    name_sp: bsp,
                    has_prior_stmts: has_prior_stmts || !stmts.is_empty(),
                });
                decls.push(decl);
                if let Some(st) = init_stmt {
                    stmts.push(st);
                }
            }
            return (decls, stmts);
        }

        let is_mut = self.eat(&TokenKind::KwMut);
        let (name, name_sp) = self.expect_ident("local variable");
        let explicit_ty = if self.eat(&TokenKind::Colon) {
            Some(self.parse_type())
        } else {
            None
        };
        let init_expr = if self.eat(&TokenKind::Eq) {
            Some(self.parse_expr())
        } else {
            None
        };
        let end = self.expect(&TokenKind::Semi, "`;`");
        let (decl, init_stmt) = self.build_let_decl_and_ctor(LetBindingSpec {
            full_span: let_tok.span.merge(end),
            line: let_tok.line,
            is_mut,
            name,
            explicit_ty,
            init_expr,
            name_sp,
            has_prior_stmts,
        });
        let stmts = init_stmt.into_iter().collect();
        (vec![decl], stmts)
    }

    fn build_let_decl_and_ctor(&mut self, spec: LetBindingSpec) -> (DataDecl, Option<Stmt>) {
        let LetBindingSpec {
            full_span,
            line,
            is_mut,
            name,
            explicit_ty,
            init_expr,
            name_sp,
            has_prior_stmts,
        } = spec;
        // Recognize FB constructor `let mut ctrl = LevelController::new(a, b);`
        if let Some(Expr {
            kind: ExprKind::Call { callee, args },
            span: call_span,
        }) = &init_expr
            && let Some((cls, method)) = callee.split_once("::")
            && matches!(method, "new" | "init")
            && self.fb_names.contains(cls)
        {
            let fb_ty = TypeRef::Fb {
                fb_kind: FbKind::User {
                    fb_name: cls.to_owned(),
                },
            };
            let id = self.fresh_id();
            self.attach_leading_comments(full_span.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            let call_id = self.fresh_id();
            let decl = DataDecl {
                id,
                name: name.clone(),
                scope: StorageScope::Var,
                ty: explicit_ty.unwrap_or(fb_ty),
                initial: None,
                span: full_span,
            };
            let init_stmt = Stmt::new(
                call_id,
                StmtKind::MethodCall {
                    receiver: LValue::Var {
                        name,
                        span: name_sp,
                    },
                    method: "init".to_owned(),
                    args: args.clone(),
                },
                *call_span,
            );
            return (decl, Some(init_stmt));
        }

        let ty = explicit_ty.unwrap_or_else(|| {
            init_expr.as_ref().map_or_else(
                || TypeRef::scalar(self.ctx.c_int_asl_type()),
                |e| self.infer_expr_type(e),
            )
        });
        let coerced_init = init_expr.map(|e| {
            if ty == TypeRef::scalar(ScalarType::Time) {
                coerce_expr_to_time(e)
            } else {
                e
            }
        });
        let initial = coerced_init.filter(|e| !is_default_or_repeat_array_init(e, &ty));
        if let Some(runtime_expr) = initial.as_ref()
            && (has_prior_stmts || !is_pure_const_literal(runtime_expr))
        {
            let decl_id = self.fresh_id();
            let stmt_id = self.fresh_id();
            self.attach_leading_comments(
                full_span.start,
                CommentAnchor::Node {
                    id: stmt_id.clone(),
                },
            );
            self.attach_trailing_comment(
                line,
                CommentAnchor::Node {
                    id: stmt_id.clone(),
                },
            );
            let decl = DataDecl {
                id: decl_id,
                name: name.clone(),
                scope: StorageScope::Var,
                ty: ty.clone(),
                initial: default_scalar_literal_for_type(&ty, full_span),
                span: full_span,
            };
            let assign_stmt = Stmt::new(
                stmt_id,
                StmtKind::Assign {
                    target: LValue::Var {
                        name,
                        span: name_sp,
                    },
                    value: runtime_expr.clone(),
                },
                full_span,
            );
            return (decl, Some(assign_stmt));
        }
        let id = self.fresh_id();
        self.attach_leading_comments(full_span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
        let decl = DataDecl {
            id,
            name,
            scope: if is_mut {
                StorageScope::Var
            } else {
                StorageScope::Const
            },
            ty,
            initial,
            span: full_span,
        };
        (decl, None)
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        let tok = self.peek().clone();
        let line = tok.line;
        if matches!(tok.kind, TokenKind::Semi) {
            let _ = self.bump();
            return None;
        }
        if matches!(tok.kind, TokenKind::KwIf) {
            return Some(self.parse_if_stmt());
        }
        if matches!(tok.kind, TokenKind::KwWhile) {
            return Some(self.parse_while_stmt());
        }
        if matches!(tok.kind, TokenKind::KwFor) {
            return Some(self.parse_for_stmt());
        }
        if matches!(tok.kind, TokenKind::KwMatch) {
            return Some(self.parse_match_stmt());
        }
        if matches!(tok.kind, TokenKind::KwBreak) {
            let sp = self.bump().span;
            let end = self.expect(&TokenKind::Semi, "`;`");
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
            return Some(Stmt::new(id, StmtKind::Break, sp.merge(end)));
        }
        if matches!(tok.kind, TokenKind::KwContinue) {
            let sp = self.bump().span;
            let end = self.expect(&TokenKind::Semi, "`;`");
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
            return Some(Stmt::new(id, StmtKind::Continue, sp.merge(end)));
        }
        if matches!(tok.kind, TokenKind::KwReturn) {
            let sp = self.bump().span;
            let value = if matches!(self.peek().kind, TokenKind::Semi) {
                None
            } else {
                Some(self.parse_expr())
            };
            let end = self.expect(&TokenKind::Semi, "`;`");
            let id = self.fresh_id();
            self.attach_leading_comments(sp.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            return Some(Stmt::new(id, StmtKind::Return { value }, sp.merge(end)));
        }
        if matches!(tok.kind, TokenKind::KwLoop)
            || (matches!(tok.kind, TokenKind::Ident(_))
                && matches!(self.peek_n(1).kind, TokenKind::Bang))
        {
            // Unsupported macro invocation (`println!(...)`, `assert!(...)`) or `loop { ... }` -> Foreign(F0)
            let (text, sp) = self.consume_foreign_stmt(tok.span);
            let id = self.fresh_id();
            self.attach_leading_comments(sp.start, CommentAnchor::Node { id: id.clone() });
            self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });
            return Some(Stmt::new(
                id,
                StmtKind::Foreign {
                    language: LanguageId::Rust.as_str().to_owned(),
                    fidelity: ForeignFidelity::F0,
                    text,
                    pack_hint: None,
                },
                sp,
            ));
        }

        Some(self.parse_simple_stmt())
    }

    fn parse_if_stmt(&mut self) -> Stmt {
        let start = self.bump(); // `if`
        let id = self.fresh_id();
        self.attach_leading_comments(start.span.start, CommentAnchor::Node { id: id.clone() });
        let condition = self.parse_expr();
        self.attach_trailing_comment(start.line, CommentAnchor::Node { id: id.clone() });
        let (_, then_body, mut end_sp) = self.parse_block(false);

        let mut elif_arms = Vec::new();
        let mut else_body = Vec::new();
        while self.eat(&TokenKind::KwElse) {
            if self.eat(&TokenKind::KwIf) {
                let c = self.parse_expr();
                let (_, b, sp) = self.parse_block(false);
                end_sp = sp;
                elif_arms.push(ElifArm {
                    condition: c,
                    body: b,
                });
            } else {
                let (_, b, sp) = self.parse_block(false);
                end_sp = sp;
                else_body = b;
                break;
            }
        }
        Stmt::new(
            id,
            StmtKind::If {
                condition,
                then_body,
                elif_arms,
                else_body,
            },
            start.span.merge(end_sp),
        )
    }

    fn parse_while_stmt(&mut self) -> Stmt {
        let start = self.bump(); // `while`
        let id = self.fresh_id();
        self.attach_leading_comments(start.span.start, CommentAnchor::Node { id: id.clone() });
        let condition = self.parse_expr();
        self.attach_trailing_comment(start.line, CommentAnchor::Node { id: id.clone() });
        self.in_loop_depth = self.in_loop_depth.saturating_add(1);
        let (_, body, end_sp) = self.parse_block(false);
        self.in_loop_depth = self.in_loop_depth.saturating_sub(1);
        Stmt::new(
            id,
            StmtKind::While { condition, body },
            start.span.merge(end_sp),
        )
    }

    fn parse_for_stmt(&mut self) -> Stmt {
        let start = self.bump(); // `for`
        let id = self.fresh_id();
        self.attach_leading_comments(start.span.start, CommentAnchor::Node { id: id.clone() });
        let (counter, _) = self.expect_ident("loop counter");
        let _ = self.expect(&TokenKind::KwIn, "`in`");

        let had_paren = self.eat(&TokenKind::LParen);
        let from = self.parse_expr();
        let inclusive = if self.eat(&TokenKind::DotDotEq) {
            true
        } else {
            let _ = self.expect(&TokenKind::DotDot, "`..` or `..=`");
            false
        };
        let to = self.parse_expr();
        if had_paren {
            let _ = self.expect(&TokenKind::RParen, "`)`");
        }
        let step = if self.eat(&TokenKind::Dot) {
            let (m, _) = self.expect_ident("step_by");
            if m == "step_by" {
                let _ = self.expect(&TokenKind::LParen, "`(`");
                let s = self.parse_expr();
                let _ = self.expect(&TokenKind::RParen, "`)`");
                s
            } else {
                Expr::new(ExprKind::Literal(Literal::Int(1)), start.span)
            }
        } else {
            Expr::new(ExprKind::Literal(Literal::Int(1)), start.span)
        };

        self.attach_trailing_comment(start.line, CommentAnchor::Node { id: id.clone() });
        self.in_loop_depth = self.in_loop_depth.saturating_add(1);
        let (_, body, end_sp) = self.parse_block(false);
        self.in_loop_depth = self.in_loop_depth.saturating_sub(1);
        Stmt::new(
            id,
            StmtKind::For {
                counter,
                from,
                to,
                step,
                inclusive,
                body,
            },
            start.span.merge(end_sp),
        )
    }

    fn parse_match_stmt(&mut self) -> Stmt {
        let start = self.bump(); // `match`
        let id = self.fresh_id();
        self.attach_leading_comments(start.span.start, CommentAnchor::Node { id: id.clone() });
        let scrutinee = self.parse_expr();
        self.attach_trailing_comment(start.line, CommentAnchor::Node { id: id.clone() });
        let _ = self.expect(&TokenKind::LBrace, "`{`");

        let mut cases = Vec::new();
        let mut default = None;
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RBrace) {
            let before = self.pos;
            if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "_") {
                let _ = self.bump();
                let _ = self.expect(&TokenKind::FatArrow, "`=>`");
                let body = self.parse_match_arm_body();
                if !body.is_empty() {
                    default = Some(body);
                }
            } else {
                let mut patterns = Vec::new();
                loop {
                    let lo = self.parse_expr();
                    if self.eat(&TokenKind::DotDotEq) {
                        let hi = self.parse_expr();
                        patterns.push(CasePattern::Range { start: lo, end: hi });
                    } else {
                        patterns.push(CasePattern::Value(lo));
                    }
                    if !self.eat(&TokenKind::Pipe) {
                        break;
                    }
                }
                let _ = self.expect(&TokenKind::FatArrow, "`=>`");
                let body = self.parse_match_arm_body();
                cases.push(SwitchCase { patterns, body });
            }
            let _ = self.eat(&TokenKind::Comma);
            if self.pos == before {
                let _ = self.bump();
            }
        }
        let end = self.expect(&TokenKind::RBrace, "`}`");
        Stmt::new(
            id,
            StmtKind::Switch {
                scrutinee,
                cases,
                default,
            },
            start.span.merge(end),
        )
    }

    fn parse_match_arm_body(&mut self) -> Vec<Stmt> {
        if matches!(self.peek().kind, TokenKind::LBrace) {
            let (_, body, _) = self.parse_block(false);
            body
        } else {
            self.parse_stmt().into_iter().collect()
        }
    }

    fn parse_simple_stmt(&mut self) -> Stmt {
        let start_tok = self.peek().clone();
        let line = start_tok.line;
        let lhs = self.parse_expr();

        // Direct assignment `lhs = rhs;`
        if self.eat(&TokenKind::Eq) {
            let mut rhs = self.parse_expr();
            if matches!(
                self.try_infer_expr_type(&lhs),
                Some(TypeRef::Scalar {
                    ty: ScalarType::Time
                })
            ) {
                rhs = coerce_expr_to_time(rhs);
            }
            let end = self.expect(&TokenKind::Semi, "`;`");
            let sp = lhs.span.merge(end);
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

        // Compound assignment `+=`, `-=`, etc.
        let aug_op = if matches!(self.peek().kind, TokenKind::PlusEq) {
            Some(BinaryOp::Add)
        } else if matches!(self.peek().kind, TokenKind::MinusEq) {
            Some(BinaryOp::Sub)
        } else if matches!(self.peek().kind, TokenKind::StarEq) {
            Some(BinaryOp::Mul)
        } else if matches!(self.peek().kind, TokenKind::SlashEq) {
            Some(BinaryOp::Div)
        } else if matches!(self.peek().kind, TokenKind::PercentEq) {
            Some(BinaryOp::Mod)
        } else if matches!(self.peek().kind, TokenKind::AmpEq) {
            Some(BinaryOp::BitAnd)
        } else if matches!(self.peek().kind, TokenKind::PipeEq) {
            Some(BinaryOp::BitOr)
        } else if matches!(self.peek().kind, TokenKind::CaretEq) {
            Some(BinaryOp::BitXor)
        } else if matches!(self.peek().kind, TokenKind::ShlEq) {
            Some(BinaryOp::Shl)
        } else if matches!(self.peek().kind, TokenKind::ShrEq) {
            Some(BinaryOp::Shr)
        } else {
            None
        };

        if let Some(op) = aug_op {
            let _ = self.bump();
            let rhs = self.parse_expr();
            let end = self.expect(&TokenKind::Semi, "`;`");
            let sp = lhs.span.merge(end);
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
                    "invalid compound assignment target",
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

        let end = if self.eat(&TokenKind::Semi) {
            self.peek().span
        } else {
            lhs.span
        };
        let sp = lhs.span.merge(end);
        let id = self.fresh_id();
        self.attach_leading_comments(start_tok.span.start, CommentAnchor::Node { id: id.clone() });
        self.attach_trailing_comment(line, CommentAnchor::Node { id: id.clone() });

        match lhs.kind {
            ExprKind::Call { callee, args } => Stmt::new(id, StmtKind::Call { callee, args }, sp),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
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
                    if method == "execute"
                        && let Some(fb_kind) = self.resolve_lvalue_fb_kind(&recv_lv)
                    {
                        let inputs = self.map_fb_execute_inputs(&fb_kind, args);
                        return Stmt::new(
                            id,
                            StmtKind::FbInvoke {
                                instance: recv_lv,
                                inputs,
                            },
                            sp,
                        );
                    }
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
                            language: LanguageId::Rust.as_str().to_owned(),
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
                // Tail return expression inside a function body (no trailing `;`)
                Stmt::new(id, StmtKind::Return { value: Some(lhs) }, sp)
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
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "set_high") => {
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
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "set_low") => {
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
            (HardwareKind::DigitalOut | HardwareKind::DigitalBidirectional, "write")
                if args.len() == 1 =>
            {
                let v = args.first()?.value.clone();
                Some(Stmt::new(
                    id,
                    StmtKind::Call {
                        callee: "DIGITAL_WRITE".to_owned(),
                        args: vec![
                            pin_arg,
                            CallArg {
                                name: None,
                                value: v,
                                span,
                            },
                        ],
                    },
                    span,
                ))
            }
            (HardwareKind::PwmOut, "write_duty_code" | "write_duty_u16") if args.len() == 1 => {
                let v = args.first()?.value.clone();
                let pwm_codec =
                    if method == "write_duty_u16" && self.ctx.codecs.contains_key("mpy_pwm_u16") {
                        "mpy_pwm_u16".to_owned()
                    } else {
                        default_pwm_codec_id(self.ctx)
                    };
                let max_n = self
                    .ctx
                    .codecs
                    .get(&pwm_codec)
                    .map_or(65_535_i128, |c| i128::from(c.n_max));
                if let Some(cval) = eval_const_int(&v)
                    && !(0..=max_n).contains(&cval)
                {
                    self.push_warn(
                        ErrorCode::WarnDutyClamped,
                        v.span,
                        format!(
                            "`{method}({cval})` exceeds PWM range [0, {max_n}] for `{pwm_codec}` and will clamp"
                        ),
                    );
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
        self.parse_expr_bp(0, 0)
    }

    fn parse_expr_bp(&mut self, min_bp: u8, depth: usize) -> Expr {
        if depth > 64 {
            let sp = self.peek().span;
            self.push_err(
                ErrorCode::ErrRecursionDepth,
                sp,
                "expression nesting exceeds Rust parser depth limit",
            );
            return Expr::new(ExprKind::Literal(Literal::Int(0)), sp);
        }

        let mut lhs = self.parse_prefix(depth);
        let mut last_was_cmp = false;

        loop {
            // Postfix: `as Type`, `::Path`, `.field`, `.method(...)`, `[index]`, `(args...)`
            if matches!(self.peek().kind, TokenKind::KwAs) {
                let _ = self.bump();
                let target_ty = self.parse_type();
                let sp = lhs.span.merge(self.peek().span);
                lhs = match target_ty {
                    TypeRef::Scalar {
                        ty: ScalarType::Real,
                    } => {
                        let callee = if matches!(
                            self.try_infer_expr_type(&lhs),
                            Some(TypeRef::Scalar {
                                ty: ScalarType::Dint
                            })
                        ) {
                            "DINT_TO_REAL"
                        } else {
                            "TO_REAL"
                        };
                        Expr::new(
                            ExprKind::Call {
                                callee: callee.to_owned(),
                                args: vec![CallArg {
                                    name: None,
                                    value: lhs,
                                    span: sp,
                                }],
                            },
                            sp,
                        )
                    }
                    TypeRef::Scalar {
                        ty: ScalarType::Lreal,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_LREAL".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Sint,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_SINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Int,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_INT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Lint,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_LINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Time,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_TIME".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Usint | ScalarType::Byte,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_USINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Uint | ScalarType::Word,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_UINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Udint | ScalarType::Dword,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_UDINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Ulint | ScalarType::Lword,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_ULINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    TypeRef::Scalar {
                        ty: ScalarType::Bool,
                    } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_BOOL".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                    // `index as usize` -> strip Rust-only indexing cast transparently
                    TypeRef::Named { ref name } if name == "usize" => lhs,
                    TypeRef::Void
                    | TypeRef::Scalar { .. }
                    | TypeRef::Array { .. }
                    | TypeRef::Named { .. }
                    | TypeRef::Fb { .. } => Expr::new(
                        ExprKind::Call {
                            callee: "TO_DINT".to_owned(),
                            args: vec![CallArg {
                                name: None,
                                value: lhs,
                                span: sp,
                            }],
                        },
                        sp,
                    ),
                };
                last_was_cmp = false;
                continue;
            }
            if matches!(self.peek().kind, TokenKind::ColonColon) {
                let _ = self.bump();
                let (seg, seg_sp) = self.expect_ident("path segment");
                let sp = lhs.span.merge(seg_sp);
                if let ExprKind::Ident(base) = lhs.kind {
                    if base == "Self" && self.in_fb_owner.is_some() {
                        lhs = Expr::new(
                            ExprKind::Field {
                                base: Box::new(Expr::new(ExprKind::Ident("THIS".to_owned()), sp)),
                                field: seg,
                            },
                            sp,
                        );
                    } else if self.module_aliases.contains_key(&base) {
                        lhs = Expr::new(ExprKind::Ident(seg), sp);
                    } else {
                        lhs = Expr::new(ExprKind::Ident(format!("{base}::{seg}")), sp);
                    }
                } else {
                    lhs = Expr::new(
                        ExprKind::Field {
                            base: Box::new(lhs),
                            field: seg,
                        },
                        sp,
                    );
                }
                last_was_cmp = false;
                continue;
            }
            if matches!(self.peek().kind, TokenKind::Dot) {
                let _ = self.bump();
                let (field, fspan) = self.expect_ident("field or method");
                if self.eat(&TokenKind::LParen) {
                    let args = self.parse_call_args(depth);
                    let end_sp = self.expect(&TokenKind::RParen, "`)`");
                    let sp = lhs.span.merge(end_sp);
                    lhs = self.lower_method_call_expr(lhs, field, args, sp);
                } else if matches!(&lhs.kind, ExprKind::Ident(s) if s == "__PROGRAM_SELF__") {
                    lhs = Expr::new(ExprKind::Ident(field), lhs.span.merge(fspan));
                } else if matches!(&lhs.kind, ExprKind::Ident(s) if s == "THIS")
                    && field == "base"
                    && self.in_fb_owner.is_some()
                {
                    lhs = Expr::new(ExprKind::Ident("SUPER".to_owned()), lhs.span.merge(fspan));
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
                    "chained comparisons are not allowed; use explicit `&&`",
                );
            }
            let _ = self.bump();
            let mut rhs = self.parse_expr_bp(r_bp, depth.saturating_add(1));
            if matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
            ) {
                let lhs_is_time = matches!(
                    self.try_infer_expr_type(&lhs),
                    Some(TypeRef::Scalar {
                        ty: ScalarType::Time
                    })
                );
                let rhs_is_time = matches!(
                    self.try_infer_expr_type(&rhs),
                    Some(TypeRef::Scalar {
                        ty: ScalarType::Time
                    })
                );
                if lhs_is_time {
                    rhs = coerce_expr_to_time(rhs);
                } else if rhs_is_time {
                    lhs = coerce_expr_to_time(lhs);
                }
            }
            let sp = lhs.span.merge(rhs.span);
            let final_op = if op == BinaryOp::BitXor
                && matches!(
                    self.infer_expr_type(&lhs),
                    TypeRef::Scalar {
                        ty: ScalarType::Bool
                    }
                )
                && matches!(
                    self.infer_expr_type(&rhs),
                    TypeRef::Scalar {
                        ty: ScalarType::Bool
                    }
                ) {
                BinaryOp::Xor
            } else {
                op
            };
            lhs = Expr::new(
                ExprKind::Binary {
                    op: final_op,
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
        } else if matches!(tok.kind, TokenKind::KwSelfUpper) {
            let _ = self.bump();
            Expr::new(ExprKind::Ident("Self".to_owned()), tok.span)
        } else if matches!(tok.kind, TokenKind::KwSelfLower) {
            let _ = self.bump();
            let name = if self.in_fb_owner.is_some() {
                "THIS".to_owned()
            } else if self.in_program_impl {
                "__PROGRAM_SELF__".to_owned()
            } else {
                "self".to_owned()
            };
            let mapped = self.symbol_aliases.get(&name).cloned().unwrap_or(name);
            Expr::new(ExprKind::Ident(mapped), tok.span)
        } else if let TokenKind::Ident(name) = tok.kind {
            let _ = self.bump();
            // Macro expression `vec![...]`, `format!(...)` -> Expr::Foreign(F0)
            if matches!(self.peek().kind, TokenKind::Bang) {
                let _ = self.bump();
                let end_sp = self.skip_delimited_group();
                let sp = tok.span.merge(end_sp);
                let raw = self
                    .src
                    .get(
                        usize::try_from(sp.start).unwrap_or(0)
                            ..usize::try_from(sp.end).unwrap_or(0),
                    )
                    .unwrap_or("")
                    .to_owned();
                return Expr::new(
                    ExprKind::Foreign {
                        language: LanguageId::Rust.as_str().to_owned(),
                        text: raw,
                    },
                    sp,
                );
            }
            let mapped = self.symbol_aliases.get(&name).cloned().unwrap_or(name);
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
        } else if matches!(tok.kind, TokenKind::Bang) {
            let _ = self.bump();
            let operand = self.parse_expr_bp(90, depth.saturating_add(1));
            let sp = tok.span.merge(operand.span);
            let op = match self.try_infer_expr_type(&operand) {
                Some(TypeRef::Scalar { ty })
                    if ty.is_signed_int() || ty.is_unsigned_int() || ty.is_bitstring() =>
                {
                    UnaryOp::BitNot
                }
                Some(_) | None => UnaryOp::Not,
            };
            Expr::new(
                ExprKind::Unary {
                    op,
                    operand: Box::new(operand),
                },
                sp,
            )
        } else if matches!(tok.kind, TokenKind::Amp) {
            let _ = self.bump();
            let _ = self.eat(&TokenKind::KwMut);
            self.parse_expr_bp(90, depth.saturating_add(1))
        } else if matches!(tok.kind, TokenKind::Star) {
            let _ = self.bump();
            self.parse_expr_bp(90, depth.saturating_add(1))
        } else if matches!(tok.kind, TokenKind::KwIf) {
            // Conditional expression `if cond { then_expr } else { else_expr }` -> `SEL(cond, else_expr, then_expr)`
            let _ = self.bump(); // `if`
            let cond = self.parse_expr_bp(0, depth.saturating_add(1));
            let _ = self.expect(&TokenKind::LBrace, "`{`");
            let then_expr = self.parse_expr_bp(0, depth.saturating_add(1));
            let _ = self.expect(&TokenKind::RBrace, "`}`");
            let _ = self.expect(&TokenKind::KwElse, "`else`");
            let (else_expr, end_sp) = if matches!(self.peek().kind, TokenKind::KwIf) {
                let e = self.parse_expr_bp(0, depth.saturating_add(1));
                let s = e.span;
                (e, s)
            } else {
                let _ = self.expect(&TokenKind::LBrace, "`{`");
                let e = self.parse_expr_bp(0, depth.saturating_add(1));
                let s = self.expect(&TokenKind::RBrace, "`}`");
                (e, s)
            };
            let sp = tok.span.merge(end_sp);
            self.imports.insert("std.iec.math".to_owned());
            Expr::new(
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
                            span: then_expr.span,
                            value: then_expr,
                        },
                    ],
                },
                sp,
            )
        } else if matches!(tok.kind, TokenKind::LParen) {
            let _ = self.bump();
            let inner = self.parse_expr_bp(0, depth.saturating_add(1));
            let _ = self.expect(&TokenKind::RParen, "`)`");
            inner
        } else if matches!(tok.kind, TokenKind::LBracket) {
            let end_sp = self.skip_delimited_group();
            let sp = tok.span.merge(end_sp);
            let raw = self
                .src
                .get(usize::try_from(sp.start).unwrap_or(0)..usize::try_from(sp.end).unwrap_or(0))
                .unwrap_or("[]")
                .to_owned();
            Expr::new(
                ExprKind::Foreign {
                    language: LanguageId::Rust.as_str().to_owned(),
                    text: raw,
                },
                sp,
            )
        } else {
            self.push_err(
                ErrorCode::ErrTomlSyntax,
                tok.span,
                format!("unexpected token `{:?}` in Rust expression", tok.kind),
            );
            let _ = self.bump();
            Expr::new(ExprKind::Literal(Literal::Int(0)), tok.span)
        }
    }

    fn parse_call_args(&mut self, depth: usize) -> Vec<CallArg> {
        let mut args = Vec::new();
        while !self.is_eof() && !matches!(self.peek().kind, TokenKind::RParen) {
            let before = self.pos;
            let value = self.parse_expr_bp(0, depth.saturating_add(1));
            let sp = value.span;
            args.push(CallArg {
                name: None,
                value,
                span: sp,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            if self.pos == before {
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
            "String::from"
                if let [argument] = args.as_slice()
                    && let ExprKind::Literal(Literal::String(text)) = &argument.value.kind =>
            {
                Expr::new(ExprKind::Literal(Literal::String(text.clone())), span)
            }
            "delay_ms" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "WAIT_TIME".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "delay_us" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "WAIT_TIME_US".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "millis" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "MILLIS".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "micros" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "MICROS".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "time_diff" | "TIME_DIFF" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "TIME_DIFF".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "hal_println" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "Serial.println".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "pin_config" | "PIN_CONFIG" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "PIN_CONFIG".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "digital_write" | "DIGITAL_WRITE" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "DIGITAL_WRITE".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "digital_read" | "DIGITAL_READ" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "DIGITAL_READ".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "pwm_set_freq" | "PWM_SET_FREQ" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "PWM_SET_FREQ".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "pwm_write_u16" | "PWM_WRITE_U16" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "PWM_WRITE_U16".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "adc_read_u16" | "ADC_READ_U16" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "ADC_READ_U16".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "pulse_in_us" | "PULSE_IN_US" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "PULSE_IN_US".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "i2c_init" | "I2C_INIT" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "I2C_INIT".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "i2c_write_byte" | "I2C_WRITE_BYTE" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "I2C_WRITE_BYTE".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "irq_attach" | "IRQ_ATTACH" => {
                self.imports.insert("std.rust.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "IRQ_ATTACH".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "str_len" | "STR_LEN" => {
                self.imports.insert("std.iec.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "STR_LEN".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "str_char_at" | "STR_CHAR_AT" => {
                self.imports.insert("std.iec.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "STR_CHAR_AT".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "str_ord" | "STR_ORD" => {
                self.imports.insert("std.iec.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "STR_ORD".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "str_concat" | "STR_CONCAT" => {
                self.imports.insert("std.iec.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "STR_CONCAT".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "int_to_str_pad" | "INT_TO_STR_PAD" => {
                self.imports.insert("std.iec.*".to_owned());
                Expr::new(
                    ExprKind::Call {
                        callee: "INT_TO_STR_PAD".to_owned(),
                        args,
                    },
                    span,
                )
            }
            "to_bool" | "TO_BOOL" => Expr::new(
                ExprKind::Call {
                    callee: "TO_BOOL".to_owned(),
                    args,
                },
                span,
            ),
            "to_dint" | "TO_DINT" => Expr::new(
                ExprKind::Call {
                    callee: "TO_DINT".to_owned(),
                    args,
                },
                span,
            ),
            "to_udint" | "TO_UDINT" => Expr::new(
                ExprKind::Call {
                    callee: "TO_UDINT".to_owned(),
                    args,
                },
                span,
            ),
            "to_real" | "TO_REAL" => Expr::new(
                ExprKind::Call {
                    callee: "TO_REAL".to_owned(),
                    args,
                },
                span,
            ),
            "to_lreal" | "TO_LREAL" => Expr::new(
                ExprKind::Call {
                    callee: "TO_LREAL".to_owned(),
                    args,
                },
                span,
            ),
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
        // Hardware Pin/ADC read methods (`btn.read()`, `pot.read_code()`, `pot.read_u16()`)
        if let ExprKind::Ident(ref label) = receiver.kind
            && let Some(&hw_kind) = self.hw_by_label.get(label)
        {
            match (hw_kind, method.as_str()) {
                (
                    HardwareKind::DigitalIn
                    | HardwareKind::DigitalOut
                    | HardwareKind::DigitalBidirectional,
                    "read",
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
                (HardwareKind::AnalogIn, "read_code") if args.is_empty() => {
                    let codec_id = default_adc_codec_id(self.ctx);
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
                (HardwareKind::AnalogIn, "read_u16") if args.is_empty() => {
                    let codec_id = if self.ctx.codecs.contains_key("mpy_adc_u16") {
                        "mpy_adc_u16".to_owned()
                    } else {
                        default_adc_codec_id(self.ctx)
                    };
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

        // Standard numeric methods (`x.abs()`, `a.min(b)`, `a.max(b)`)
        if method == "abs" && args.is_empty() {
            return Expr::new(
                ExprKind::Call {
                    callee: "ABS".to_owned(),
                    args: vec![CallArg {
                        name: None,
                        value: receiver,
                        span,
                    }],
                },
                span,
            );
        }
        if method == "wrapping_sub" && args.len() == 1 {
            let mut full = vec![CallArg {
                name: None,
                value: receiver,
                span,
            }];
            full.extend(args);
            return Expr::new(
                ExprKind::Call {
                    callee: "TIME_DIFF".to_owned(),
                    args: full,
                },
                span,
            );
        }
        if method == "clamp" && args.len() == 2 {
            let mut full = vec![CallArg {
                name: None,
                value: receiver,
                span,
            }];
            full.extend(args);
            return Expr::new(
                ExprKind::Call {
                    callee: "CLAMP".to_owned(),
                    args: full,
                },
                span,
            );
        }
        if (method == "min" || method == "max") && args.len() == 1 {
            let mut full = vec![CallArg {
                name: None,
                value: receiver,
                span,
            }];
            full.extend(args);
            return Expr::new(
                ExprKind::Call {
                    callee: if method == "min" {
                        "MIN".to_owned()
                    } else {
                        "MAX".to_owned()
                    },
                    args: full,
                },
                span,
            );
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

    fn parse_type(&mut self) -> TypeRef {
        if self.eat(&TokenKind::Amp) {
            if matches!(&self.peek().kind, TokenKind::Lifetime(name) if name == "static") {
                let _ = self.bump();
            }
            let (name, span) = self.expect_ident("borrowed type");
            if name == "str" {
                return TypeRef::scalar(ScalarType::String { max_len: 128 });
            }
            self.push_err(
                ErrorCode::ErrUnsupportedCapability,
                span,
                "Rust reference types other than string slices have no ASL value mapping",
            );
            return TypeRef::Void;
        }
        if self.eat(&TokenKind::LParen) {
            let _ = self.expect(&TokenKind::RParen, "`)`");
            return TypeRef::Void;
        }
        if self.eat(&TokenKind::LBracket) {
            let elem = self.parse_type();
            let _ = self.expect(&TokenKind::Semi, "`;`");
            let len_expr = self.parse_expr();
            let len = eval_const_int(&len_expr)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0);
            let _ = self.expect(&TokenKind::RBracket, "`]`");
            return TypeRef::Array {
                elem: Box::new(elem),
                len,
            };
        }
        if self.eat(&TokenKind::KwSelfUpper) {
            return TypeRef::Named {
                name: "Self".to_owned(),
            };
        }
        let (name, _) = self.expect_ident("type");
        if let Some(s) = parse_scalar_type_name(&name) {
            return TypeRef::scalar(s);
        }
        if matches!(name.as_str(), "String" | "str") {
            return TypeRef::scalar(ScalarType::String { max_len: 128 });
        }
        if let Some(std_fb) = parse_standard_fb_kind(&name) {
            return TypeRef::Fb { fb_kind: std_fb };
        }
        if self.fb_names.contains(&name) {
            return TypeRef::Fb {
                fb_kind: FbKind::User { fb_name: name },
            };
        }
        TypeRef::Named { name }
    }

    fn lookup_var_type(&self, name: &str) -> Option<&TypeRef> {
        if let Some(ty) = self.local_var_types.get(name) {
            return Some(ty);
        }
        if let Some(owner) = self.in_fb_owner.as_deref()
            && let Some(rs) = self.raw_structs.get(owner)
            && let Some(f) = rs.fields.iter().find(|f| f.name == name)
        {
            return Some(&f.ty);
        }
        if let Some((_, _, ty, _)) = self
            .program_data_fields
            .iter()
            .find(|(_, n, _, _)| n == name)
        {
            return Some(ty);
        }
        self.data.iter().find(|d| d.name == name).map(|d| &d.ty)
    }

    fn resolve_lvalue_fb_kind(&self, lv: &LValue) -> Option<FbKind> {
        match lv {
            LValue::Var { name, .. } => match self.lookup_var_type(name)? {
                TypeRef::Fb { fb_kind } => Some(fb_kind.clone()),
                TypeRef::Void | TypeRef::Scalar { .. } | TypeRef::Array { .. } | TypeRef::Named { .. } => {
                    None
                }
            },
            LValue::Field { base, field, .. } => {
                if let Some(FbKind::User { fb_name }) = self.resolve_lvalue_fb_kind(base)
                    && let Some(rs) = self.raw_structs.get(&fb_name)
                    && let Some(f) = rs.fields.iter().find(|f| f.name == *field)
                    && let TypeRef::Fb { fb_kind } = &f.ty
                {
                    return Some(fb_kind.clone());
                }
                None
            }
            LValue::Index { .. } => None,
        }
    }

    fn map_fb_execute_inputs(&self, fb_kind: &FbKind, args: Vec<CallArg>) -> Vec<(String, Expr)> {
        let canonical: Option<&'static [&'static str]> = match fb_kind {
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
        };
        if let Some(names) = canonical {
            let is_timer = matches!(fb_kind, FbKind::Ton | FbKind::Tof | FbKind::Tp);
            return args
                .into_iter()
                .enumerate()
                .map(|(i, a)| {
                    let pname = names
                        .get(i)
                        .copied()
                        .unwrap_or("IN")
                        .to_owned();
                    let val = if is_timer && pname == "PT" {
                        coerce_expr_to_time(a.value)
                    } else {
                        a.value
                    };
                    (pname, val)
                })
                .collect();
        }
        if let FbKind::User { fb_name } = fb_kind {
            let param_specs: Vec<ParamDecl> = if let Some((ps, _)) = self.fb_execute.get(fb_name) {
                ps.clone()
            } else if let Some(pou) = self
                .pous
                .iter()
                .find(|p| p.name == *fb_name && matches!(p.kind, PouKind::Fb))
            {
                pou.params.clone()
            } else {
                Vec::new()
            };
            if !param_specs.is_empty() {
                return args
                    .into_iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let (pname, is_time) = match param_specs.get(i) {
                            Some(p) => (
                                p.name.clone(),
                                p.ty == TypeRef::scalar(ScalarType::Time),
                            ),
                            None => (format!("in_{i}"), false),
                        };
                        let val = if is_time {
                            coerce_expr_to_time(a.value)
                        } else {
                            a.value
                        };
                        (pname, val)
                    })
                    .collect();
            }
        }
        args.into_iter()
            .enumerate()
            .map(|(i, a)| (format!("in_{i}"), a.value))
            .collect()
    }

    fn infer_expr_type(&self, expr: &Expr) -> TypeRef {
        self.try_infer_expr_type(expr)
            .unwrap_or_else(|| TypeRef::scalar(self.ctx.c_int_asl_type()))
    }

    fn try_infer_expr_type(&self, expr: &Expr) -> Option<TypeRef> {
        match &expr.kind {
            ExprKind::Literal(Literal::Bool(_)) => Some(TypeRef::scalar(ScalarType::Bool)),
            ExprKind::Literal(Literal::Int(_)) => {
                Some(TypeRef::scalar(self.ctx.c_int_asl_type()))
            }
            ExprKind::Literal(Literal::Float(_)) => Some(TypeRef::scalar(ScalarType::Real)),
            ExprKind::Literal(Literal::TimeUs(_)) => Some(TypeRef::scalar(ScalarType::Time)),
            ExprKind::Literal(Literal::String(_)) => {
                Some(TypeRef::scalar(ScalarType::String { max_len: 128 }))
            }
            ExprKind::Ident(name) => {
                if name == "THIS"
                    && let Some(owner) = self.in_fb_owner.as_deref()
                {
                    return Some(TypeRef::Fb {
                        fb_kind: FbKind::User {
                            fb_name: owner.to_owned(),
                        },
                    });
                }
                if name == "SUPER"
                    && let Some(owner) = self.in_fb_owner.as_deref()
                    && let Some(rs) = self.raw_structs.get(owner)
                    && let Some(base_f) = rs.fields.iter().find(|f| f.name == "base")
                {
                    return Some(base_f.ty.clone());
                }
                if let Some(ty) = self.lookup_var_type(name) {
                    return Some(ty.clone());
                }
                if let Some(hk) = self.hw_by_label.get(name) {
                    return Some(match hk {
                        HardwareKind::DigitalIn
                        | HardwareKind::DigitalOut
                        | HardwareKind::DigitalBidirectional => TypeRef::scalar(ScalarType::Bool),
                        HardwareKind::AnalogIn
                        | HardwareKind::AnalogOut
                        | HardwareKind::PwmOut
                        | HardwareKind::BusPin => TypeRef::scalar(self.ctx.c_int_asl_type()),
                    });
                }
                None
            }
            ExprKind::Index { base, .. } => match self.try_infer_expr_type(base)? {
                TypeRef::Array { elem, .. } => Some(*elem),
                TypeRef::Void
                | TypeRef::Scalar { .. }
                | TypeRef::Named { .. }
                | TypeRef::Fb { .. } => None,
            },
            ExprKind::Field { base, field } => {
                if matches!(
                    field.as_str(),
                    "Q" | "QU" | "QD" | "Q1" | "DONE" | "NDR" | "BUSY" | "ERROR"
                ) {
                    return Some(TypeRef::scalar(ScalarType::Bool));
                }
                if field == "ET" {
                    return Some(TypeRef::scalar(ScalarType::Time));
                }
                match self.try_infer_expr_type(base)? {
                    TypeRef::Named { name }
                    | TypeRef::Fb {
                        fb_kind: FbKind::User { fb_name: name },
                    } => {
                        if let Some(rs) = self.raw_structs.get(&name)
                            && let Some(f) = rs.fields.iter().find(|f| f.name == *field)
                        {
                            return Some(f.ty.clone());
                        }
                        if let Some(td) = self
                            .types
                            .iter()
                            .find(|t| matches!(t, TypeDecl::Struct { name: sn, .. } if sn == &name))
                            && let TypeDecl::Struct { fields, .. } = td
                            && let Some(f) = fields.iter().find(|f| f.name == *field)
                        {
                            return Some(f.ty.clone());
                        }
                        None
                    }
                    TypeRef::Void
                    | TypeRef::Scalar { .. }
                    | TypeRef::Array { .. }
                    | TypeRef::Fb { .. } => None,
                }
            }
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::Not => Some(TypeRef::scalar(ScalarType::Bool)),
                UnaryOp::Neg | UnaryOp::Pos | UnaryOp::BitNot => self.try_infer_expr_type(operand),
            },
            ExprKind::Binary { op, left, .. } => match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Xor
                | BinaryOp::Or => Some(TypeRef::scalar(ScalarType::Bool)),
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
                | BinaryOp::Shr => self.try_infer_expr_type(left),
            },
            ExprKind::Call { callee, .. } => {
                if matches!(
                    callee.as_str(),
                    "String::new" | "STR_CHAR_AT" | "STR_CONCAT" | "INT_TO_STR_PAD"
                ) {
                    return Some(TypeRef::scalar(ScalarType::String { max_len: 128 }));
                }
                if matches!(
                    callee.as_str(),
                    "TO_BOOL" | "I2C_WRITE_BYTE" | "DIGITAL_READ"
                ) {
                    return Some(TypeRef::scalar(ScalarType::Bool));
                }
                if matches!(callee.as_str(), "TO_SINT") {
                    return Some(TypeRef::scalar(ScalarType::Sint));
                }
                if matches!(callee.as_str(), "TO_INT") {
                    return Some(TypeRef::scalar(ScalarType::Int));
                }
                if matches!(callee.as_str(), "TO_DINT") {
                    return Some(TypeRef::scalar(ScalarType::Dint));
                }
                if matches!(callee.as_str(), "TO_LINT") {
                    return Some(TypeRef::scalar(ScalarType::Lint));
                }
                if matches!(callee.as_str(), "TO_TIME") {
                    return Some(TypeRef::scalar(ScalarType::Time));
                }
                if matches!(callee.as_str(), "TO_USINT" | "TO_BYTE") {
                    return Some(TypeRef::scalar(ScalarType::Usint));
                }
                if matches!(callee.as_str(), "TO_UINT" | "TO_WORD") {
                    return Some(TypeRef::scalar(ScalarType::Uint));
                }
                if matches!(callee.as_str(), "TO_ULINT" | "TO_LWORD") {
                    return Some(TypeRef::scalar(ScalarType::Ulint));
                }
                if matches!(callee.as_str(), "DINT_TO_REAL" | "TO_REAL") {
                    return Some(TypeRef::scalar(ScalarType::Real));
                }
                if callee == "TO_LREAL" {
                    return Some(TypeRef::scalar(ScalarType::Lreal));
                }
                if matches!(callee.as_str(), "TO_UDINT" | "MILLIS" | "MICROS") {
                    return Some(TypeRef::scalar(ScalarType::Udint));
                }
                if let Some((cls, method)) = callee.split_once("::")
                    && method == "default"
                {
                    if let Some(std_fb) = parse_standard_fb_kind(cls) {
                        return Some(TypeRef::Fb { fb_kind: std_fb });
                    }
                    if self.fb_names.contains(cls) {
                        return Some(TypeRef::Fb {
                            fb_kind: FbKind::User {
                                fb_name: cls.to_owned(),
                            },
                        });
                    }
                    if self.struct_names.contains(cls) {
                        return Some(TypeRef::Named {
                            name: cls.to_owned(),
                        });
                    }
                }
                if let Some(pou) = self.pous.iter().find(|p| p.name == *callee)
                    && let PouKind::Fc { return_type } = &pou.kind
                {
                    return Some(return_type.clone());
                }
                if let Some(ret_ty) = self.predeclared_fn_returns.get(callee) {
                    return Some(ret_ty.clone());
                }
                None
            }
            ExprKind::MethodCall {
                receiver, method, ..
            } => {
                if let Some(TypeRef::Fb {
                    fb_kind: FbKind::User { fb_name },
                }) = self.try_infer_expr_type(receiver)
                {
                    let mut cur_fb = Some(fb_name.clone());
                    let mut hops = 0usize;
                    while let Some(owner) = cur_fb
                        && hops < 8
                    {
                        hops = hops.saturating_add(1);
                        if let Some(ms) = self.fb_methods.get(&owner)
                            && let Some(m) = ms.iter().find(|p| p.name == *method)
                            && let PouKind::Method { return_type, .. } = &m.kind
                        {
                            return Some(return_type.clone());
                        }
                        if let Some(m) = self.pous.iter().find(|p| {
                            matches!(&p.kind, PouKind::Method { owner_fb, .. } if owner_fb == &owner && p.name == *method)
                        }) && let PouKind::Method { return_type, .. } = &m.kind
                        {
                            return Some(return_type.clone());
                        }
                        if let Some(ret_ty) = self
                            .predeclared_method_returns
                            .get(&(owner.clone(), method.clone()))
                        {
                            return Some(ret_ty.clone());
                        }
                        cur_fb = self
                            .raw_structs
                            .get(&owner)
                            .and_then(|rs| rs.fields.iter().find(|f| f.name == "base"))
                            .and_then(|f| match &f.ty {
                                TypeRef::Fb {
                                    fb_kind: FbKind::User { fb_name },
                                } => Some(fb_name.clone()),
                                TypeRef::Void
                                | TypeRef::Scalar { .. }
                                | TypeRef::Array { .. }
                                | TypeRef::Named { .. }
                                | TypeRef::Fb { .. } => None,
                            });
                    }
                }
                None
            }
            ExprKind::Foreign { .. } => None,
        }
    }

    fn skip_delimited_group(&mut self) -> Span {
        let open = self.peek().kind.clone();
        let close = if matches!(open, TokenKind::LParen) {
            TokenKind::RParen
        } else if matches!(open, TokenKind::LBracket) {
            TokenKind::RBracket
        } else if matches!(open, TokenKind::LBrace) {
            TokenKind::RBrace
        } else {
            return self.bump().span;
        };
        let mut end = self.bump().span;
        let mut depth = 1usize;
        while !self.is_eof() && depth > 0 {
            let t = self.bump();
            end = t.span;
            if t.kind == open {
                depth = depth.saturating_add(1);
            } else if t.kind == close {
                depth = depth.saturating_sub(1);
            }
        }
        end
    }

    fn consume_foreign_item(&mut self, start_span: Span) -> (String, Span) {
        let mut end = start_span;
        let mut consumed = false;
        while !self.is_eof() {
            if matches!(self.peek().kind, TokenKind::Semi) {
                end = self.bump().span;
                consumed = true;
                break;
            }
            if matches!(self.peek().kind, TokenKind::LBrace) {
                end = self.skip_delimited_group();
                consumed = true;
                break;
            }
            end = self.bump().span;
            consumed = true;
        }
        if !consumed && !self.is_eof() {
            end = self.bump().span;
        }
        let sp = start_span.merge(end);
        let raw = self
            .src
            .get(usize::try_from(sp.start).unwrap_or(0)..usize::try_from(sp.end).unwrap_or(0))
            .unwrap_or("")
            .trim()
            .to_owned();
        (raw, sp)
    }

    fn consume_foreign_stmt(&mut self, start_span: Span) -> (String, Span) {
        self.consume_foreign_item(start_span)
    }
}

static EOF_TOKEN: Token = Token {
    kind: TokenKind::Eof,
    span: Span { start: 0, end: 0 },
    line: 1,
};

fn parse_hal_hw_type(name: &str) -> Option<HardwareKind> {
    match name {
        "PinOut" => Some(HardwareKind::DigitalOut),
        "PinIn" => Some(HardwareKind::DigitalIn),
        "AdcPin" => Some(HardwareKind::AnalogIn),
        "PwmPin" => Some(HardwareKind::PwmOut),
        _ => None,
    }
}

fn parse_standard_fb_kind(name: &str) -> Option<FbKind> {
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

fn parse_scalar_type_name(name: &str) -> Option<ScalarType> {
    match name {
        "bool" => Some(ScalarType::Bool),
        "i8" => Some(ScalarType::Sint),
        "i16" => Some(ScalarType::Int),
        "i32" => Some(ScalarType::Dint),
        "i64" => Some(ScalarType::Lint),
        "TimeUs" | "Duration" | "Time" => Some(ScalarType::Time),
        "u8" => Some(ScalarType::Usint),
        "u16" => Some(ScalarType::Uint),
        "u32" => Some(ScalarType::Udint),
        "u64" => Some(ScalarType::Ulint),
        "f32" => Some(ScalarType::Real),
        "f64" => Some(ScalarType::Lreal),
        _ => None,
    }
}

fn coerce_expr_to_time(expr: Expr) -> Expr {
    let sp = expr.span;
    match expr.kind {
        ExprKind::Literal(Literal::Int(n)) => {
            Expr::new(ExprKind::Literal(Literal::TimeUs(i64::try_from(n).unwrap_or(0))), sp)
        }
        ExprKind::Unary {
            op: op @ (UnaryOp::Pos | UnaryOp::Neg),
            operand,
        } => {
            let coerced = coerce_expr_to_time(*operand);
            if op == UnaryOp::Neg
                && let ExprKind::Literal(Literal::TimeUs(us)) = coerced.kind
            {
                return Expr::new(
                    ExprKind::Literal(Literal::TimeUs(us.saturating_neg())),
                    sp,
                );
            }
            Expr::new(
                ExprKind::Unary {
                    op,
                    operand: Box::new(coerced),
                },
                sp,
            )
        }
        ExprKind::Binary {
            op: op @ (BinaryOp::Add | BinaryOp::Sub),
            left,
            right,
        } => Expr::new(
            ExprKind::Binary {
                op,
                left: Box::new(coerce_expr_to_time(*left)),
                right: Box::new(coerce_expr_to_time(*right)),
            },
            sp,
        ),
        ExprKind::Literal(lit) => Expr::new(ExprKind::Literal(lit), sp),
        ExprKind::Ident(s) => Expr::new(ExprKind::Ident(s), sp),
        ExprKind::Index { base, index } => Expr::new(ExprKind::Index { base, index }, sp),
        ExprKind::Field { base, field } => Expr::new(ExprKind::Field { base, field }, sp),
        ExprKind::Call { callee, args } => Expr::new(ExprKind::Call { callee, args }, sp),
        ExprKind::MethodCall {
            receiver,
            method,
            args,
        } => Expr::new(
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            },
            sp,
        ),
        ExprKind::Unary { op, operand } => Expr::new(ExprKind::Unary { op, operand }, sp),
        ExprKind::Binary { op, left, right } => Expr::new(ExprKind::Binary { op, left, right }, sp),
        ExprKind::Foreign { language, text } => Expr::new(ExprKind::Foreign { language, text }, sp),
    }
}

fn is_pure_const_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Literal(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg | UnaryOp::Pos,
            operand,
        } => matches!(operand.kind, ExprKind::Literal(_)),
        ExprKind::Ident(_)
        | ExprKind::Index { .. }
        | ExprKind::Field { .. }
        | ExprKind::Call { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Foreign { .. } => false,
    }
}

fn default_scalar_literal_for_type(ty: &TypeRef, span: Span) -> Option<Expr> {
    match ty {
        TypeRef::Scalar { ty: scalar } => match scalar {
            ScalarType::Bool => Some(Expr::new(ExprKind::Literal(Literal::Bool(false)), span)),
            ScalarType::Real | ScalarType::Lreal => {
                Some(Expr::new(ExprKind::Literal(Literal::Float(0.0)), span))
            }
            ScalarType::String { .. } | ScalarType::Template => None,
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
            | ScalarType::Code { .. } => Some(Expr::new(ExprKind::Literal(Literal::Int(0)), span)),
        },
        TypeRef::Void | TypeRef::Array { .. } | TypeRef::Named { .. } | TypeRef::Fb { .. } => None,
    }
}

fn is_default_or_repeat_array_init(expr: &Expr, ty: &TypeRef) -> bool {
    if matches!(ty, TypeRef::Array { .. }) && matches!(expr.kind, ExprKind::Foreign { .. }) {
        return true;
    }
    if let ExprKind::Call { callee, args } = &expr.kind
        && args.is_empty()
        && (callee.ends_with("::default") || callee == "String::new")
    {
        return true;
    }
    false
}

fn extract_path_tail(expr: &Expr) -> Option<String> {
    if let ExprKind::Ident(s) = &expr.kind {
        return Some(s.rsplit("::").next().unwrap_or(s).to_owned());
    }
    None
}

const fn infix_binding_power(kind: &TokenKind) -> Option<(u8, u8, BinaryOp, bool)> {
    if matches!(kind, TokenKind::PipePipe) {
        Some((10, 11, BinaryOp::Or, false))
    } else if matches!(kind, TokenKind::AmpAmp) {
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
            StmtKind::Wait { .. } => out.push(st.span),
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
