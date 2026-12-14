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
    // Keep the original spelling (including raw prefixes and escapes) in the source span.
    BytesLit(Span),
    FormattedStr {
        template: String,
        fields: Vec<Span>,
    },
    TemplateStr {
        strings: Vec<String>,
        fields: Vec<TemplateField>,
    },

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

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TemplateField {
    pub expression: Span,
    pub conversion: Option<char>,
    pub format_spec: Vec<TemplateFormatPart>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TemplateFormatPart {
    Text(String),
    Field(Span),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StringKind {
    Plain,
    Formatted,
    Template,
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
    let mut indent_styles: Vec<(bool, bool)> = vec![(false, false)];
    let mut delimiters = Vec::new();
    let mut at_line_start = true;
    let mut blank_lines: u32 = 0;
    let mut code_on_line = false;

    while !cur.is_eof() {
        if at_line_start && delimiters.is_empty() {
            // Measure leading indentation (spaces; tabs expand to 4 spaces).
            let line_start_pos = cur.pos();
            let mut indent_cols: usize = 0;
            let mut saw_space = false;
            let mut saw_tab = false;
            while let Some(ch) = cur.peek() {
                if ch == ' ' {
                    let _ = cur.bump();
                    saw_space = true;
                    indent_cols = indent_cols.saturating_add(1);
                } else if ch == '\t' {
                    let _ = cur.bump();
                    saw_tab = true;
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
            if saw_space && saw_tab {
                diagnostics.push(string_diagnostic(
                    ErrorCode::ErrTomlSyntax,
                    cur.span_from(line_start_pos),
                    "mixed tabs and spaces in MicroPython indentation",
                ));
            }
            let current_indent = indent_stack.last().copied().unwrap_or(0);
            let cur_line = line_index.line_of(cur.pos_u32());
            if indent_cols > current_indent {
                indent_stack.push(indent_cols);
                indent_styles.push((saw_space, saw_tab));
                tokens.push(Token {
                    kind: TokenKind::Indent,
                    span: cur.span_from(line_start_pos),
                    line: cur_line,
                });
            } else if indent_cols < current_indent {
                while let Some(&top) = indent_stack.last() {
                    if top > indent_cols {
                        let _ = indent_stack.pop();
                        let _ = indent_styles.pop();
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
                    indent_styles.push((saw_space, saw_tab));
                }
            }
            if indent_cols > 0
                && indent_stack.last().copied() == Some(indent_cols)
                && indent_styles
                    .last()
                    .is_some_and(|style| *style != (saw_space, saw_tab) && *style != (false, false))
            {
                diagnostics.push(string_diagnostic(
                    ErrorCode::ErrTomlSyntax,
                    cur.span_from(line_start_pos),
                    "inconsistent tabs and spaces in MicroPython indentation",
                ));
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
            let slash_start = cur.pos();
            let _ = cur.bump();
            if cur.eat_newline().is_some() {
                continue;
            }
            diagnostics.push(string_diagnostic(
                ErrorCode::ErrTomlSyntax,
                cur.span_from(slash_start),
                "backslash line continuation must be followed immediately by a newline",
            ));
            continue;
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
            if delimiters.is_empty() {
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

        if let Some(prefix) = string_prefix(cur.remaining()) {
            let _ = cur.eat_str(prefix);
            let prefix_span = cur.span_from(start);
            let prefix = prefix.to_ascii_lowercase();
            let kind = match prefix.as_str() {
                "" | "r" | "u" => StringKind::Plain,
                "f" | "fr" | "rf" => StringKind::Formatted,
                "t" | "tr" | "rt" => StringKind::Template,
                _ => StringKind::Plain,
            };
            match lex_string(&mut cur, start, prefix.contains('r'), kind) {
                Ok(kind) => {
                    code_on_line = true;
                    let span = cur.span_from(start);
                    let kind = if prefix.contains('b') {
                        if !span.slice(src).is_some_and(str::is_ascii) {
                            return Err(vec![string_diagnostic(
                                ErrorCode::ErrTomlSyntax,
                                span,
                                "bytes literals may only contain ASCII characters",
                            )]);
                        }
                        TokenKind::BytesLit(prefix_span)
                    } else {
                        kind
                    };
                    match (tokens.last_mut(), kind) {
                        (
                            Some(Token {
                                kind: TokenKind::BytesLit(_),
                                span: previous,
                                ..
                            }),
                            TokenKind::BytesLit(_),
                        ) => {
                            *previous = previous.merge(span);
                        }
                        (
                            Some(Token {
                                kind: TokenKind::BytesLit(_),
                                ..
                            }),
                            TokenKind::StrLit(_) | TokenKind::FormattedStr { .. },
                        )
                        | (
                            Some(Token {
                                kind: TokenKind::StrLit(_) | TokenKind::FormattedStr { .. },
                                ..
                            }),
                            TokenKind::BytesLit(_),
                        ) => {
                            return Err(vec![string_diagnostic(
                                ErrorCode::ErrTomlSyntax,
                                span,
                                "cannot mix bytes and text literals",
                            )]);
                        }
                        (
                            Some(Token {
                                kind: TokenKind::StrLit(previous),
                                span: previous_span,
                                ..
                            }),
                            TokenKind::StrLit(value),
                        ) => {
                            previous.push_str(&value);
                            *previous_span = previous_span.merge(span);
                        }
                        (_, kind) => tokens.push(Token { kind, span, line }),
                    }
                }
                Err(diag) => diagnostics.push(diag),
            }
            continue;
        }

        // Numeric literal
        if ch.is_ascii_digit()
            || (ch == '.' && cur.peek_second().is_some_and(|c| c.is_ascii_digit()))
        {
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
                    delimiters.push(')');
                    Some(TokenKind::LParen)
                }
                ')' => {
                    if delimiters.pop() != Some(ch) {
                        return Err(vec![string_diagnostic(
                            ErrorCode::ErrTomlSyntax,
                            cur.span_from(start),
                            "mismatched closing delimiter",
                        )]);
                    }
                    Some(TokenKind::RParen)
                }
                '[' => {
                    delimiters.push(']');
                    Some(TokenKind::LBracket)
                }
                ']' => {
                    if delimiters.pop() != Some(ch) {
                        return Err(vec![string_diagnostic(
                            ErrorCode::ErrTomlSyntax,
                            cur.span_from(start),
                            "mismatched closing delimiter",
                        )]);
                    }
                    Some(TokenKind::RBracket)
                }
                '{' => {
                    delimiters.push('}');
                    Some(TokenKind::LBrace)
                }
                '}' => {
                    if delimiters.pop() != Some(ch) {
                        return Err(vec![string_diagnostic(
                            ErrorCode::ErrTomlSyntax,
                            cur.span_from(start),
                            "mismatched closing delimiter",
                        )]);
                    }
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
    if !delimiters.is_empty() {
        return Err(vec![string_diagnostic(
            ErrorCode::ErrTomlSyntax,
            Span::new(eof_pos, eof_pos),
            "unclosed delimiter",
        )]);
    }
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

fn string_prefix(source: &str) -> Option<&str> {
    let quote_offset = source
        .as_bytes()
        .iter()
        .take(3)
        .position(|byte| matches!(byte, b'"' | b'\''))?;
    let prefix = source.get(..quote_offset)?;
    matches!(
        prefix.to_ascii_lowercase().as_str(),
        "" | "r" | "u" | "b" | "br" | "rb" | "f" | "fr" | "rf" | "t" | "tr" | "rt"
    )
    .then_some(prefix)
}

fn string_diagnostic(code: ErrorCode, span: Span, message: &'static str) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(code, message);
    diagnostic.span = Some(span);
    diagnostic
}

fn lex_string(
    cur: &mut Cursor<'_>,
    start: usize,
    raw: bool,
    kind: StringKind,
) -> Result<TokenKind, Diagnostic> {
    let quote = cur.bump().unwrap_or('"');
    let delimiter = if quote == '"' {
        if cur.eat_str("\"\"") { "\"\"\"" } else { "\"" }
    } else if cur.eat_str("''") {
        "'''"
    } else {
        "'"
    };

    let mut out = String::new();
    let mut fields = Vec::new();
    let mut strings = Vec::new();
    let mut template_fields = Vec::new();
    while !cur.is_eof() {
        if cur.eat_str(delimiter) {
            return Ok(match kind {
                StringKind::Formatted => TokenKind::FormattedStr {
                    template: out,
                    fields,
                },
                StringKind::Template => {
                    strings.push(out);
                    TokenKind::TemplateStr {
                        strings,
                        fields: template_fields,
                    }
                }
                StringKind::Plain => TokenKind::StrLit(out),
            });
        }
        if kind != StringKind::Plain && cur.eat_char('{') {
            if cur.eat_char('{') {
                out.push('{');
                if kind == StringKind::Formatted {
                    out.push('{');
                }
            } else if kind == StringKind::Template {
                let (field, debug_text) = lex_template_field(cur, raw)?;
                out.push_str(debug_text);
                strings.push(std::mem::take(&mut out));
                template_fields.push(field);
            } else {
                let (field, spec) = lex_format_field(cur, cur.pos().saturating_sub(1))?;
                fields.push(field);
                out.push('{');
                out.push_str(spec);
                out.push('}');
            }
            continue;
        }
        if kind != StringKind::Plain && cur.eat_char('}') {
            if !cur.eat_char('}') {
                return Err(string_diagnostic(
                    ErrorCode::ErrTomlSyntax,
                    cur.span_from(cur.pos().saturating_sub(1)),
                    "unmatched closing brace in MicroPython interpolated string",
                ));
            }
            out.push('}');
            if kind == StringKind::Formatted {
                out.push('}');
            }
            continue;
        }
        if matches!(cur.peek(), Some('\n' | '\r')) {
            if delimiter.len() == 1 {
                break;
            }
            if !cur.eat_str("\r\n") {
                let _ = cur.bump();
            }
            out.push('\n');
            continue;
        }
        let escape_start = cur.pos();
        let Some(ch) = cur.bump() else { break };
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        if cur.eat_str("\r\n") || cur.eat_char('\n') || cur.eat_char('\r') {
            if raw {
                out.push_str("\\\n");
            }
            continue;
        }
        let before_escape = cur.checkpoint();
        let Some(escape) = cur.bump() else { break };
        if kind != StringKind::Plain && matches!(escape, '{' | '}') {
            // A backslash is text. It does not quote an interpolation brace.
            out.push('\\');
            cur.restore(before_escape);
            continue;
        }
        if raw {
            out.push('\\');
            out.push(escape);
            continue;
        }
        let decoded = decode_string_escape(cur, escape_start, escape, &mut out)?;
        if kind == StringKind::Formatted && matches!(decoded, '{' | '}') {
            out.push(decoded);
        }
        out.push(decoded);
    }

    Err(string_diagnostic(
        ErrorCode::ErrTomlSyntax,
        cur.span_from(start),
        "unterminated MicroPython string literal",
    ))
}

fn decode_string_escape(
    cur: &mut Cursor<'_>,
    escape_start: usize,
    escape: char,
    out: &mut String,
) -> Result<char, Diagnostic> {
    let decoded = match escape {
        'a' => Some('\x07'),
        'b' => Some('\x08'),
        'v' => Some('\x0b'),
        'f' => Some('\x0c'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        '\\' | '\'' | '"' => Some(escape),
        'x' => string_code_point(cur, 2),
        'u' => string_code_point(cur, 4),
        'U' => string_code_point(cur, 8),
        '0'..='7' => {
            let mut value = escape.to_digit(8).unwrap_or_default();
            for _ in 0..2 {
                let Some(digit) = cur.peek().and_then(|c| c.to_digit(8)) else {
                    break;
                };
                let _ = cur.bump();
                value = value * 8 + digit;
            }
            char::from_u32(value)
        }
        'N' => {
            return Err(string_diagnostic(
                ErrorCode::ErrUnsupportedCapability,
                cur.span_from(escape_start),
                "MicroPython does not support named Unicode escapes",
            ));
        }
        other => {
            out.push('\\');
            Some(other)
        }
    };
    decoded.ok_or_else(|| {
        string_diagnostic(
            ErrorCode::ErrTomlSyntax,
            cur.span_from(escape_start),
            "invalid MicroPython string escape",
        )
    })
}

fn lex_template_field<'a>(
    cur: &mut Cursor<'a>,
    raw: bool,
) -> Result<(TemplateField, &'a str), Diagnostic> {
    let start = cur.pos();
    let expression = lex_template_expression(cur, start)?;
    let mut debug_text = "";
    if cur.eat_char('=') {
        cur.skip_horizontal_whitespace();
        debug_text = cur.slice_from(start);
    }

    let conversion = if cur.eat_char('!') {
        match cur.bump() {
            Some(c @ ('s' | 'r')) => Some(c),
            _ => {
                return Err(string_diagnostic(
                    ErrorCode::ErrTomlSyntax,
                    cur.span_from(start),
                    "MicroPython template conversion must be !s or !r",
                ));
            }
        }
    } else if !debug_text.is_empty() && cur.peek() != Some(':') {
        Some('r')
    } else {
        None
    };

    let mut format_spec = Vec::new();
    if cur.eat_char(':') {
        loop {
            let mut text = String::new();
            while let Some(ch) = cur.peek() {
                if matches!(ch, '{' | '}' | '\r' | '\n') {
                    break;
                }
                let escape_start = cur.pos();
                let _ = cur.bump();
                if ch == '\\' && !raw {
                    let Some(escape) = cur.peek() else { break };
                    if matches!(escape, '{' | '}') {
                        text.push(ch);
                        continue;
                    }
                    let _ = cur.bump();
                    let decoded = decode_string_escape(cur, escape_start, escape, &mut text)?;
                    text.push(decoded);
                } else {
                    text.push(ch);
                }
            }
            if !text.is_empty() {
                format_spec.push(TemplateFormatPart::Text(text));
            }
            if !cur.eat_char('{') {
                break;
            }
            let field = lex_template_expression(cur, cur.pos())?;
            if !cur.eat_char('}') {
                return Err(string_diagnostic(
                    ErrorCode::ErrUnsupportedCapability,
                    cur.span_from(start),
                    "nested template format fields must be plain expressions",
                ));
            }
            format_spec.push(TemplateFormatPart::Field(field));
        }
    }
    if !cur.eat_char('}') {
        return Err(string_diagnostic(
            ErrorCode::ErrTomlSyntax,
            cur.span_from(start),
            "unterminated MicroPython template field",
        ));
    }
    Ok((
        TemplateField {
            expression,
            conversion,
            format_spec,
        },
        debug_text,
    ))
}

fn lex_template_expression(cur: &mut Cursor<'_>, start: usize) -> Result<Span, Diagnostic> {
    let mut delimiters = Vec::new();
    while let Some(ch) = cur.peek() {
        if matches!(ch, '\'' | '"') {
            let _ = lex_string(cur, cur.pos(), false, StringKind::Plain)?;
            continue;
        }
        if delimiters.is_empty() {
            if ["!=", "==", "<=", ">="]
                .into_iter()
                .any(|op| cur.eat_str(op))
            {
                continue;
            }
            if matches!(ch, '}' | ':' | '!' | '=') {
                let expression = cur.slice_from(start);
                if !expression.trim().is_empty() {
                    return Ok(cur.span_from(start));
                }
                break;
            }
        }
        match ch {
            '(' => delimiters.push(')'),
            '[' => delimiters.push(']'),
            '{' => delimiters.push('}'),
            ')' | ']' | '}' if delimiters.pop() != Some(ch) => break,
            _ => {}
        }
        let _ = cur.bump();
    }
    Err(string_diagnostic(
        ErrorCode::ErrTomlSyntax,
        cur.span_from(start),
        "invalid MicroPython template field",
    ))
}

fn lex_format_field<'a>(cur: &mut Cursor<'a>, start: usize) -> Result<(Span, &'a str), Diagnostic> {
    let expr_start = cur.pos();
    let mut delimiters = Vec::new();
    let unclosed = |cur: &Cursor<'_>| {
        string_diagnostic(
            ErrorCode::ErrTomlSyntax,
            cur.span_from(start),
            "unterminated or mismatched MicroPython f-string field",
        )
    };
    while let Some(ch) = cur.peek() {
        if matches!(ch, '\'' | '"') {
            let _ = lex_string(cur, cur.pos(), false, StringKind::Plain)?;
            continue;
        }
        if delimiters.is_empty() && matches!(ch, '}' | ':') {
            let span = cur.span_from(expr_start);
            if cur.slice_from(expr_start).trim().is_empty() {
                return Err(string_diagnostic(
                    ErrorCode::ErrTomlSyntax,
                    cur.span_from(start),
                    "empty MicroPython f-string field",
                ));
            }
            let spec = if ch == ':' {
                cur.eat_while(|c| !matches!(c, '{' | '}' | '\r' | '\n'))
            } else {
                ""
            };
            if !cur.eat_char('}') {
                return Err(string_diagnostic(
                    ErrorCode::ErrUnsupportedCapability,
                    cur.span_from(start),
                    "MicroPython f-string requires a static format specifier",
                ));
            }
            return Ok((span, spec));
        }
        if delimiters.is_empty() && ch == '!' && !cur.starts_with("!=") {
            let _ = cur.bump();
            return Err(string_diagnostic(
                ErrorCode::ErrUnsupportedCapability,
                cur.span_from(start),
                "MicroPython f-string conversion flags have no ASL format mapping",
            ));
        }
        match ch {
            '(' => delimiters.push(')'),
            '[' => delimiters.push(']'),
            '{' => delimiters.push('}'),
            ')' | ']' | '}' if delimiters.pop() != Some(ch) => return Err(unclosed(cur)),
            _ => {}
        }
        let _ = cur.bump();
    }
    Err(unclosed(cur))
}

fn string_code_point(cur: &mut Cursor<'_>, digits: usize) -> Option<char> {
    let mut value = 0u32;
    for _ in 0..digits {
        let digit = cur.peek()?.to_digit(16)?;
        let _ = cur.bump();
        value = value * 16 + digit;
    }
    char::from_u32(value)
}

fn lex_number(cur: &mut Cursor<'_>, start: usize) -> Result<TokenKind, Diagnostic> {
    if cur.eat_str("0x") || cur.eat_str("0X") {
        let digits = cur.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
        return lex_radix_digits(cur, start, digits, 16);
    }
    if cur.eat_str("0b") || cur.eat_str("0B") {
        let digits = cur.eat_while(|c| matches!(c, '0' | '1' | '_'));
        return lex_radix_digits(cur, start, digits, 2);
    }
    if cur.eat_str("0o") || cur.eat_str("0O") {
        let digits = cur.eat_while(|c| matches!(c, '0'..='7' | '_'));
        return lex_radix_digits(cur, start, digits, 8);
    }

    let int_part = cur.eat_while(|c| c.is_ascii_digit() || c == '_');
    let mut is_float = false;
    if cur.peek() == Some('.') {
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
    let valid_separators = raw.char_indices().all(|(index, ch)| {
        ch != '_'
            || (raw
                .get(..index)
                .and_then(|part| part.chars().next_back())
                .is_some_and(|c| c.is_ascii_digit())
                && raw
                    .get(index.saturating_add(1)..)
                    .and_then(|part| part.chars().next())
                    .is_some_and(|c| c.is_ascii_digit()))
    });
    if !valid_separators
        || (!is_float && raw.starts_with('0') && raw.bytes().any(|b| matches!(b, b'1'..=b'9')))
    {
        return Err(number_diagnostic(
            cur,
            start,
            format!("invalid numeric literal `{raw}`"),
        ));
    }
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

fn lex_radix_digits(
    cur: &Cursor<'_>,
    start: usize,
    digits: &str,
    radix: u32,
) -> Result<TokenKind, Diagnostic> {
    let valid_separators = digits.char_indices().all(|(index, ch)| {
        ch != '_'
            || (digits
                .get(..index)
                .and_then(|part| part.chars().next_back())
                .is_some_and(|c| c.is_digit(radix))
                && digits
                    .get(index.saturating_add(1)..)
                    .and_then(|part| part.chars().next())
                    .is_some_and(|c| c.is_digit(radix)))
    });
    let clean: String = digits.chars().filter(|&c| c != '_').collect();
    if !valid_separators {
        return Err(number_diagnostic(
            cur,
            start,
            format!("invalid integer separators in `{}`", cur.slice_from(start)),
        ));
    }
    i128::from_str_radix(&clean, radix)
        .map(TokenKind::IntLit)
        .map_err(|_| {
            number_diagnostic(
                cur,
                start,
                format!("invalid integer literal `{}`", cur.slice_from(start)),
            )
        })
}

fn number_diagnostic(cur: &Cursor<'_>, start: usize, message: String) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(ErrorCode::ErrTomlSyntax, message);
    diagnostic.span = Some(cur.span_from(start));
    diagnostic
}
