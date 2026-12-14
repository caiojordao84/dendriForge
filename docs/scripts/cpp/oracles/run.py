#!/usr/bin/env python3
"""Compile and run the MCU-agnostic cases against deterministic HAL stubs."""

import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


def main() -> None:
    directory = Path(__file__).resolve().parent
    compiler = os.environ.get("CXX", "g++")
    configurable_cases = {
        "cpp-001": (("BLINK_ACTIVE_PROFILE=1",), ("BLINK_ACTIVE_PROFILE=2",)),
        "cpp-006": (("DISPLAY_COMMON_ANODE=0",), ("DISPLAY_COMMON_ANODE=1",)),
        "cpp-010": (
            ("OLED_BACKEND_I2C=1", "OLED_BACKEND_SPI=0"),
            ("OLED_BACKEND_I2C=0", "OLED_BACKEND_SPI=1"),
        ),
        "cpp-027": (
            ("CTRL_TARGET_UNO=1",),
            ("CTRL_TARGET_ESP32=1",),
            ("CTRL_TARGET_PICO=1",),
        ),
    }
    with TemporaryDirectory(prefix="dendri-cpp-oracles-") as build_directory:
        for source in sorted(directory.glob("cpp-*.cc")):
            profiles = configurable_cases.get(source.stem, ((),))
            for profile in profiles:
                options = [f"-D{define}" for define in profile]
                executable = Path(build_directory) / f"{source.stem}.exe"
                command = [
                    compiler,
                    "-std=c++17",
                    "-pedantic-errors",
                    "-Wall",
                    "-Wextra",
                    *options,
                    str(source),
                    "-o",
                    str(executable),
                ]
                subprocess.run(command, check=True)
                subprocess.run([executable], check=True, cwd=build_directory)
                case = source.stem.upper()
                if profile:
                    case += f" (perfil {' '.join(profile)})"
                print(f"{case} OK", flush=True)


if __name__ == "__main__":
    main()
