#!/usr/bin/env python3
"""Compare ST frontend boundaries, isolated exceptions, and the VAR template."""

import argparse
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory


BANK = Path(__file__).resolve().parents[1]
WORKSPACE = BANK.parents[2]
TEMPLATE = BANK / "templates"
EXCEPTIONS = BANK / "exceptions"


def program(declarations: str, body: str = "") -> str:
    return f"PROGRAM OB_MAIN\nVAR\n    {declarations}\nEND_VAR\n    {body}\nEND_PROGRAM\n"


PROBES = {
    "integers and exponents": program("n : DINT := DINT#-1_000;\n    voltage : LREAL := 1.25E+2;"),
    "typed time": program("elapsed : TIME := T#1s500ms;"),
    "unannotated base 10": program("n : DINT := 10#42;"),
    "repeated numeric separator": program("n : DINT := 1__2;"),
    "invalid binary digit": program("n : DINT := 2#102;"),
    "wide string": program('text : WSTRING := "Hello";'),
    "calendar date": program("stamp : DATE := D#2025-01-02;"),
    "local time of day": program("stamp : TOD := TOD#12:34:56;"),
    "nonzero array lower bound": program("samples : ARRAY[1..3] OF DINT;"),
    "external variable": (
        "VAR_GLOBAL\n    SharedValue : DINT;\nEND_VAR\n"
        "PROGRAM OB_MAIN\nVAR_EXTERNAL\n    SharedValue : DINT;\nEND_VAR\nEND_PROGRAM\n"
    ),
    "short direct address": "PROGRAM OB_MAIN\nVAR\n    Signal AT %I0.0 : BOOL;\nEND_VAR\nEND_PROGRAM\n",
}


def run(command):
    return subprocess.run(command, cwd=WORKSPACE, capture_output=True, text=True, timeout=15)


def require_success(result):
    if result.returncode:
        raise SystemExit(result.stderr or result.stdout)


def summarize(result, *, report_foreign=False):
    if not result.returncode:
        if report_foreign:
            return result.stdout.strip()
        return "accepted"
    lines = re.sub(r"\x1b\[[0-9;]*m", "", result.stderr or result.stdout).splitlines()
    return next((line.strip() for line in lines if line.strip()), f"exit {result.returncode}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dendri", type=Path, default=WORKSPACE / "target/debug/dendri")
    parser.add_argument("--plc", default="plc", help="Path to the RuSTy compiler")
    args = parser.parse_args()
    dendri = str(args.dendri.resolve())
    board = ["--board", "plc-1200-open-1214"]
    translate = [dendri, "translate", "--from", "st", "--to", "st", *board]

    version = run([args.plc, "--version"])
    require_success(version)
    print(f"RuSTy: {version.stdout.strip()}")
    with TemporaryDirectory(prefix="dendri-st-lexical-") as directory:
        source = Path(directory) / "probe.st"
        source.write_text(
            (TEMPLATE / "declarations.st.inc").read_text(encoding="utf-8")
            + (TEMPLATE / "body.st.inc").read_text(encoding="utf-8"),
            encoding="utf-8",
        )
        for dialect in ("iec-ed3", "rusty", "strict-ed2", "classic-plc"):
            result = run([dendri, "roundtrip", "--lang", "st", *board, "--st-dialect", dialect, str(source)])
            require_success(result)
        require_success(run([args.plc, "--check", str(source)]))
        print("Declaration/body template: four DendriForge round-trips and RuSTy check OK")

        for target, marker in (("ladder", "NETWORK"), ("sfc", "SFC_CHART")):
            result = run([dendri, "translate", "--from", "st", "--to", target, *board, str(source)])
            if result.returncode:
                status = summarize(result)
            elif any(line.lstrip().startswith(marker + " ") for line in result.stdout.splitlines()):
                status = f"structural {marker} produced"
            else:
                status = f"translation returned no structural {marker}"
            print(f"Template projection to {target}: {status}")

        for label, probe in PROBES.items():
            source.write_text(probe, encoding="utf-8")
            ours = run([*translate, str(source)])
            reference = run([args.plc, "--check", str(source)])
            print(f"{label} | dendri: {summarize(ours)} | plc: {summarize(reference)}")

    for source in sorted(EXCEPTIONS.glob("*.st")):
        ours = run([dendri, "roundtrip", "--lang", "st", *board, str(source)])
        reference = run([args.plc, "--check", str(source)])
        print(f"{source.stem} | dendri: {summarize(ours, report_foreign=True)} | plc: {summarize(reference)}")


if __name__ == "__main__":
    main()
