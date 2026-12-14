//! UTF-8-safe lexer for ASL v2 canonical expressions (`01-asl-ir-and-project-schema.md` §4.2).

use dendri_span::Span;
use thiserror::Error;

/// Lexical token kinds in the ASL v2 expression grammar.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals
    Bool(bool),
    Int(i128),
    /// The unsigned magnitude of `i128::MIN`, valid only after a prefix minus.
    IntMinMagnitude,
    Float(f64),
    TimeUs(i64),
    String(String),

    // Identifiers & keywords
    Ident(String),
    Foreign,
    Not,
    BitNot,
    Mod,
    FloorDiv,
    FloorMod,
    Shl,
    Shr,
    BitAnd,
    BitXor,
    BitOr,
    And,
    Xor,
    Or,

    // Punctuation & operators
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Dot,
    ColonEq,
    Plus,
    Minus,
    Star,
    Slash,
    Lt,
    Le,
    Gt,
    Ge,
    EqEq,
    BangEq,

    Eof,
}

/// Spanned lexical token.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Lexer errors with exact byte spans.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LexError {
    #[error("unexpected character `{ch}` at {span}")]
    UnexpectedChar { ch: char, span: Span },
    #[error("unterminated string literal at {span}")]
    UnterminatedString { span: Span },
    #[error("invalid escape sequence in string literal at {span}")]
    InvalidEscape { span: Span },
    #[error("invalid numeric literal `{text}` at {span}")]
    InvalidNumber { text: String, span: Span },
    #[error("invalid IEC time literal `{text}` at {span}")]
    InvalidTimeLiteral { text: String, span: Span },
    #[error("unexpected `{found}` (expected `{expected}`) at {span}")]
    UnexpectedTokenChar {
        found: String,
        expected: &'static str,
        span: Span,
    },
}

impl LexError {
    /// Byte range relative to the source passed to the lexer.
    #[must_use]
    pub const fn span(&self) -> Span {
        match *self {
            Self::UnexpectedChar { span, .. }
            | Self::UnterminatedString { span }
            | Self::InvalidEscape { span }
            | Self::InvalidNumber { span, .. }
            | Self::InvalidTimeLiteral { span, .. }
            | Self::UnexpectedTokenChar { span, .. } => span,
        }
    }
}

/// Decodes one canonical double-quoted string and returns its consumed byte count.
/// Used by the ASL lexer and the visual languages' textual notation.
pub fn scan_quoted_string(source: &str) -> Result<(String, usize), LexError> {
    let mut lexer = Lexer::new(source);
    let value = lexer.lex_string_value()?;
    Ok((value, lexer.pos))
}

/// Returns `true` if `ident` is a reserved keyword in the canonical ASL expression grammar.
#[must_use]
pub fn is_reserved_keyword(ident: &str) -> bool {
    keyword_kind(ident).is_some()
}

fn keyword_kind(text: &str) -> Option<TokenKind> {
    Some(match text {
        "true" => TokenKind::Bool(true),
        "false" => TokenKind::Bool(false),
        "FOREIGN" => TokenKind::Foreign,
        "NOT" => TokenKind::Not,
        "BIT_NOT" => TokenKind::BitNot,
        "MOD" => TokenKind::Mod,
        "DIV_FLOOR" => TokenKind::FloorDiv,
        "MOD_FLOOR" => TokenKind::FloorMod,
        "SHL" => TokenKind::Shl,
        "SHR" => TokenKind::Shr,
        "BIT_AND" => TokenKind::BitAnd,
        "BIT_XOR" => TokenKind::BitXor,
        "BIT_OR" => TokenKind::BitOr,
        "AND" => TokenKind::And,
        "XOR" => TokenKind::Xor,
        "OR" => TokenKind::Or,
        _ => return None,
    })
}

/// Tokenizes `src` into a complete vector ending with [`TokenKind::Eof`].
pub fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
    let mut lexer = Lexer::new(src);
    let mut tokens = Vec::new();
    loop {
        let tok = lexer.next_token()?;
        let is_eof = tok.kind == TokenKind::Eof;
        tokens.push(tok);
        if is_eof {
            break;
        }
    }
    Ok(tokens)
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    const fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn remaining(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn peek_char(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    fn peek_second_char(&self) -> Option<char> {
        let mut iter = self.remaining().chars();
        iter.next()?;
        iter.next()
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos = self.pos.saturating_add(ch.len_utf8());
        Some(ch)
    }

    fn span_from(&self, start: usize) -> Span {
        let s = u32::try_from(start).unwrap_or(u32::MAX);
        let e = u32::try_from(self.pos).unwrap_or(u32::MAX);
        Span::new(s, e)
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch.is_whitespace() {
                self.bump_char();
            } else {
                break;
            }
        }
    }

    fn next_token(&mut self) -> Result<Token, LexError> {
        self.skip_whitespace();
        let start = self.pos;
        let Some(ch) = self.peek_char() else {
            return Ok(Token {
                kind: TokenKind::Eof,
                span: self.span_from(start),
            });
        };

        // IEC TIME literal: `T#...` or `t#...`
        if (ch == 'T' || ch == 't') && self.peek_second_char() == Some('#') {
            return self.lex_time_literal();
        }

        if ch == '"' {
            return self.lex_string();
        }

        if ch.is_ascii_digit() {
            return self.lex_number();
        }

        if ch.is_ascii_alphabetic() || ch == '_' {
            return Ok(self.lex_ident_or_keyword());
        }

        self.bump_char();
        let kind = match ch {
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            ',' => TokenKind::Comma,
            '.' => TokenKind::Dot,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            ':' => {
                if self.peek_char() == Some('=') {
                    self.bump_char();
                    TokenKind::ColonEq
                } else {
                    return Err(LexError::UnexpectedTokenChar {
                        found: ":".to_owned(),
                        expected: ":=",
                        span: self.span_from(start),
                    });
                }
            }
            '<' => {
                if self.peek_char() == Some('=') {
                    self.bump_char();
                    TokenKind::Le
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.peek_char() == Some('=') {
                    self.bump_char();
                    TokenKind::Ge
                } else {
                    TokenKind::Gt
                }
            }
            '=' => {
                if self.peek_char() == Some('=') {
                    self.bump_char();
                    TokenKind::EqEq
                } else {
                    return Err(LexError::UnexpectedTokenChar {
                        found: "=".to_owned(),
                        expected: "==",
                        span: self.span_from(start),
                    });
                }
            }
            '!' => {
                if self.peek_char() == Some('=') {
                    self.bump_char();
                    TokenKind::BangEq
                } else {
                    return Err(LexError::UnexpectedTokenChar {
                        found: "!".to_owned(),
                        expected: "!=",
                        span: self.span_from(start),
                    });
                }
            }
            other => {
                return Err(LexError::UnexpectedChar {
                    ch: other,
                    span: self.span_from(start),
                });
            }
        };

        Ok(Token {
            kind,
            span: self.span_from(start),
        })
    }

    fn lex_ident_or_keyword(&mut self) -> Token {
        let start = self.pos;
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                self.bump_char();
            } else {
                break;
            }
        }
        let text = self.src.get(start..self.pos).unwrap_or("");
        let kind = keyword_kind(text).unwrap_or_else(|| TokenKind::Ident(text.to_owned()));
        Token {
            kind,
            span: self.span_from(start),
        }
    }

    fn lex_number(&mut self) -> Result<Token, LexError> {
        let start = self.pos;
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() || ch == '_' {
                self.bump_char();
            } else {
                break;
            }
        }

        // IEC radix literal: `16#FF`, `2#1010`, `8#77`
        if self.peek_char() == Some('#') {
            let base_str = self.src.get(start..self.pos).unwrap_or("");
            self.bump_char(); // '#'
            let digits_start = self.pos;
            while let Some(ch) = self.peek_char() {
                if ch.is_ascii_hexdigit() || ch == '_' {
                    self.bump_char();
                } else {
                    break;
                }
            }
            let raw_full = self.src.get(start..self.pos).unwrap_or("");
            let span = self.span_from(start);
            let radix: u32 = base_str.parse().map_err(|_| LexError::InvalidNumber {
                text: raw_full.to_owned(),
                span,
            })?;
            if !matches!(radix, 2 | 8 | 10 | 16) {
                return Err(LexError::InvalidNumber {
                    text: raw_full.to_owned(),
                    span,
                });
            }
            let cleaned: String = self
                .src
                .get(digits_start..self.pos)
                .unwrap_or("")
                .chars()
                .filter(|&c| c != '_')
                .collect();
            if cleaned.is_empty() {
                return Err(LexError::InvalidNumber {
                    text: raw_full.to_owned(),
                    span,
                });
            }
            return Ok(Token {
                kind: integer_kind(&cleaned, radix).ok_or_else(|| LexError::InvalidNumber {
                    text: raw_full.to_owned(),
                    span,
                })?,
                span,
            });
        }

        // Float fractional and/or exponent part
        let mut is_float = false;
        if self.peek_char() == Some('.')
            && self.peek_second_char().is_some_and(|c| c.is_ascii_digit())
        {
            is_float = true;
            self.bump_char(); // '.'
            while let Some(ch) = self.peek_char() {
                if ch.is_ascii_digit() || ch == '_' {
                    self.bump_char();
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek_char(), Some('e' | 'E')) {
            is_float = true;
            self.bump_char();
            if matches!(self.peek_char(), Some('+' | '-')) {
                self.bump_char();
            }
            let exp_start = self.pos;
            while let Some(ch) = self.peek_char() {
                if ch.is_ascii_digit() || ch == '_' {
                    self.bump_char();
                } else {
                    break;
                }
            }
            if self.pos == exp_start {
                return Err(LexError::InvalidNumber {
                    text: self.src.get(start..self.pos).unwrap_or("").to_owned(),
                    span: self.span_from(start),
                });
            }
        }

        let raw = self.src.get(start..self.pos).unwrap_or("");
        let span = self.span_from(start);
        let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
        if is_float {
            let val: f64 = cleaned.parse().map_err(|_| LexError::InvalidNumber {
                text: raw.to_owned(),
                span,
            })?;
            if !val.is_finite() {
                return Err(LexError::InvalidNumber {
                    text: raw.to_owned(),
                    span,
                });
            }
            Ok(Token {
                kind: TokenKind::Float(val),
                span,
            })
        } else {
            Ok(Token {
                kind: integer_kind(&cleaned, 10).ok_or_else(|| LexError::InvalidNumber {
                    text: raw.to_owned(),
                    span,
                })?,
                span,
            })
        }
    }

    fn lex_time_literal(&mut self) -> Result<Token, LexError> {
        let start = self.pos;
        self.bump_char(); // 'T' / 't'
        self.bump_char(); // '#'
        let (body, value) = crate::duration::scan_duration(self.remaining());
        self.pos += body.len();
        let full = self.src.get(start..self.pos).unwrap_or("");
        let span = self.span_from(start);
        let total_us = value.ok_or_else(|| LexError::InvalidTimeLiteral {
            text: full.to_owned(),
            span,
        })?;
        Ok(Token {
            kind: TokenKind::TimeUs(total_us),
            span,
        })
    }

    fn lex_string(&mut self) -> Result<Token, LexError> {
        let start = self.pos;
        let value = self.lex_string_value()?;
        Ok(Token {
            kind: TokenKind::String(value),
            span: self.span_from(start),
        })
    }

    fn lex_string_value(&mut self) -> Result<String, LexError> {
        let start = self.pos;
        if self.bump_char() != Some('"') {
            return Err(LexError::UnexpectedTokenChar {
                found: self.src.get(start..self.pos).unwrap_or("").to_owned(),
                expected: "\"",
                span: self.span_from(start),
            });
        }
        let mut out = String::new();
        while let Some(ch) = self.bump_char() {
            match ch {
                '"' => return Ok(out),
                '\\' => {
                    let esc_start = self.pos.saturating_sub(1);
                    let Some(esc) = self.bump_char() else {
                        return Err(LexError::UnterminatedString {
                            span: self.span_from(start),
                        });
                    };
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        '0' => out.push('\0'),
                        'u' => {
                            if self.bump_char() != Some('{') {
                                return Err(LexError::InvalidEscape {
                                    span: self.span_from(esc_start),
                                });
                            }
                            let hex_start = self.pos;
                            while self.peek_char().is_some_and(|c| c.is_ascii_hexdigit()) {
                                self.bump_char();
                            }
                            let hex_str = self.src.get(hex_start..self.pos).unwrap_or("");
                            if self.peek_char() != Some('}')
                                || hex_str.is_empty()
                                || hex_str.len() > 6
                            {
                                return Err(LexError::InvalidEscape {
                                    span: self.span_from(esc_start),
                                });
                            }
                            self.bump_char(); // closing brace
                            let code = u32::from_str_radix(hex_str, 16).map_err(|_| {
                                LexError::InvalidEscape {
                                    span: self.span_from(esc_start),
                                }
                            })?;
                            let decoded =
                                char::from_u32(code).ok_or_else(|| LexError::InvalidEscape {
                                    span: self.span_from(esc_start),
                                })?;
                            out.push(decoded);
                        }
                        _ => {
                            return Err(LexError::InvalidEscape {
                                span: self.span_from(esc_start),
                            });
                        }
                    }
                }
                '\n' | '\r' => {
                    return Err(LexError::UnterminatedString {
                        span: self.span_from(start),
                    });
                }
                other => out.push(other),
            }
        }
        Err(LexError::UnterminatedString {
            span: self.span_from(start),
        })
    }
}

fn integer_kind(digits: &str, radix: u32) -> Option<TokenKind> {
    let magnitude = u128::from_str_radix(digits, radix).ok()?;
    if magnitude == i128::MIN.unsigned_abs() {
        return Some(TokenKind::IntMinMagnitude);
    }
    i128::try_from(magnitude).ok().map(TokenKind::Int)
}
