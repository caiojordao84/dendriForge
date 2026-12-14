//! Phase 4.1c checks of token kinds, values, and byte spans before parsing.

use super::{LexOutput, TokenKind, lex_st};
use dendri_ast::{EolStyle, ScalarType};
use dendri_frontend_core::StCommentDialect;
use dendri_span::ErrorCode;

const BOARD: &str = "st_lexical_audit";
const ED3: StCommentDialect = StCommentDialect::Iec61131Ed3;

fn lex(source: &str) -> LexOutput {
    lex_st(source, ED3, BOARD).unwrap_or_else(|errors| panic!("{source:?}: {errors:?}"))
}

fn assert_token(source: &str, expected: TokenKind) {
    let result = lex(source);
    assert_eq!(result.tokens.len(), 2, "{source}");
    let first = &result.tokens[0];
    assert_eq!(first.kind, expected, "{source}");
    assert_eq!(first.span.start, 0, "{source}");
    assert_eq!(first.span.end as usize, source.len(), "{source}");
    let eof = &result.tokens[1];
    assert_eq!(eof.kind, TokenKind::Eof, "{source}");
    assert_eq!(eof.span.start, first.span.end, "{source}");
}

#[test]
fn reserved_words_have_exact_kinds_and_ignore_ascii_case() {
    use TokenKind::*;
    for (spelling, kind) in [
        ("USING", Using),
        ("NAMESPACE", Namespace),
        ("END_NAMESPACE", EndNamespace),
        ("TYPE", Type),
        ("END_TYPE", EndType),
        ("STRUCT", Struct),
        ("END_STRUCT", EndStruct),
        ("PROGRAM", Program),
        ("END_PROGRAM", EndProgram),
        ("ORGANIZATION_BLOCK", OrganizationBlock),
        ("END_ORGANIZATION_BLOCK", EndOrganizationBlock),
        ("FUNCTION", Function),
        ("END_FUNCTION", EndFunction),
        ("FUNCTION_BLOCK", FunctionBlock),
        ("END_FUNCTION_BLOCK", EndFunctionBlock),
        ("VAR_INPUT", VarInput),
        ("VAR_OUTPUT", VarOutput),
        ("VAR_IN_OUT", VarInOut),
        ("VAR", Var),
        ("VAR_TEMP", VarTemp),
        ("VAR_GLOBAL", VarGlobal),
        ("END_VAR", EndVar),
        ("CONSTANT", Constant),
        ("RETAIN", Retain),
        ("PERSISTENT", Persistent),
        ("AT", At),
        ("ARRAY", Array),
        ("OF", Of),
        ("IF", If),
        ("THEN", Then),
        ("ELSIF", Elsif),
        ("ELSE", Else),
        ("END_IF", EndIf),
        ("CASE", Case),
        ("END_CASE", EndCase),
        ("FOR", For),
        ("TO", To),
        ("BY", By),
        ("DO", Do),
        ("END_FOR", EndFor),
        ("WHILE", While),
        ("END_WHILE", EndWhile),
        ("REPEAT", Repeat),
        ("UNTIL", Until),
        ("END_REPEAT", EndRepeat),
        ("EXIT", Exit),
        ("CONTINUE", Continue),
        ("RETURN", Return),
        ("AND", And),
        ("OR", Or),
        ("XOR", Xor),
        ("NOT", Not),
        ("MOD", Mod),
        ("SHL", Shl),
        ("SHR", Shr),
        ("BIT_AND", BitAnd),
        ("BIT_XOR", BitXor),
        ("BIT_OR", BitOr),
        ("BIT_NOT", BitNot),
        ("METHOD", Method),
        ("END_METHOD", EndMethod),
        ("INTERFACE", Interface),
        ("END_INTERFACE", EndInterface),
        ("EXTENDS", Extends),
        ("IMPLEMENTS", Implements),
        ("POINTER", Pointer),
        ("REF_TO", RefTo),
        ("TRUE", Bool(true)),
        ("FALSE", Bool(false)),
    ] {
        assert_token(spelling, kind.clone());
        assert_token(&spelling.to_ascii_lowercase(), kind);
    }

    for identifier in ["Var_Input_2", "DINT", "Oil_Level", "TON"] {
        assert_token(identifier, Ident(identifier.to_owned()));
    }
}

#[test]
fn symbolic_tokens_use_longest_match() {
    use TokenKind::*;
    for (spelling, kind) in [
        ("(", LParen),
        (")", RParen),
        ("[", LBracket),
        ("]", RBracket),
        (",", Comma),
        (".", Dot),
        ("..", DotDot),
        (":", Colon),
        (":=", ColonEq),
        ("=>", FatArrow),
        (";", Semicolon),
        ("+", Plus),
        ("-", Minus),
        ("*", Star),
        ("**", StarStar),
        ("/", Slash),
        ("&", Ampersand),
        ("^", Caret),
        ("=", Eq),
        ("<>", Ne),
        ("<", Lt),
        ("<=", Le),
        (">", Gt),
        (">=", Ge),
    ] {
        assert_token(spelling, kind);
    }
    let range = lex("1..3");
    let visible: Vec<_> = range.tokens.iter().map(|token| &token.kind).collect();
    assert!(matches!(
        visible.as_slice(),
        [Int { value: 1, .. }, DotDot, Int { value: 3, .. }, Eof]
    ));
}

#[test]
fn literals_addresses_and_verbatim_pragmas_keep_values_and_byte_spans() {
    use TokenKind::*;
    for (spelling, value) in [
        ("1_000", 1000),
        ("2#10_10", 10),
        ("8#17", 15),
        ("16#A_F", 175),
    ] {
        assert_token(spelling, Int { value, typed: None });
    }
    for (spelling, value, ty) in [
        ("INT#-32_768", -32768, ScalarType::Int),
        ("USINT#255", 255, ScalarType::Usint),
        ("WORD#16#FF00", 65280, ScalarType::Word),
    ] {
        assert_token(
            spelling,
            Int {
                value,
                typed: Some(ty),
            },
        );
    }
    for (spelling, value, typed) in [
        ("1e3", 1000.0, None),
        ("1.25E-1", 0.125, None),
        ("LREAL#-2.5e+2", -250.0, Some(ScalarType::Lreal)),
    ] {
        assert_token(spelling, Float { value, typed });
    }
    assert_token("BOOL#1", Bool(true));
    assert_token("bool#false", Bool(false));
    assert_token("TIME#1s500ms", TimeUs(1_500_000));
    assert_token("t#-1.5ms", TimeUs(-1500));
    assert_token(
        "STRING#'ação$$$'$N$r$T$P$C3$A9'",
        String("ação$'\n\r\t\x0cé".to_owned()),
    );
    for (spelling, address) in [("%ix0.1", "%IX0.1"), ("%QW64", "%QW64"), ("%ML42", "%ML42")] {
        assert_token(spelling, DirectAddress(address.to_owned()));
    }
    let pragma = "{attribute 'fixture'}";
    assert_token(pragma, VendorPragma(pragma.to_owned()));
}

#[test]
fn comment_dialects_preserve_text_and_utf8_offsets() {
    let source = "(* café (* nested *) tail *)\r\n\r\nOil := T#1s; // Γ\r\n";
    let result = lex(source);
    assert_eq!(result.eol_style, EolStyle::Crlf);
    assert_eq!(result.comments.len(), 2);
    assert!(result.comments[0].text.contains("café (* nested *) tail"));
    let token = &result.tokens[0];
    assert_eq!(token.start_line, 3);
    assert_eq!(token.kind, TokenKind::Ident("Oil".to_owned()));
    assert_eq!(
        &source[token.span.start as usize..token.span.end as usize],
        "Oil"
    );
    for (dialect, line_count, cblock_count, nested) in [
        (ED3, 1, 1, true),
        (StCommentDialect::RuSTy, 1, 1, true),
        (StCommentDialect::StrictEd2, 0, 0, false),
        (StCommentDialect::ClassicPlc, 1, 0, false),
    ] {
        let line = lex_st("// comment", dialect, BOARD).unwrap();
        let block = lex_st("/* comment */", dialect, BOARD).unwrap();
        let paren = lex_st("(* a (* b *) c *)", dialect, BOARD).unwrap();
        assert_eq!(line.comments.len(), line_count, "{dialect:?}");
        assert_eq!(block.comments.len(), cblock_count, "{dialect:?}");
        assert_eq!(paren.comments[0].text.contains("c"), nested, "{dialect:?}");
    }
}

#[test]
fn malformed_literals_report_a_nonempty_primary_span() {
    use ErrorCode::{ErrCommentField, ErrTomlSyntax, ErrTypeMismatch};
    for (source, expected) in [
        ("(* open comment", ErrCommentField),
        ("'open string", ErrTomlSyntax),
        ("'$Q'", ErrTomlSyntax),
        ("'$0Z'", ErrTomlSyntax),
        ("2#102", ErrTomlSyntax),
        ("16#", ErrTomlSyntax),
        ("1e+", ErrTomlSyntax),
        ("1_", ErrTomlSyntax),
        ("1e9999", ErrTomlSyntax),
        ("BOOL#2", ErrTomlSyntax),
        ("SINT#128", ErrTypeMismatch),
        ("T#1fortnight", ErrTomlSyntax),
        ("%IX0.", ErrTomlSyntax),
        ("%ZB0", ErrTomlSyntax),
    ] {
        let errors = lex_st(source, ED3, BOARD).expect_err(source);
        assert_eq!(errors[0].code, expected, "{source}");
        let span = errors[0].span.expect("primary byte span");
        assert!(
            span.start < span.end && span.end as usize <= source.len(),
            "{source}"
        );
    }
}

#[test]
fn report_coverage_boundaries_without_freezing_them() {
    for source in [
        "\u{feff}PROGRAM",
        "óleo_β",
        "1__2",
        "16#_FF_",
        "10#42",
        "1.",
        ".5",
        "%I0.0",
        "%I*",
        "VAR_EXTERNAL",
        "VAR_ACCESS",
        "CLASS",
        "CONFIGURATION",
        "RESOURCE",
        "TASK",
        "\"wide\"",
        "DATE#2026-01-02",
        "TOD#12:34:56",
        "DT#2026-01-02-12:34:56",
        "LTIME#1s",
        "USTRING#'ação'",
        "'$FF'",
    ] {
        match lex_st(source, ED3, BOARD) {
            Ok(output) => {
                let kinds: Vec<_> = output.tokens.iter().map(|token| &token.kind).collect();
                println!("{source:?} -> {kinds:?}");
            }
            Err(errors) => println!("{source:?} -> {}: {}", errors[0].code, errors[0].message),
        }
    }
}
