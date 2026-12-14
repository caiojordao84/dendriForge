#!/usr/bin/env python3
"""Validate the lexical inventory on CPython and optionally compare MicroPython."""

import argparse
import keyword
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import tokenize
import warnings


MICROPYTHON_VERSION = "1.29.0"
SOFT_KEYWORDS = ("match", "case", "type", "_")
OPS_REQUIRED = (
    "+", "-", "*", "**", "/", "//", "%", "@",
    "<<", ">>", "&", "|", "^", "~", ":=",
    "<", ">", "<=", ">=", "==", "!=",
    "(", ")", "[", "]", "{", "}", ",", ":", ".", ";", "=", "->",
    "+=", "-=", "*=", "/=", "//=", "%=", "@=", "&=", "|=", "^=", ">>=", "<<=", "**=",
    "...",
)
STRING_PREFIXES = (
    "r", "R", "u", "U", "b", "B", "br", "rb", "BR", "RB",
    "f", "F", "fr", "rf", "FR", "RF", "t", "tr", "rt",
)


def compile_strict(source: bytes, filename: str) -> None:
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        compile(source, filename, "exec")


def check_controls(root: Path) -> tuple[int, int]:
    lex_files = sorted((root / "lexical").glob("lex-*.py"))
    neg_files = sorted((root / "negative").glob("neg-*.py"))
    assert lex_files and neg_files

    for src in lex_files:
        compile_strict(src.read_bytes(), str(src))
        print(f"LEXICAL {src.name} OK")

    # Verify exact raw file/encoding bytes on lex-01-file-indent-eol.py.
    ws_bytes = (root / "lexical" / "lex-01-file-indent-eol.py").read_bytes()
    assert ws_bytes.startswith(b"\xef\xbb\xbf"), "Missing UTF-8 BOM"
    assert b"# -*- coding: utf-8 -*-" in ws_bytes, "Missing coding cookie"
    assert b"\r\n" in ws_bytes, "Missing CRLF line endings"
    assert b"\x0c" in ws_bytes, "Missing form feed whitespace"
    assert b"\\\r\n" in ws_bytes, "Missing backslash line continuation"
    assert not ws_bytes.endswith((b"\n", b"\r")), "Must end without trailing newline"

    expected_exceptions = {
        "neg-01-inconsistent-dedent.py": IndentationError,
        "neg-02-mixed-tabs-spaces.py": TabError,
    }
    for src in neg_files:
        rejected_cls: type[BaseException] | None = None
        try:
            compile_strict(src.read_bytes(), str(src))
        except SyntaxError as exc:
            rejected_cls = type(exc)
        assert rejected_cls is not None, f"{src.name} unexpectedly compiled!"
        expected = expected_exceptions.get(src.name)
        if expected is not None:
            assert issubclass(rejected_cls, expected), (src.name, rejected_cls, expected)
        print(f"NEGATIVE {src.name} rejected ({rejected_cls.__name__}) OK")

    return len(lex_files), len(neg_files)


def audit_lexical_coverage(root: Path) -> None:
    names: set[str] = set()
    ops: set[str] = set()
    token_types: set[int] = set()
    num_tokens: list[str] = []
    raw_texts: list[str] = []

    for src in sorted((root / "lexical").glob("lex-*.py")):
        raw_texts.append(src.read_text(encoding="utf-8"))
        with tokenize.open(src) as fh:
            for tok in tokenize.generate_tokens(fh.readline):
                token_types.add(tok.type)
                if tok.type == tokenize.NAME:
                    names.add(tok.string)
                elif tok.type == tokenize.OP:
                    ops.add(tok.string)
                elif tok.type == tokenize.NUMBER:
                    num_tokens.append(tok.string)

    missing_kw = [kw for kw in keyword.kwlist if kw not in names]
    assert not missing_kw, f"Missing keywords: {missing_kw}"

    missing_soft = [sw for sw in SOFT_KEYWORDS if sw not in names]
    assert not missing_soft, f"Missing soft keywords: {missing_soft}"

    missing_ops = [op for op in OPS_REQUIRED if op not in ops]
    assert not missing_ops, f"Missing OP tokens: {missing_ops}"

    for tok_kind, label in (
        (tokenize.INDENT, "INDENT"),
        (tokenize.DEDENT, "DEDENT"),
        (tokenize.NEWLINE, "NEWLINE"),
        (tokenize.COMMENT, "COMMENT"),
        (tokenize.FSTRING_START, "FSTRING_START"),
        (tokenize.TSTRING_START, "TSTRING_START"),
    ):
        assert tok_kind in token_types, f"Missing token kind {label}"

    num_joined = " ".join(num_tokens)
    for label, pat in (
        ("binary 0b/0B", r"\b0[bB][01_]+\b"),
        ("octal 0o/0O", r"\b0[oO][0-7_]+\b"),
        ("hex 0x/0X", r"\b0[xX][0-9a-fA-F_]+\b"),
        ("leading dot float", r"(?<!\w)\.[0-9_]+\b"),
        ("trailing dot float", r"\b[0-9_]+\.(?![0-9])"),
        ("float exponent", r"\b[0-9_]+(?:\.[0-9_]*)?[eE][+-]?[0-9_]+"),
        ("complex j/J", r"[jJ]\b"),
    ):
        assert re.search(pat, num_joined), f"Missing numeric pattern: {label}"

    max_int = max(
        int(n.replace("_", ""), 0)
        for n in num_tokens
        if not any(ch in n for ch in ".jJeE") or n.lower().startswith("0x")
    )
    assert max_int > (1 << 128), "Missing >128-bit integer probe"

    combined_raw = "\n".join(raw_texts)
    for prefix in STRING_PREFIXES:
        assert re.search(rf"\b{prefix}(?:\"\"\"|'''|\"|')", combined_raw), (
            f"Missing string prefix {prefix!r}"
        )

    assert any(not n.isascii() for n in names), "Missing UTF-8 Unicode identifiers"
    assert any(n.startswith("_") and not n.startswith("__") and n != "_" for n in names)
    assert any(n.startswith("__") and not n.endswith("__") for n in names)
    assert any(n.startswith("__") and n.endswith("__") for n in names)


def check_mpy_cross(root: Path, compiler: str) -> None:
    version = subprocess.check_output([compiler, "--version"], text=True, timeout=30).strip()
    if f"v{MICROPYTHON_VERSION}" not in version.split():
        raise SystemExit(f"Expected mpy-cross {MICROPYTHON_VERSION}, got {version}")

    # MicroPython 1.29.0 differs from CPython 3.14 on these controls.
    lexical_rejections = {
        "lex-03-operators-delimiters.py": "SyntaxError",  # Dictionary unpacking.
        "lex-05-strings-bytes-fstrings.py": "SyntaxError",  # Uppercase raw prefix.
        "lex-07-dialect-boundaries.py": "NotImplementedError",  # Named Unicode escape.
    }
    negative_acceptances = {"neg-05-invalid-int-separators.py"}
    with TemporaryDirectory(prefix="dendri-mpy-cross-") as directory:
        output = Path(directory) / "fixture.mpy"
        groups = (
            (sorted(root.glob("MPY-*/**/*.py")), set(), {}),
            (sorted(root.glob("lexical/lex-*.py")), set(lexical_rejections), lexical_rejections),
            (sorted(root.glob("negative/neg-*.py")),
             {path.name for path in root.glob("negative/neg-*.py")} - negative_acceptances, {}),
        )
        for sources, rejections, diagnostics in groups:
            for source in sources:
                result = subprocess.run([compiler, "-o", output, source], capture_output=True,
                                        text=True, timeout=30)
                expected_rejection = source.name in rejections
                assert result.returncode == int(expected_rejection), (source, result.stderr)
                if expected_rejection:
                    accepted_errors = ("SyntaxError", "IndentationError")
                    expected_error = diagnostics.get(source.name)
                    if expected_error is not None:
                        accepted_errors = (expected_error,)
                    assert any(error in result.stderr for error in accepted_errors), result.stderr
        print(f"mpy-cross {MICROPYTHON_VERSION} OK (functional scripts and dialect boundaries)")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mpy-cross", help=f"Path to the MicroPython {MICROPYTHON_VERSION} cross-compiler")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    lex_n, neg_n = check_controls(root)
    audit_lexical_coverage(root)
    print(f"CPython lexical inventory OK ({lex_n} accepted, {neg_n} rejected)")
    if args.mpy_cross:
        check_mpy_cross(root, args.mpy_cross)


if __name__ == "__main__":
    main()
