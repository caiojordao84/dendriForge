//! UTF-8-safe lexer for the Wave 3 Rust Dendri HAL subset (`docs/lbc/rust.md`).
//!
//! Preserves all Rust comments (`//`, `///`, `//!`, nested `/* ... */`, `/** ... */`, `/*! ... */`)
//! verbatim via `dendri_frontend_core::lex_rust_comment` + `merge_contiguous_leading_comments`.

use dendri_frontend_core::{
    Cursor, LineIndex, RawComment, is_ident_continue, is_ident_start, lex_rust_comment,
    merge_contiguous_leading_comments,
};
use dendri_span::{Diagnostic, ErrorCode, Span};

/// Lexical token kinds for the Wave 3 Rust subset.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    Eof,
    Ident(String),
    IntLit(i128),
    FloatLit(f64),
    StrLit(String),

    // Keywords
    KwUse,
    KwMod,
    KwPub,
    KwCrate,
    KwStruct,
    KwEnum,
    KwTrait,
    KwImpl,
    KwFn,
    KwLet,
    KwMut,
    KwConst,
    KwStatic,
    KwFor,
    KwIn,
    KwWhile,
    KwLoop,
    KwIf,
    KwElse,
    KwMatch,
    KwBreak,
    KwContinue,
    KwReturn,
    KwAs,
    KwTrue,
    KwFalse,
    KwSelfLower,
    KwSelfUpper,

    // Punctuation & operators
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Dot,
    DotDot,
    DotDotEq,
    Colon,
    ColonColon,
    Arrow,
    FatArrow,
    Hash,
    Bang,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Shl,
    Shr,
    Eq,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
}

/// Single spanned Rust token.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line: u32,
}

/// Lexer output: token stream + merged verbatim comments.
#[derive(Debug, Clone)]
pub(crate) struct LexOutput {
    pub tokens: Vec<Token>,
    pub comments: Vec<RawComment>,
}

/// Tokenizes `src` into Rust tokens and verbatim `ADR-027` comments.
pub(crate) fn lex_rust(src: &str) -> Result<LexOutput, Vec<Diagnostic>> {
    let line_index = LineIndex::new(src);
    let mut cur = Cursor::new(src);
    let mut tokens: Vec<Token> = Vec::new();
    let mut raw_comments: Vec<RawComment> = Vec::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut last_code_line: u32 = 0;

    while !cur.is_eof() {
        let blank_lines = cur.skip_whitespace_and_count_blank_lines();
        if cur.is_eof() {
            break;
        }

        // Comments (`//`, `///`, `//!`, nested `/* ... */`, `/** ... */`, `/*! ... */`)
        if cur.starts_with("//") || cur.starts_with("/*") {
            let start_line = line_index.line_of(cur.pos_u32());
            match lex_rust_comment(&mut cur) {
                Ok(Some((body, style, span))) => {
                    let end_line = line_index.line_of(cur.pos_u32());
                    raw_comments.push(RawComment {
                        text: body,
                        style,
                        span,
                        start_line,
                        end_line,
                        blank_lines_before: blank_lines,
                        preceded_by_code_on_line: last_code_line == start_line,
                    });
                }
                Ok(None) => {}
                Err(d) => diagnostics.push(d),
            }
            continue;
        }

        let start = cur.pos();
        let line = line_index.line_of(cur.pos_u32());
        let Some(ch) = cur.peek() else {
            break;
        };

        // String literal `"..."`
        if ch == '"' {
            match lex_string(&mut cur, start) {
                Ok(s) => {
                    last_code_line = line;
                    tokens.push(Token {
                        kind: TokenKind::StrLit(s),
                        span: cur.span_from(start),
                        line,
                    });
                }
                Err(d) => diagnostics.push(d),
            }
            continue;
        }

        // Numeric literal (decimal / hex / bin / oct / float with optional Rust type suffix `i32`/`u32`/`f32`...)
        if ch.is_ascii_digit() {
            match lex_number(&mut cur, start) {
                Ok(kind) => {
                    last_code_line = line;
                    tokens.push(Token {
                        kind,
                        span: cur.span_from(start),
                        line,
                    });
                }
                Err(d) => diagnostics.push(d),
            }
            continue;
        }

        // Identifier or keyword
        if is_ident_start(ch) {
            let ident = cur.eat_while(is_ident_continue);
            let kind = match ident {
                "use" => TokenKind::KwUse,
                "mod" => TokenKind::KwMod,
                "pub" => TokenKind::KwPub,
                "crate" => TokenKind::KwCrate,
                "struct" => TokenKind::KwStruct,
                "enum" => TokenKind::KwEnum,
                "trait" => TokenKind::KwTrait,
                "impl" => TokenKind::KwImpl,
                "fn" => TokenKind::KwFn,
                "let" => TokenKind::KwLet,
                "mut" => TokenKind::KwMut,
                "const" => TokenKind::KwConst,
                "static" => TokenKind::KwStatic,
                "for" => TokenKind::KwFor,
                "in" => TokenKind::KwIn,
                "while" => TokenKind::KwWhile,
                "loop" => TokenKind::KwLoop,
                "if" => TokenKind::KwIf,
                "else" => TokenKind::KwElse,
                "match" => TokenKind::KwMatch,
                "break" => TokenKind::KwBreak,
                "continue" => TokenKind::KwContinue,
                "return" => TokenKind::KwReturn,
                "as" => TokenKind::KwAs,
                "true" => TokenKind::KwTrue,
                "false" => TokenKind::KwFalse,
                "self" => TokenKind::KwSelfLower,
                "Self" => TokenKind::KwSelfUpper,
                other => TokenKind::Ident(other.to_owned()),
            };
            last_code_line = line;
            tokens.push(Token {
                kind,
                span: cur.span_from(start),
                line,
            });
            continue;
        }

        // Multi-char operators & punctuation
        let kind = if cur.eat_str("..=") {
            Some(TokenKind::DotDotEq)
        } else if cur.eat_str("<<=") {
            Some(TokenKind::ShlEq)
        } else if cur.eat_str(">>=") {
            Some(TokenKind::ShrEq)
        } else if cur.eat_str("..") {
            Some(TokenKind::DotDot)
        } else if cur.eat_str("::") {
            Some(TokenKind::ColonColon)
        } else if cur.eat_str("->") {
            Some(TokenKind::Arrow)
        } else if cur.eat_str("=>") {
            Some(TokenKind::FatArrow)
        } else if cur.eat_str("==") {
            Some(TokenKind::EqEq)
        } else if cur.eat_str("!=") {
            Some(TokenKind::BangEq)
        } else if cur.eat_str("<=") {
            Some(TokenKind::Le)
        } else if cur.eat_str(">=") {
            Some(TokenKind::Ge)
        } else if cur.eat_str("&&") {
            Some(TokenKind::AmpAmp)
        } else if cur.eat_str("||") {
            Some(TokenKind::PipePipe)
        } else if cur.eat_str("<<") {
            Some(TokenKind::Shl)
        } else if cur.eat_str(">>") {
            Some(TokenKind::Shr)
        } else if cur.eat_str("+=") {
            Some(TokenKind::PlusEq)
        } else if cur.eat_str("-=") {
            Some(TokenKind::MinusEq)
        } else if cur.eat_str("*=") {
            Some(TokenKind::StarEq)
        } else if cur.eat_str("/=") {
            Some(TokenKind::SlashEq)
        } else if cur.eat_str("%=") {
            Some(TokenKind::PercentEq)
        } else if cur.eat_str("&=") {
            Some(TokenKind::AmpEq)
        } else if cur.eat_str("|=") {
            Some(TokenKind::PipeEq)
        } else if cur.eat_str("^=") {
            Some(TokenKind::CaretEq)
        } else {
            let _ = cur.bump();
            match ch {
                '(' => Some(TokenKind::LParen),
                ')' => Some(TokenKind::RParen),
                '{' => Some(TokenKind::LBrace),
                '}' => Some(TokenKind::RBrace),
                '[' => Some(TokenKind::LBracket),
                ']' => Some(TokenKind::RBracket),
                ';' => Some(TokenKind::Semi),
                ',' => Some(TokenKind::Comma),
                '.' => Some(TokenKind::Dot),
                ':' => Some(TokenKind::Colon),
                '#' => Some(TokenKind::Hash),
                '!' => Some(TokenKind::Bang),
                '+' => Some(TokenKind::Plus),
                '-' => Some(TokenKind::Minus),
                '*' => Some(TokenKind::Star),
                '/' => Some(TokenKind::Slash),
                '%' => Some(TokenKind::Percent),
                '&' => Some(TokenKind::Amp),
                '|' => Some(TokenKind::Pipe),
                '^' => Some(TokenKind::Caret),
                '=' => Some(TokenKind::Eq),
                '<' => Some(TokenKind::Lt),
                '>' => Some(TokenKind::Gt),
                other => {
                    let mut d = Diagnostic::new(
                        ErrorCode::ErrTomlSyntax,
                        format!("unexpected character `{other}` in Rust source"),
                    );
                    d.span = Some(cur.span_from(start));
                    diagnostics.push(d);
                    None
                }
            }
        };

        if let Some(k) = kind {
            last_code_line = line;
            tokens.push(Token {
                kind: k,
                span: cur.span_from(start),
                line,
            });
        }
    }

    let eof_pos = cur.pos_u32();
    let eof_line = line_index.line_of(eof_pos);
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(eof_pos, eof_pos),
        line: eof_line,
    });

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    let comments = merge_contiguous_leading_comments(raw_comments);
    Ok(LexOutput { tokens, comments })
}

fn lex_string(cur: &mut Cursor<'_>, start: usize) -> Result<String, Diagnostic> {
    let _ = cur.bump(); // opening `"`
    let mut out = String::new();
    while let Some(c) = cur.bump() {
        if c == '"' {
            return Ok(out);
        }
        if c == '\\' {
            match cur.bump() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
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
    let mut d = Diagnostic::new(ErrorCode::ErrTomlSyntax, "unterminated Rust string literal");
    d.span = Some(cur.span_from(start));
    Err(d)
}

fn lex_number(cur: &mut Cursor<'_>, start: usize) -> Result<TokenKind, Diagnostic> {
    if cur.eat_str("0x") || cur.eat_str("0X") {
        let digits = cur.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
        skip_num_suffix(cur);
        let clean: String = digits.chars().filter(|&c| c != '_').collect();
        return i128::from_str_radix(&clean, 16)
            .map(TokenKind::IntLit)
            .map_err(|_| {
                let mut d = Diagnostic::new(
                    ErrorCode::ErrTomlSyntax,
                    format!("invalid hex literal `0x{digits}`"),
                );
                d.span = Some(cur.span_from(start));
                d
            });
    }
    if cur.eat_str("0b") || cur.eat_str("0B") {
        let digits = cur.eat_while(|c| matches!(c, '0' | '1' | '_'));
        skip_num_suffix(cur);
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
        skip_num_suffix(cur);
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

    let _ = cur.eat_while(|c| c.is_ascii_digit() || c == '_');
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

    let num_end = cur.pos();
    let suffix = skip_num_suffix(cur);
    if matches!(suffix, "f32" | "f64") {
        is_float = true;
    }

    let raw = cur.source().get(start..num_end).unwrap_or("");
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

fn skip_num_suffix<'a>(cur: &mut Cursor<'a>) -> &'a str {
    if cur.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
        cur.eat_while(|c| c.is_ascii_alphanumeric() || c == '_')
    } else {
        ""
    }
}
