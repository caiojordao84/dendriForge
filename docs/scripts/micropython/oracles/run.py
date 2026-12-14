#!/usr/bin/env python3
"""Run all MicroPython host oracle scripts (mpy-*.py) against deterministic shims."""

from pathlib import Path
import subprocess
import sys


def main() -> None:
    directory = Path(__file__).resolve().parent
    oracles = sorted(directory.glob("mpy-*.py"))
    assert oracles, f"No oracle scripts found in {directory}"
    for oracle in oracles:
        subprocess.run([sys.executable, str(oracle)], check=True)
        print(f"{oracle.stem.upper()} OK", flush=True)


if __name__ == "__main__":
    main()
