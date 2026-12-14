#!/usr/bin/env python3
"""Validate positive lexical controls, negative rejection fixtures, and N4659 C++17 coverage."""

import os
from pathlib import Path
import re
import subprocess


KEYWORDS_USABLE = (
    "alignas", "alignof", "asm", "auto", "bool", "break", "case", "catch", "char",
    "char16_t", "char32_t", "class", "const", "constexpr", "const_cast", "continue",
    "decltype", "default", "delete", "do", "double", "dynamic_cast", "else", "enum",
    "explicit", "extern", "false", "float", "for", "friend", "goto", "if", "inline",
    "int", "long", "mutable", "namespace", "new", "noexcept", "nullptr", "operator",
    "private", "protected", "public", "reinterpret_cast", "return", "short",
    "signed", "sizeof", "static", "static_assert", "static_cast", "struct", "switch",
    "template", "this", "thread_local", "throw", "true", "try", "typedef", "typeid",
    "typename", "union", "unsigned", "using", "virtual", "void", "volatile",
    "wchar_t", "while",
)
KEYWORDS_RESERVED_UNUSED = ("export", "register")
ALT_TOKENS = (
    "and", "and_eq", "bitand", "bitor", "compl", "not", "not_eq", "or", "or_eq",
    "xor", "xor_eq",
)
DIGRAPHS = ("<%", "%>", "<:", ":>", "%:", "%:%:")
DIRECTIVES = (
    "include", "define", "undef", "line", "error", "pragma", "if", "ifdef",
    "ifndef", "elif", "else", "endif",
)


def strip_comments_and_strings(text: str) -> str:
    pattern = re.compile(
        r'R"([^( \t\r\n\\)]{0,16})\(.*?\)\1"'
        r'|"(?:\\.|[^"\\])*"'
        r"|'(?:\\.|[^'\\])*'"
        r"|//[^\n]*"
        r"|/\*.*?\*/",
        re.S,
    )
    return pattern.sub(" ", text)


def check_compiler_fixtures(compiler: str, root: Path) -> tuple[int, int]:
    lex_files = sorted((root / "lexical").glob("lex-*.cpp"))
    neg_files = sorted((root / "negative").glob("neg-*.cpp"))
    assert lex_files and neg_files

    base_flags = ["-std=c++17", "-pedantic-errors", "-fsyntax-only"]

    for src in lex_files:
        result = subprocess.run([compiler, *base_flags, str(src)], capture_output=True, text=True, check=False)
        assert result.returncode == 0, f"{src.name} failed:\n{result.stderr}"
        print(f"LEXICAL {src.name} OK")

    # Verify exact raw byte edge cases on lex-01-file-whitespace.cpp.
    ws_bytes = (root / "lexical" / "lex-01-file-whitespace.cpp").read_bytes()
    assert ws_bytes.startswith(b"\xef\xbb\xbf"), "Missing UTF-8 BOM"
    assert b"\r\n" in ws_bytes, "Missing CRLF"
    assert b"\x0b" in ws_bytes and b"\x0c" in ws_bytes, "Missing vertical tab / form feed"
    assert b"\\\r\n" in ws_bytes, "Missing comment line splice"
    assert not ws_bytes.endswith((b"\n", b"\r")), "Must end without trailing newline"

    for src in neg_files:
        result = subprocess.run([compiler, *base_flags, str(src)], capture_output=True, text=True, check=False)
        assert result.returncode != 0, f"{src.name} unexpectedly compiled!"
        print(f"NEGATIVE {src.name} rejected OK")

    return len(lex_files), len(neg_files)


def audit_n4659_coverage(root: Path) -> None:
    valid_sources = sorted(
        p for p in root.rglob("*")
        if p.suffix in (".cpp", ".hpp", ".h", ".ino")
        and "oracles" not in p.parts
        and "negative" not in p.parts
    )
    neg_sources = sorted((root / "negative").glob("neg-*.cpp"))

    valid_raw = "\n".join(p.read_text(encoding="utf-8", errors="replace") for p in valid_sources)
    valid_code = "\n".join(
        strip_comments_and_strings(p.read_text(encoding="utf-8", errors="replace"))
        for p in valid_sources
    )
    all_raw = valid_raw + "\n" + "\n".join(
        p.read_text(encoding="utf-8", errors="replace") for p in neg_sources
    )

    missing_kw = [kw for kw in KEYWORDS_USABLE if not re.search(rf"\b{kw}\b", valid_code)]
    assert not missing_kw, f"Missing usable C++17 keywords: {missing_kw}"

    missing_unused = [kw for kw in KEYWORDS_RESERVED_UNUSED if not re.search(rf"\b{kw}\b", all_raw)]
    assert not missing_unused, f"Missing reserved unused C++17 keywords: {missing_unused}"

    missing_alt = [kw for kw in ALT_TOKENS if not re.search(rf"\b{kw}\b", valid_code)]
    assert not missing_alt, f"Missing alternative tokens: {missing_alt}"

    for dg in DIGRAPHS:
        assert dg in valid_code, f"Missing digraph: {dg}"

    for op in ("...", ".*", "->*", "<::", ">>", "##"):
        assert op in valid_code, f"Missing special operator/punctuator: {op}"

    for directive in DIRECTIVES:
        assert re.search(rf"^\s*#\s*{directive}\b", valid_raw, re.M), f"Missing #{directive}"
    assert "_Pragma" in valid_raw and "__has_include" in valid_raw
    assert re.search(r"^\s*#\s*$", valid_raw, re.M), "Missing null # directive"

    checks = (
        ("binary int", r"\b0[bB][01']+"),
        ("octal int", r"\b0[0-7']+\b"),
        ("hex int", r"\b0[xX][0-9a-fA-F']+"),
        ("int separator", r"\b\d+'\d+"),
        ("lu/LU suffix", r"\b[0-9A-Fa-fxX]+(?:lu|LU)\b"),
        ("llu/LLU suffix", r"\b[0-9A-Fa-fxX']+(?:llu|LLU)\b"),
        ("leading dot float", r"(?<!\w)\.\d+[fFlL]?\b"),
        ("trailing dot float", r"\b\d+\.[fFlL]\b"),
        ("hex float", r"\b0[xX][0-9a-fA-F'.]*[pP][+-]?\d+[fFlL]?\b"),
        ("float separator", r"\b\d+[eE][+-]?\d+'\d+"),
        ("wide string L\"", r'\bL"'),
        ("u8 string", r'\bu8"'),
        ("u string", r'\bu"'),
        ("U string", r'\bU"'),
        ("raw string R\"", r'\bR"[^(]*\('),
        ("raw UDL", r'operator""\s*_[A-Za-z0-9_]+\s*\(\s*const char\*\s*[A-Za-z0-9_]*\s*\)'),
        ("template UDL", r'template\s*<\s*char\s*\.\.\.\s*[A-Za-z0-9_]+\s*>'),
    )
    for label, pat in checks:
        assert re.search(pat, valid_raw), f"Missing lexical construct: {label}"


def main() -> None:
    oracles = Path(__file__).resolve().parent
    root = oracles.parent
    compiler = os.environ.get("CXX", "g++")
    lex_n, neg_n = check_compiler_fixtures(compiler, root)
    audit_n4659_coverage(root)
    print(f"C++17 lexical suite OK ({lex_n} valid, {neg_n} negative, 100% N4659 coverage)")


if __name__ == "__main__":
    main()
