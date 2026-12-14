#!/usr/bin/env python3
"""Replay the ST-003 pilot without calling Ollama or changing the ST bank."""

import argparse
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

CASE = Path(__file__).resolve().parent
sys.path.insert(0, str(CASE.parents[1] / "oracles"))
from st_common import (add_common_args, compile_native, compose_or_verify, roundtrip,
                       run, stdlib_flags, translate)


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    st = compose_or_verify(CASE, ("calibration",), CASE / "st/calibration.st", args.compose)
    dendri = args.dendri.resolve()
    result = roundtrip(dendri, "st", st)
    print(result)
    if "foreign=0" not in result.split():
        raise ValueError("Expected a fully translated ST program")
    includes, lib = stdlib_flags(args)
    includes += ["-i", args.stdlib.resolve() / "include/selectors.st"]
    with TemporaryDirectory(prefix="st-003-pilot-") as tmp:
        directory = Path(tmp)
        for label, source in (("original", st.read_text(encoding="utf-8")),
                              ("regenerated", translate(dendri, "st", "st", st))):
            # RuSTy binds LIMIT through selectors.st instead of a USING directive.
            imports = "USING std.iec.math;\n"
            if not source.startswith(imports):
                raise ValueError(f"{label}: missing DendriForge math import")
            path = directory / f"{label}.st"
            path.write_text(source.removeprefix(imports), encoding="utf-8")
            exe = compile_native(args.plc, args.cc, [path], (CASE / "check.c").read_text(),
                                 directory, label, includes, lib / "libiec61131std.a")
            print(f"{label}: {run([exe]).strip()}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
