//! Indentation-sensitive UTF-8 lexer for MicroPython (`docs/lbc/micropython.md` §1).
//!
//! Collects all `# ...` verbatim human comments into [`RawComment`] records with exact byte
//! spans, line numbers, and `blank_lines_before` without trimming or Unicode normalization.

use dendri_ast::CommentStyle;
use dendri_frontend_core::{
    Cursor, LineIndex, RawComment, is_ident_continue, is_ident_start, lex_hash_line_comment,
    merge_contiguous_leading_comments,
};
use dendri_span::{Diagnostic, ErrorCode, Span};

/// Lexical token kinds for MicroPython.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    // Indentation & structure
    Newline,
    Indent,
    Dedent,
    Eof,

    // Identifiers & literals
    Ident(String),
    IntLit(i128),
    FloatLit(f64),
    StrLit(String),

    // Keywords
    KwFrom,
    KwImport,
    KwAs,
    KwDef,
    KwClass,
    KwReturn,
    KwIf,
    KwElif,
    KwElse,
    KwWhile,
    KwFor,
    KwIn,
    KwBreak,
    KwContinue,
    KwPass,
    KwGlobal,
    KwAnd,
    KwOr,
    KwNot,
    KwTrue,
    KwFalse,
    KwNone,

    // Punctuation & operators
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Colon,
    Comma,
    Dot,
    Ellipsis,
    Arrow,
    At,
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    FloorDivAssign,
    PercentAssign,
    AmpAssign,
    PipeAssign,
    CaretAssign,
    ShlAssign,
    ShrAssign,
    Plus,
    Minus,
    Star,
    Slash,
    FloorDiv,
    Percent,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Single spanned MicroPython token.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line: u32,
}

/// Complete lexer output: token stream + merged verbatim comments + raw line map.
#[derive(Debug, Clone)]
pub(crate) struct LexOutput {
    pub tokens: Vec<Token>,
    pub comments: Vec<RawComment>,
}

/// Tokenizes `src` into Python `INDENT`/`DEDENT`/`NEWLINE` tokens and verbatim `#` comments.
pub(crate) fn lex_micropython(src: &str) -> Result<LexOutput, Vec<Diagnostic>> {
    let line_index = LineIndex::new(src);
    let mut cur = Cursor::new(src);
    let mut tokens: Vec<Token> = Vec::new();
    let mut raw_comments: Vec<RawComment> = Vec::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    let mut indent_stack: Vec<usize> = vec![0];
    let mut paren_depth: usize = 0;
    let mut at_line_start = true;
    let mut blank_lines: u32 = 0;
    let mut code_on_line = false;

    while !cur.is_eof() {
        if at_line_start && paren_depth == 0 {
            // Measure leading indentation (spaces; tabs expand to 4 spaces).
            let line_start_pos = cur.pos();
            let mut indent_cols: usize = 0;
            while let Some(ch) = cur.peek() {
                if ch == ' ' {
                    let _ = cur.bump();
                    indent_cols = indent_cols.saturating_add(1);
                } else if ch == '\t' {
                    let _ = cur.bump();
                    indent_cols = indent_cols.saturating_add(4);
                } else {
                    break;
                }
            }

            // Blank line?
            if cur.eat_newline().is_some() {
                blank_lines = blank_lines.saturating_add(1);
                continue;
            }

            // Comment-only line (does not emit INDENT/DEDENT or NEWLINE)
            if cur.starts_with("#") {
                let start_line = line_index.line_of(cur.pos_u32());
                if let Some((body, style, span)) = lex_hash_line_comment(&mut cur) {
                    let end_line = line_index.line_of(cur.pos_u32());
                    raw_comments.push(RawComment {
                        text: body,
                        style,
                        span,
                        start_line,
                        end_line,
                        blank_lines_before: blank_lines,
                        preceded_by_code_on_line: false,
                    });
                }
                let _ = cur.eat_newline();
                blank_lines = 0;
                continue;
            }

            if cur.is_eof() {
                break;
            }

            // Non-empty executable line: reconcile indentation stack
            let current_indent = indent_stack.last().copied().unwrap_or(0);
            let cur_line = line_index.line_of(cur.pos_u32());
            if indent_cols > current_indent {
                indent_stack.push(indent_cols);
                tokens.push(Token {
                    kind: TokenKind::Indent,
                    span: cur.span_from(line_start_pos),
                    line: cur_line,
                });
            } else if indent_cols < current_indent {
                while let Some(&top) = indent_stack.last() {
                    if top > indent_cols {
                        let _ = indent_stack.pop();
                        tokens.push(Token {
                            kind: TokenKind::Dedent,
                            span: cur.span_from(line_start_pos),
                            line: cur_line,
                        });
                    } else {
                        break;
                    }
                }
                if indent_stack.last().copied() != Some(indent_cols) {
                    let mut d = Diagnostic::new(
                        ErrorCode::ErrTomlSyntax,
                        format!("inconsistent MicroPython indentation ({indent_cols} spaces)"),
                    )
                    .with_hint("Use consistent 4-space indentation levels.");
                    d.span = Some(cur.span_from(line_start_pos));
                    diagnostics.push(d);
                    indent_stack.push(indent_cols);
                }
            }

            at_line_start = false;
            blank_lines = 0;
            code_on_line = false;
        }

        // Horizontal whitespace inside line
        if cur.skip_horizontal_whitespace() > 0 {
            continue;
        }

        // Line continuation `\` before newline
        if cur.peek() == Some('\\') {
            let cp = cur.checkpoint();
            let _ = cur.bump();
            let _ = cur.skip_horizontal_whitespace();
            if cur.eat_newline().is_some() {
                continue;
            }
            cur.restore(cp);
        }

        // Trailing or inside-paren comment
        if cur.starts_with("#") {
            let start_line = line_index.line_of(cur.pos_u32());
            if let Some((body, style, span)) = lex_hash_line_comment(&mut cur) {
                let end_line = line_index.line_of(cur.pos_u32());
                raw_comments.push(RawComment {
                    text: body,
                    style,
                    span,
                    start_line,
                    end_line,
                    blank_lines_before: if code_on_line { 0 } else { blank_lines },
                    preceded_by_code_on_line: code_on_line,
                });
            }
            continue;
        }

        // Newline
        let nl_start = cur.pos();
        let nl_line = line_index.line_of(cur.pos_u32());
        if cur.eat_newline().is_some() {
            let nl_span = cur.span_from(nl_start);
            if paren_depth == 0 {
                if code_on_line {
                    tokens.push(Token {
                        kind: TokenKind::Newline,
                        span: nl_span,
                        line: nl_line,
                    });
                }
                at_line_start = true;
                code_on_line = false;
                blank_lines = 0;
            }
            continue;
        }

        let start = cur.pos();
        let line = line_index.line_of(cur.pos_u32());
        let Some(ch) = cur.peek() else {
            break;
        };

        // String literal (`"..."`, `'...'`, `"""..."""`, `'''...'''`, optional `f`/`r`/`b` prefix)
        if ch == '"'
            || ch == '\''
            || (matches!(ch, 'r' | 'R' | 'b' | 'B' | 'f' | 'F')
                && matches!(cur.peek_second(), Some('"' | '\'')))
        {
            match lex_string(&mut cur, start) {
                Ok(val) => {
                    code_on_line = true;
                    tokens.push(Token {
                        kind: TokenKind::StrLit(val),
                        span: cur.span_from(start),
                        line,
                    });
                }
                Err(diag) => diagnostics.push(diag),
            }
            continue;
        }

        // Numeric literal
        if ch.is_ascii_digit() {
            match lex_number(&mut cur, start) {
                Ok(kind) => {
                    code_on_line = true;
                    tokens.push(Token {
                        kind,
                        span: cur.span_from(start),
                        line,
                    });
                }
                Err(diag) => diagnostics.push(diag),
            }
            continue;
        }

        // Identifier or keyword
        if is_ident_start(ch) {
            let ident = cur.eat_while(is_ident_continue);
            let kind = match ident {
                "from" => TokenKind::KwFrom,
                "import" => TokenKind::KwImport,
                "as" => TokenKind::KwAs,
                "def" => TokenKind::KwDef,
                "class" => TokenKind::KwClass,
                "return" => TokenKind::KwReturn,
                "if" => TokenKind::KwIf,
                "elif" => TokenKind::KwElif,
                "else" => TokenKind::KwElse,
                "while" => TokenKind::KwWhile,
                "for" => TokenKind::KwFor,
                "in" => TokenKind::KwIn,
                "break" => TokenKind::KwBreak,
                "continue" => TokenKind::KwContinue,
                "pass" => TokenKind::KwPass,
                "global" => TokenKind::KwGlobal,
                "and" => TokenKind::KwAnd,
                "or" => TokenKind::KwOr,
                "not" => TokenKind::KwNot,
                "True" => TokenKind::KwTrue,
                "False" => TokenKind::KwFalse,
                "None" => TokenKind::KwNone,
                other => TokenKind::Ident(other.to_owned()),
            };
            code_on_line = true;
            tokens.push(Token {
                kind,
                span: cur.span_from(start),
                line,
            });
            continue;
        }

        // Multi-character operators & punctuation
        let op_kind = if cur.eat_str("...") {
            Some(TokenKind::Ellipsis)
        } else if cur.eat_str("//=") {
            Some(TokenKind::FloorDivAssign)
        } else if cur.eat_str("<<=") {
            Some(TokenKind::ShlAssign)
        } else if cur.eat_str(">>=") {
            Some(TokenKind::ShrAssign)
        } else if cur.eat_str("->") {
            Some(TokenKind::Arrow)
        } else if cur.eat_str("//") {
            Some(TokenKind::FloorDiv)
        } else if cur.eat_str("==") {
            Some(TokenKind::EqEq)
        } else if cur.eat_str("!=") {
            Some(TokenKind::BangEq)
        } else if cur.eat_str("<=") {
            Some(TokenKind::Le)
        } else if cur.eat_str(">=") {
            Some(TokenKind::Ge)
        } else if cur.eat_str("<<") {
            Some(TokenKind::Shl)
        } else if cur.eat_str(">>") {
            Some(TokenKind::Shr)
        } else if cur.eat_str("+=") {
            Some(TokenKind::PlusAssign)
        } else if cur.eat_str("-=") {
            Some(TokenKind::MinusAssign)
        } else if cur.eat_str("*=") {
            Some(TokenKind::StarAssign)
        } else if cur.eat_str("/=") {
            Some(TokenKind::SlashAssign)
        } else if cur.eat_str("%=") {
            Some(TokenKind::PercentAssign)
        } else if cur.eat_str("&=") {
            Some(TokenKind::AmpAssign)
        } else if cur.eat_str("|=") {
            Some(TokenKind::PipeAssign)
        } else if cur.eat_str("^=") {
            Some(TokenKind::CaretAssign)
        } else {
            let _ = cur.bump();
            match ch {
                '(' => {
                    paren_depth = paren_depth.saturating_add(1);
                    Some(TokenKind::LParen)
                }
                ')' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    Some(TokenKind::RParen)
                }
                '[' => {
                    paren_depth = paren_depth.saturating_add(1);
                    Some(TokenKind::LBracket)
                }
                ']' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    Some(TokenKind::RBracket)
                }
                '{' => {
                    paren_depth = paren_depth.saturating_add(1);
                    Some(TokenKind::LBrace)
                }
                '}' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    Some(TokenKind::RBrace)
                }
                ':' => Some(TokenKind::Colon),
                ',' => Some(TokenKind::Comma),
                '.' => Some(TokenKind::Dot),
                '@' => Some(TokenKind::At),
                '=' => Some(TokenKind::Assign),
                '+' => Some(TokenKind::Plus),
                '-' => Some(TokenKind::Minus),
                '*' => Some(TokenKind::Star),
                '/' => Some(TokenKind::Slash),
                '%' => Some(TokenKind::Percent),
                '&' => Some(TokenKind::Amp),
                '|' => Some(TokenKind::Pipe),
                '^' => Some(TokenKind::Caret),
                '~' => Some(TokenKind::Tilde),
                '<' => Some(TokenKind::Lt),
                '>' => Some(TokenKind::Gt),
                other => {
                    let mut d = Diagnostic::new(
                        ErrorCode::ErrTomlSyntax,
                        format!("unexpected character `{other}` in MicroPython source"),
                    );
                    d.span = Some(cur.span_from(start));
                    diagnostics.push(d);
                    None
                }
            }
        };

        if let Some(kind) = op_kind {
            code_on_line = true;
            tokens.push(Token {
                kind,
                span: cur.span_from(start),
                line,
            });
        }
    }

    // Flush trailing Newline + remaining DEDENTs at EOF
    let eof_pos = cur.pos_u32();
    let eof_line = line_index.line_of(eof_pos);
    if code_on_line {
        tokens.push(Token {
            kind: TokenKind::Newline,
            span: Span::new(eof_pos, eof_pos),
            line: eof_line,
        });
    }
    while indent_stack.len() > 1 {
        let _ = indent_stack.pop();
        tokens.push(Token {
            kind: TokenKind::Dedent,
            span: Span::new(eof_pos, eof_pos),
            line: eof_line,
        });
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(eof_pos, eof_pos),
        line: eof_line,
    });

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    let _ = CommentStyle::Line;
    let merged = merge_contiguous_leading_comments(raw_comments);
    Ok(LexOutput {
        tokens,
        comments: merged,
    })
}

fn lex_string(cur: &mut Cursor<'_>, start: usize) -> Result<String, Diagnostic> {
    let mut is_raw = false;
    if let Some(ch) = cur.peek()
        && matches!(ch, 'r' | 'R' | 'b' | 'B' | 'f' | 'F')
    {
        is_raw = matches!(ch, 'r' | 'R');
        let _ = cur.bump();
    }
    let Some(quote) = cur.bump() else {
        let mut d = Diagnostic::new(ErrorCode::ErrTomlSyntax, "unterminated string literal");
        d.span = Some(cur.span_from(start));
        return Err(d);
    };
    let triple = if quote == '"' && cur.eat_str("\"\"") {
        true
    } else {
        quote == '\'' && cur.eat_str("''")
    };

    let mut out = String::new();
    while !cur.is_eof() {
        if triple {
            let end_seq = if quote == '"' { "\"\"\"" } else { "'''" };
            if cur.eat_str(end_seq) {
                return Ok(out);
            }
        } else if cur.peek() == Some(quote) {
            let _ = cur.bump();
            return Ok(out);
        } else if cur.peek() == Some('\n') || cur.peek() == Some('\r') {
            break;
        }
        let Some(c) = cur.bump() else {
            break;
        };
        if !is_raw && c == '\\' {
            match cur.bump() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('\'') => out.push('\''),
                Some('"') => out.push('"'),
                Some('0') => out.push('\0'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => break,
            }
        } else {
            out.push(c);
        }
    }

    let mut d = Diagnostic::new(
        ErrorCode::ErrTomlSyntax,
        "unterminated MicroPython string literal",
    );
    d.span = Some(cur.span_from(start));
    Err(d)
}

fn lex_number(cur: &mut Cursor<'_>, start: usize) -> Result<TokenKind, Diagnostic> {
    if cur.eat_str("0x") || cur.eat_str("0X") {
        let digits = cur.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
        let clean: String = digits.chars().filter(|&c| c != '_').collect();
        return i128::from_str_radix(&clean, 16)
            .map(TokenKind::IntLit)
            .map_err(|_| {
                let mut d = Diagnostic::new(
                    ErrorCode::ErrTomlSyntax,
                    format!("invalid hexadecimal literal `0x{digits}`"),
                );
                d.span = Some(cur.span_from(start));
                d
            });
    }
    if cur.eat_str("0b") || cur.eat_str("0B") {
        let digits = cur.eat_while(|c| matches!(c, '0' | '1' | '_'));
        let clean: String = digits.chars().filter(|&c| c != '_').collect();
        return i128::from_str_radix(&clean, 2)
            .map(TokenKind::IntLit)
            .map_err(|_| {
                let mut d = Diagnostic::new(
                    ErrorCode::ErrTomlSyntax,
                    format!("invalid binary literal `0b{digits}`"),
                );
                d.span = Some(cur.span_from(start));
                d
            });
    }
    if cur.eat_str("0o") || cur.eat_str("0O") {
        let digits = cur.eat_while(|c| matches!(c, '0'..='7' | '_'));
        let clean: String = digits.chars().filter(|&c| c != '_').collect();
        return i128::from_str_radix(&clean, 8)
            .map(TokenKind::IntLit)
            .map_err(|_| {
                let mut d = Diagnostic::new(
                    ErrorCode::ErrTomlSyntax,
                    format!("invalid octal literal `0o{digits}`"),
                );
                d.span = Some(cur.span_from(start));
                d
            });
    }

    let int_part = cur.eat_while(|c| c.is_ascii_digit() || c == '_');
    let mut is_float = false;
    if cur.peek() == Some('.') && cur.peek_second().is_some_and(|c| c.is_ascii_digit()) {
        is_float = true;
        let _ = cur.bump();
        let _ = cur.eat_while(|c| c.is_ascii_digit() || c == '_');
    }
    if matches!(cur.peek(), Some('e' | 'E')) {
        is_float = true;
        let _ = cur.bump();
        if matches!(cur.peek(), Some('+' | '-')) {
            let _ = cur.bump();
        }
        let _ = cur.eat_while(|c| c.is_ascii_digit() || c == '_');
    }

    let raw = cur.slice_from(start);
    let clean: String = raw.chars().filter(|&c| c != '_').collect();
    if is_float {
        clean.parse::<f64>().map(TokenKind::FloatLit).map_err(|_| {
            let mut d = Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                format!("invalid floating-point literal `{raw}`"),
            );
            d.span = Some(cur.span_from(start));
            d
        })
    } else {
        let _ = int_part;
        clean.parse::<i128>().map(TokenKind::IntLit).map_err(|_| {
            let mut d = Diagnostic::new(
                ErrorCode::ErrTomlSyntax,
                format!("invalid integer literal `{raw}`"),
            );
            d.span = Some(cur.span_from(start));
            d
        })
    }
}
