//! Identify Python values without an ASL representation before lowering their consumers.
//! Keep each such binding (including its signature and suite) as an editable F0
//! declaration. In particular a tuple result or a mutable buffer cannot be a DINT.

use super::{
    BTreeSet, CommentAnchor, ForeignFidelity, LanguageId, MpyParser, Token, TokenKind, TypeDecl,
};

impl MpyParser<'_> {
    /// Examine one logical line and its optional suite. Newlines inside delimiters
    /// are already handled by the lexer. Never scan into the following declaration.
    fn declaration_tokens(&self, start: usize) -> &[Token] {
        let tokens = self.tokens.get(start..).unwrap_or_default();
        let mut depth = 0usize;
        let mut end = 0usize;
        for (i, t) in tokens.iter().enumerate() {
            if matches!(t.kind, TokenKind::Eof) {
                break;
            }
            end = i.saturating_add(1);
            if matches!(t.kind, TokenKind::Indent) {
                depth = depth.saturating_add(1);
            } else if matches!(t.kind, TokenKind::Dedent) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            } else if depth == 0
                && matches!(t.kind, TokenKind::Newline)
                && !tokens
                    .get(end)
                    .is_some_and(|t| matches!(t.kind, TokenKind::Indent))
            {
                break;
            }
        }
        tokens.get(..end).unwrap_or_default()
    }

    pub(super) fn take_iec_definition(&mut self) -> bool {
        if !matches!(self.peek().kind, TokenKind::KwDef | TokenKind::KwClass) {
            return false;
        }
        let TokenKind::Ident(name) = &self.peek_n(1).kind else {
            return false;
        };
        let Some(&(name, definition)) = crate::iec::BLOCKS
            .iter()
            .chain(crate::iec::FUNCTIONS)
            .find(|(key, _)| *key == name)
        else {
            return false;
        };
        let tokens = self.declaration_tokens(self.pos);
        let Some(last) = tokens
            .iter()
            .rev()
            .find(|t| !matches!(t.kind, TokenKind::Dedent))
        else {
            return false;
        };
        let span = self.peek().span.merge(last.span);
        if !span
            .slice(self.src)
            .is_some_and(|s| s.replace("\r\n", "\n").trim_end() == definition.trim_end())
        {
            return false;
        }
        self.pos = self.pos.saturating_add(tokens.len());
        self.fb_names.remove(name);
        true
    }

    pub(super) fn preserve_dynamic_binding(&mut self) -> bool {
        let decorated = matches!(self.peek().kind, TokenKind::At);
        let start = if decorated {
            self.pos
                .saturating_add(self.declaration_tokens(self.pos).len())
        } else {
            self.pos
        };
        let tokens = self.declaration_tokens(start);
        let mut is_class = false;
        let name = if matches!(
            tokens.first().map(|t| &t.kind),
            Some(TokenKind::KwDef | TokenKind::KwClass)
        ) {
            is_class = matches!(tokens.first().map(|t| &t.kind), Some(TokenKind::KwClass));
            let Some(TokenKind::Ident(name)) = tokens.get(1).map(|t| &t.kind) else {
                return false;
            };
            name
        } else if let Some(TokenKind::Ident(name)) = tokens.first().map(|t| &t.kind)
            && matches!(
                tokens.get(1).map(|t| &t.kind),
                Some(TokenKind::Assign | TokenKind::Colon)
            )
            && !name.starts_with("__")
        {
            name
        } else if matches!(tokens.first().map(|t| &t.kind), Some(TokenKind::Ident(s)) if s == "async")
            && matches!(tokens.get(1).map(|t| &t.kind), Some(TokenKind::KwDef))
            && let Some(TokenKind::Ident(name)) = tokens.get(2).map(|t| &t.kind)
        {
            name
        } else {
            return false;
        };
        // Preserve the scalar binding contract: a mutable, untyped module
        // variable cannot infer an ASL type from a bytes literal. Python byte
        // constants, annotated buffers and bytes inside suites can stay F0.
        if let Some(TokenKind::BytesLit(prefix)) = tokens.get(2).map(|t| &t.kind)
            && matches!(tokens.get(1).map(|t| &t.kind), Some(TokenKind::Assign))
            && tokens.len() == 4
            && !super::is_all_caps_const_name(name.trim_start_matches('_'))
        {
            self.push_err(
                super::ErrorCode::ErrUnsupportedCapability,
                *prefix,
                "MicroPython bytes need an explicit buffer annotation or a constant binding",
            );
            let _ = self.consume_line_as_foreign_text();
            return true;
        }
        // A placeholder for a PWM instance wired during setup is lowered by
        // lower_startup_hardware; it is not a dynamic Python object.
        if matches!(tokens.get(2).map(|t| &t.kind), Some(TokenKind::KwNone))
            && self.tokens.windows(4).any(|w| {
                let [target, assign, ctor, open] = w else {
                    return false;
                };
                matches!(&target.kind, TokenKind::Ident(id) if id == name)
                    && matches!(assign.kind, TokenKind::Assign)
                    && matches!(&ctor.kind, TokenKind::Ident(id) if id == "PWM")
                    && matches!(open.kind, TokenKind::LParen)
            })
        {
            return false;
        }
        if !self.needs_python_runtime(tokens, is_class, decorated) {
            return false;
        }
        // Preserve Python-only constructs without accepting incomplete
        // assignments or dangling operators at an expression boundary.
        if let Some(operator) = tokens.windows(2).find_map(|pair| {
            let [op, end] = pair else { return None };
            (matches!(
                end.kind,
                TokenKind::Newline
                    | TokenKind::Comma
                    | TokenKind::RParen
                    | TokenKind::RBracket
                    | TokenKind::RBrace
            ) && (matches!(
                op.kind,
                TokenKind::Assign | TokenKind::KwIn | TokenKind::KwNot | TokenKind::Arrow
            ) || (!matches!(op.kind, TokenKind::Star)
                && super::infix_binding_power(&op.kind).is_some())))
            .then_some(op.span)
        }) {
            self.pos = start.saturating_add(tokens.len());
            self.push_err(
                super::ErrorCode::ErrTomlSyntax,
                operator,
                "missing expression after operator",
            );
            return true;
        }
        let name = name.clone();
        let Some(last) = tokens
            .iter()
            .rev()
            .find(|t| !matches!(t.kind, TokenKind::Dedent))
        else {
            return false;
        };
        let span = self.peek().span.merge(last.span);
        self.pos = start.saturating_add(tokens.len());
        let id = self.fresh_id();
        self.attach_leading_comments(span.start, CommentAnchor::Node { id: id.clone() });
        self.fb_names.remove(&name);
        self.struct_names.remove(&name);
        self.iface_names.remove(&name);
        self.enum_names.remove(&name);
        self.types.push(TypeDecl::Foreign {
            id,
            name: Some(name),
            language: LanguageId::Micropython.as_str().to_owned(),
            fidelity: ForeignFidelity::F0,
            text: span
                .slice(self.src)
                .unwrap_or_default()
                .trim_end()
                .replace("\r\n", "\n"),
            pack_hint: None,
            span,
        });
        true
    }

    fn needs_python_runtime(&self, tokens: &[Token], is_class: bool, decorated: bool) -> bool {
        let mut depth = 0usize;
        let mut indent = 0usize;
        let mut annotation = false;
        let mut params = BTreeSet::new();
        let mut untyped = BTreeSet::new();
        let mut signature = false;
        let mut line_start = 0usize;
        let mut tuple_targets = BTreeSet::new();
        let mut tuple_values = false;
        let mut after_assign = false;
        let mut tuple_depth = None;
        for (i, t) in tokens.iter().enumerate() {
            let prev = i
                .checked_sub(1)
                .and_then(|j| tokens.get(j))
                .map(|t| &t.kind);
            let next = tokens.get(i.saturating_add(1)).map(|t| &t.kind);
            if matches!(t.kind, TokenKind::Indent) {
                indent = indent.saturating_add(1);
            } else if matches!(t.kind, TokenKind::Dedent) {
                indent = indent.saturating_sub(1);
            } else if matches!(t.kind, TokenKind::KwDef) {
                if indent > usize::from(is_class) || (decorated && is_class && indent > 0) {
                    return true;
                }
                signature = true;
                params.clear();
                untyped.clear();
            } else if matches!(t.kind, TokenKind::Newline) {
                if !tuple_targets.is_empty() && !tuple_values {
                    return true; // unpacking a single iterable
                }
                line_start = i.saturating_add(1);
                tuple_targets.clear();
                tuple_values = false;
                signature = false;
                after_assign = false;
                annotation = false;
            } else if matches!(t.kind, TokenKind::Assign) {
                // ASL struct fields store only types. An enum member such as
                // Fault.NONE cannot be reconstructed by calling Fault().
                if decorated
                    && is_class
                    && indent == 1
                    && depth == 0
                    && matches!(next, Some(TokenKind::Ident(_)))
                    && matches!(
                        tokens.get(i.saturating_add(2)).map(|t| &t.kind),
                        Some(TokenKind::Dot)
                    )
                {
                    return true;
                }
                annotation = false;
                after_assign = depth == 0;
            } else if matches!(t.kind, TokenKind::Colon | TokenKind::Arrow) {
                // Subscript slices have Python-specific bounds and stride semantics.
                if depth > 0 && !signature {
                    return true;
                }
                annotation = true;
            } else if matches!(t.kind, TokenKind::Comma) {
                if tuple_depth == Some(depth) {
                    return true; // parenthesized tuple, distinct from a call
                }
                if depth == 0 {
                    let before = tokens.get(line_start..i).unwrap_or_default();
                    if before.iter().any(|t| matches!(t.kind, TokenKind::KwReturn)) {
                        return true;
                    }
                    if after_assign {
                        if tuple_targets.is_empty() && indent > 0 {
                            return true;
                        }
                        tuple_values = true;
                    } else if !before.iter().any(|t| matches!(t.kind, TokenKind::KwGlobal)) {
                        for token in before {
                            if let TokenKind::Ident(n) = &token.kind {
                                tuple_targets.insert(n);
                            }
                        }
                    }
                }
                if signature && depth == 1 {
                    annotation = false;
                }
            } else if matches!(t.kind, TokenKind::LParen | TokenKind::LBracket) {
                depth = depth.saturating_add(1);
                if matches!(t.kind, TokenKind::LParen)
                    && matches!(prev, Some(TokenKind::Assign | TokenKind::KwReturn))
                {
                    tuple_depth = Some(depth);
                }
            } else if matches!(t.kind, TokenKind::RParen | TokenKind::RBracket) {
                if tuple_depth == Some(depth) {
                    tuple_depth = None;
                }
                depth = depth.saturating_sub(1);
            } else if matches!(t.kind, TokenKind::BytesLit(_) | TokenKind::LBrace)
                || (matches!(t.kind, TokenKind::Pipe) && annotation)
                || (matches!(t.kind, TokenKind::KwFor) && depth > 0)
                || (matches!(t.kind, TokenKind::KwNone)
                    && depth == 0
                    && matches!(prev, Some(TokenKind::Assign | TokenKind::KwReturn)))
                || (signature
                    && matches!(t.kind, TokenKind::Star)
                    && matches!(prev, Some(TokenKind::Comma | TokenKind::LParen)))
            {
                return true;
            } else if let TokenKind::Ident(n) = &t.kind {
                if signature
                    && depth == 1
                    && matches!(prev, Some(TokenKind::LParen | TokenKind::Comma))
                {
                    params.insert(n);
                    if !matches!(next, Some(TokenKind::Colon)) {
                        untyped.insert(n);
                    }
                }
                if matches!(
                    prev,
                    Some(TokenKind::Dot | TokenKind::KwDef | TokenKind::KwClass)
                ) {
                    continue;
                }
                let call = matches!(next, Some(TokenKind::LParen));
                let subscript = matches!(next, Some(TokenKind::LBracket));
                // Only the single-byte I2C write has a native buffer lowering.
                if matches!(n.as_str(), "bytes" | "bytearray") {
                    let is_write = matches!(prev, Some(TokenKind::Comma))
                        && matches!(
                            tokens.get(i.saturating_add(2)).map(|t| &t.kind),
                            Some(TokenKind::LBracket)
                        )
                        && tokens.get(line_start..i).unwrap_or_default().iter().any(
                            |tok| matches!(&tok.kind, TokenKind::Ident(id) if id == "writeto"),
                        );
                    if annotation || (call && !is_write) {
                        return true;
                    }
                }
                // Sequential ASL assignments would clobber reads in a swap.
                if (after_assign && tuple_targets.contains(n))
                    || matches!(n.as_str(), "async" | "await" | "lambda")
                    || (matches!(n.as_str(), "tuple" | "dict" | "memoryview")
                        && (annotation || call))
                    || (n == "list"
                        && annotation
                        && (!subscript || matches!(prev, Some(TokenKind::LBracket))))
                    || (n == "Generic" && subscript)
                    || (!signature && params.contains(n) && call)
                    || (!is_class
                        && !signature
                        && untyped.contains(n)
                        && (subscript
                            || matches!(next, Some(TokenKind::Dot))
                            || matches!(prev, Some(TokenKind::KwIn))))
                    || self.dynamic_names.contains(n)
                {
                    return true;
                }
            }
        }
        false
    }
}
