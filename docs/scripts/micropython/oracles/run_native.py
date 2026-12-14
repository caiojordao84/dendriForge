#!/usr/bin/env python3
"""Stage each firmware profile for a smoke test with the MicroPython Unix port."""

import argparse
from pathlib import Path
import os
import shutil
import subprocess
from tempfile import TemporaryDirectory


ORACLES = Path(__file__).resolve().parent
ROOT = ORACLES.parent
VERSION = "v1.29.0"


def check_profile(binary: str, profile: Path, target: str) -> None:
    with TemporaryDirectory(prefix="dendri-mpy-native-") as directory:
        stage = Path(directory)
        shutil.copyfile(profile, stage / "fixture.py")
        for source in profile.parent.iterdir():
            if source.suffix == ".py" and not source.name.startswith("mpy-"):
                shutil.copyfile(source, stage / source.name)
            elif source.is_dir() and (source / "__init__.py").is_file():
                shutil.copytree(source, stage / source.name, ignore=shutil.ignore_patterns("__pycache__"))
        for source in ("mpy_shim.py", "native_smoke.py"):
            shutil.copyfile(ORACLES / source, stage / source)
        for name in ("machine", "micropython", "time"):
            (stage / f"native_{name}.py").touch()

        # Keep the interpreter's existing search path available for its standard library.
        native_path = str(stage)
        extra_path = os.environ.get("MICROPYPATH")
        if extra_path:
            native_path += os.pathsep + extra_path
        subprocess.run(
            [binary, str(stage / "native_smoke.py"), profile.parent.name, target],
            env={**os.environ, "MICROPYPATH": native_path},
            check=True,
            timeout=10,
        )
    print(f"{profile.name}{' (' + target + ')' if target else ''} OK", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--micropython", default="micropython", help="Path to the MicroPython 1.29.0 Unix executable")
    parser.add_argument("--case", action="append", help="Run only the given case ID. May be used more than once.")
    args = parser.parse_args()
    version = subprocess.check_output([args.micropython, "--version"], text=True).strip()
    if VERSION not in version.split():
        raise SystemExit(f"Expected MicroPython {VERSION}, got {version}")
    print(version, flush=True)

    profiles = sorted(ROOT.glob("MPY-*/mpy-*.py"))
    if args.case:
        selected = {name.upper() for name in args.case}
        profiles = [profile for profile in profiles if profile.parent.name in selected]
        missing = selected - {profile.parent.name for profile in profiles}
        if missing:
            raise SystemExit(f"Unknown test cases: {', '.join(sorted(missing))}")
    checks = 0
    for profile in profiles:
        if profile.parent.name == "MPY-025":
            targets = ("camera" if "camera-node" in profile.name else "pico",)
        elif profile.parent.name == "MPY-027":
            targets = ("uno", "esp32", "pico")
        else:
            targets = ("",)
        for target in targets:
            check_profile(args.micropython, profile, target)
            checks += 1
    print(f"{checks} MicroPython profile checks passed", flush=True)


if __name__ == "__main__":
    main()
