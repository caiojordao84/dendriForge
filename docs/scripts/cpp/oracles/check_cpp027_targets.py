#!/usr/bin/env python3
"""Verify CPP-027 multi-tab Arduino sketches (Uno & ESP32), simavr trace, and #error guards."""

import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from check_uno import ORACLES, UNO, check_portable_controller


def compile_multitab(
    sketch_dir: Path, core_dir: Path, work: Path, board: str, subdir: str
) -> Path:
    dest = work / subdir / "CPP_027"
    dest.mkdir(parents=True)
    for path in sketch_dir.iterdir():
        if path.is_file():
            shutil.copyfile(path, dest / path.name)
    for path in core_dir.iterdir():
        if path.is_file():
            shutil.copyfile(path, dest / path.name)
    cmd = [
        "arduino-cli", "compile", "-b", board, "--jobs", "2",
        "--build-path", str(dest / "build"),
    ]
    if board == UNO:
        cmd.extend(["--build-property", "compiler.cpp.extra_flags=-std=gnu++17"])
    cmd.append(str(dest))
    env = dict(os.environ, ARDUINO_BUILD_CACHE_PATH=str(work / "cache"))
    subprocess.run(cmd, env=env, check=True, timeout=120)
    return dest / "build" / "CPP_027.ino.elf"


def check_preprocessor_errors(core_dir: Path, work: Path) -> None:
    probe = work / "err_probe.cpp"
    probe.write_text('#include "platform_config.h"\nint x = 0;\n', encoding="ascii")

    no_target = subprocess.run(
        ["g++", "-std=c++17", "-I", str(core_dir), "-fsyntax-only", str(probe)],
        capture_output=True, text=True, check=False,
    )
    assert no_target.returncode != 0 and "#error" in no_target.stderr, no_target.stderr

    conflict = subprocess.run(
        [
            "g++", "-std=c++17", "-DCTRL_TARGET_UNO=1", "-DCTRL_TARGET_ESP32=1",
            "-I", str(core_dir), "-fsyntax-only", str(probe),
        ],
        capture_output=True, text=True, check=False,
    )
    assert conflict.returncode != 0 and "#error" in conflict.stderr, conflict.stderr


def main() -> None:
    case_dir = ORACLES.parent / "CPP-027"
    sketch_dir = case_dir / "sketch"
    core_dir = case_dir / "core"
    prefix = (Path.home() / ".local").resolve()

    with TemporaryDirectory(prefix="dendri-cpp-027-targets-") as directory:
        work = Path(directory)
        check_preprocessor_errors(core_dir, work)

        binary = work / "simavr-trace"
        subprocess.run([
            "cc", "-std=c17", "-Wall", "-Wextra", "-Werror",
            "-I", prefix / "include", "-L", prefix / "lib",
            f"-Wl,-rpath,{prefix / 'lib'}", ORACLES / "simavr-trace.c",
            "-lsimavr", "-o", binary,
        ], check=True)

        uno_elf = compile_multitab(sketch_dir, core_dir, work, UNO, "uno")
        assert uno_elf.is_file(), uno_elf
        check_portable_controller(binary, uno_elf)

        esp32_elf = compile_multitab(
            sketch_dir, core_dir, work, "esp32:esp32:esp32", "esp32"
        )
        assert esp32_elf.is_file(), esp32_elf

    print("CPP-027 multi-aba (Uno + simavr, ESP32 e guardas #error) OK")


if __name__ == "__main__":
    main()
