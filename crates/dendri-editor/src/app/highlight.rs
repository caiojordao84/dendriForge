//! Token colors for the CodeStudio buffer.
//! Every color is a `dendri-theme` syntax token passed through [`crate::theme::to_color32`].

use crate::theme;
use dendri_theme::ThemePalette;

/// Monospace font size shared by the CodeStudio buffer and its line-number gutter.
pub(super) const EDITOR_FONT_SIZE: f32 = 14.0;

#[derive(Clone, Copy)]
enum Ink {
    Text,
    Comment,
    Keyword,
    String,
    Number,
    Function,
    Operator,
    Type,
}

/// Layout the whole buffer using an explicit `ThemePalette`.
/// The returned job's text is the source, unchanged.
#[must_use]
pub(super) fn highlight_with_palette(
    text: &str,
    wrap_width: f32,
    palette: &ThemePalette,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let font = egui::FontId::monospace(EDITOR_FONT_SIZE);
    if text.is_empty() {
        job.append("", 0.0, format_for(Ink::Text, palette, font));
        return job;
    }
    let mut rest = text;
    while !rest.is_empty() {
        let (token, ink, next) = next_token(rest);
        if !token.is_empty() {
            job.append(token, 0.0, format_for(ink, palette, font.clone()));
        }
        if next.len() == rest.len() {
            break;
        }
        rest = next;
    }
    job
}

fn format_for(ink: Ink, palette: &ThemePalette, font_id: egui::FontId) -> egui::TextFormat {
    egui::TextFormat {
        font_id,
        color: theme::to_color32(token_color(ink, palette)),
        ..Default::default()
    }
}

fn token_color(ink: Ink, palette: &ThemePalette) -> dendri_theme::Color {
    match ink {
        Ink::Text => palette.prism_fg,
        Ink::Comment => palette.prism_comment,
        Ink::Keyword => palette.prism_keyword,
        Ink::String => palette.prism_string,
        Ink::Number => palette.prism_number,
        Ink::Function => palette.prism_function,
        Ink::Operator => palette.prism_operator,
        Ink::Type => palette.prism_type,
    }
}

fn next_token(text: &str) -> (&str, Ink, &str) {
    if text.starts_with("//") || text.starts_with('#') {
        let (token, next) = take_line(text);
        return (token, Ink::Comment, next);
    }
    if text.starts_with("/*") {
        let (token, next) = take_until(text, "*/", 2);
        return (token, Ink::Comment, next);
    }
    if text.starts_with("(*") {
        let (token, next) = take_until(text, "*)", 2);
        return (token, Ink::Comment, next);
    }
    if text.starts_with('"') {
        let (token, next) = take_quoted(text, '"');
        return (token, Ink::String, next);
    }
    if text.starts_with('\'') {
        let (token, next) = take_quoted(text, '\'');
        return (token, Ink::String, next);
    }
    if starts_with_digit(text) {
        let (token, next) = take_while(text, |ch| ch.is_ascii_digit());
        return (token, Ink::Number, next);
    }
    if starts_with_ident(text) {
        let (token, next) = take_while(text, |ch| ch.is_ascii_alphanumeric() || ch == '_');
        let ink = if is_type(token) {
            Ink::Type
        } else if is_keyword(token) {
            Ink::Keyword
        } else if next_is_call(next) {
            Ink::Function
        } else {
            Ink::Text
        };
        return (token, ink, next);
    }
    if starts_with_space(text) {
        let (token, next) = take_while(text, char::is_whitespace);
        return (token, Ink::Text, next);
    }
    let (token, next) = take_one(text);
    (token, Ink::Operator, next)
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "void"
            | "if"
            | "else"
            | "for"
            | "while"
            | "return"
            | "true"
            | "false"
            | "bool"
            | "int"
            | "const"
            | "include"
            | "define"
            | "HIGH"
            | "LOW"
            | "INPUT"
            | "OUTPUT"
            | "INPUT_PULLUP"
            // IEC 61131-3 Structured Text keywords
            | "PROGRAM"
            | "END_PROGRAM"
            | "FUNCTION"
            | "END_FUNCTION"
            | "FUNCTION_BLOCK"
            | "END_FUNCTION_BLOCK"
            | "VAR"
            | "VAR_INPUT"
            | "VAR_OUTPUT"
            | "VAR_IN_OUT"
            | "VAR_GLOBAL"
            | "END_VAR"
            | "IF"
            | "THEN"
            | "ELSIF"
            | "ELSE"
            | "END_IF"
            | "CASE"
            | "OF"
            | "END_CASE"
            | "FOR"
            | "TO"
            | "BY"
            | "DO"
            | "END_FOR"
            | "WHILE"
            | "END_WHILE"
            | "REPEAT"
            | "UNTIL"
            | "END_REPEAT"
            | "RETURN"
            | "EXIT"
            | "TRUE"
            | "FALSE"
            | "AND"
            | "OR"
            | "XOR"
            | "NOT"
            | "MOD"
            // MicroPython keywords
            | "from"
            | "import"
            | "def"
            | "class"
            | "elif"
            | "pass"
            | "global"
            | "and"
            | "or"
            | "not"
            | "in"
            | "break"
            | "continue"
            | "True"
            | "False"
            | "None"
            // Rust keywords
            | "use"
            | "pub"
            | "crate"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "fn"
            | "let"
            | "mut"
            | "static"
            | "match"
            | "loop"
            | "as"
            | "self"
            | "Self"
    )
}

fn is_type(word: &str) -> bool {
    matches!(
        word,
        "uint8_t"
            | "uint16_t"
            | "int16_t"
            | "int32_t"
            | "uint32_t"
            | "BOOL"
            | "BYTE"
            | "WORD"
            | "DWORD"
            | "SINT"
            | "INT"
            | "DINT"
            | "LINT"
            | "USINT"
            | "UINT"
            | "UDINT"
            | "ULINT"
            | "REAL"
            | "LREAL"
            | "TIME"
            | "STRING"
            | "TON"
            | "TOF"
            | "TP"
            | "CTU"
            | "CTD"
            | "CTUD"
            | "R_TRIG"
            | "F_TRIG"
            | "SR"
            | "RS"
            // MicroPython types & HAL classes
            | "Pin"
            | "ADC"
            | "PWM"
            | "Final"
            | "Protocol"
            | "IntEnum"
            | "dataclass"
            | "float"
            | "str"
            | "list"
            // Rust primitive & dendri_hal types
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "f32"
            | "f64"
            | "usize"
            | "isize"
            | "PinOut"
            | "PinIn"
            | "AdcPin"
            | "PwmPin"
            | "Program"
    )
}

fn next_is_call(text: &str) -> bool {
    text.chars().find(|ch| !ch.is_whitespace()) == Some('(')
}

fn starts_with_digit(text: &str) -> bool {
    text.chars().next().is_some_and(|ch| ch.is_ascii_digit())
}

fn starts_with_ident(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
}

fn starts_with_space(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_whitespace)
}

fn take_one(text: &str) -> (&str, &str) {
    let Some(ch) = text.chars().next() else {
        return ("", "");
    };
    split_at(text, ch.len_utf8())
}

fn take_while(text: &str, mut pred: impl FnMut(char) -> bool) -> (&str, &str) {
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        if !pred(ch) {
            break;
        }
        end = index + ch.len_utf8();
    }
    split_at(text, end)
}

fn take_line(text: &str) -> (&str, &str) {
    let end = text.find('\n').map_or(text.len(), |index| index + 1);
    split_at(text, end)
}

fn take_until<'a>(text: &'a str, marker: &str, marker_len: usize) -> (&'a str, &'a str) {
    let end = text
        .find(marker)
        .map_or(text.len(), |index| index + marker_len);
    split_at(text, end)
}

fn take_quoted(text: &str, quote: char) -> (&str, &str) {
    let mut end = 0;
    let mut escaped = false;
    let mut opened = false;
    for (index, ch) in text.char_indices() {
        end = index + ch.len_utf8();
        if !opened {
            opened = true;
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            break;
        }
    }
    split_at(text, end)
}

fn split_at(text: &str, end: usize) -> (&str, &str) {
    text.split_at_checked(end).unwrap_or((text, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_keeps_every_character() {
        let src = "void setup() {\n  // note\n  delay(1);\n}\n";
        let job = highlight_with_palette(src, 400.0, &ThemePalette::DARK);
        assert_eq!(job.text, src);
    }

    #[test]
    fn highlight_uses_palette_tokens_for_light_and_dark() {
        let src = "PROGRAM Main\n(* comment *)\nVAR x : BOOL := TRUE; END_VAR\nEND_PROGRAM\n";
        let light = highlight_with_palette(src, 400.0, &ThemePalette::LIGHT);
        let dark = highlight_with_palette(src, 400.0, &ThemePalette::DARK);
        assert_eq!(light.text, src);
        assert_eq!(dark.text, src);
        let light_kw = theme::to_color32(ThemePalette::LIGHT.prism_keyword);
        let dark_kw = theme::to_color32(ThemePalette::DARK.prism_keyword);
        assert_ne!(light_kw, dark_kw);
        assert_eq!(
            light.sections.first().map(|sec| sec.format.color),
            Some(light_kw)
        );
        assert_eq!(
            dark.sections.first().map(|sec| sec.format.color),
            Some(dark_kw)
        );
        let light_comment = theme::to_color32(ThemePalette::LIGHT.prism_comment);
        assert!(
            light
                .sections
                .iter()
                .any(|sec| sec.format.color == light_comment)
        );
        let light_type = theme::to_color32(ThemePalette::LIGHT.prism_type);
        assert!(
            light
                .sections
                .iter()
                .any(|sec| sec.format.color == light_type)
        );
    }

    #[test]
    fn highlight_supports_micropython_and_rust_tokens() {
        let mpy = "from machine import Pin\n# comment\ndef loop():\n    led = Pin(2, Pin.OUT)\n";
        let mpy_job = highlight_with_palette(mpy, 400.0, &ThemePalette::DARK);
        assert_eq!(mpy_job.text, mpy);
        let kw = theme::to_color32(ThemePalette::DARK.prism_keyword);
        let ty = theme::to_color32(ThemePalette::DARK.prism_type);
        let cm = theme::to_color32(ThemePalette::DARK.prism_comment);
        assert!(mpy_job.sections.iter().any(|s| s.format.color == kw));
        assert!(mpy_job.sections.iter().any(|s| s.format.color == ty));
        assert!(mpy_job.sections.iter().any(|s| s.format.color == cm));

        let rs = "use dendri_hal::prelude::*;\npub struct Program { pub led: PinOut }\n";
        let rs_job = highlight_with_palette(rs, 400.0, &ThemePalette::DARK);
        assert_eq!(rs_job.text, rs);
        assert!(rs_job.sections.iter().any(|s| s.format.color == kw));
        assert!(rs_job.sections.iter().any(|s| s.format.color == ty));
    }
}
