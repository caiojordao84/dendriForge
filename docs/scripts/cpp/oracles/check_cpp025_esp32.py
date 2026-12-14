#!/usr/bin/env python3
"""Compile the CPP-025 camera firmware for ESP32 Wrover."""

from pathlib import Path
from tempfile import TemporaryDirectory

from check_uno import ORACLES, build_sketch


def main() -> None:
    case = ORACLES.parent / "CPP-025"
    source = case / "esp32/cpp-025-esp32-camera.cpp"
    modules = tuple(case / "core" / name for name in (
        "protocol.cpp", "protocol.h", "vision.cpp", "vision.h"
    ))
    with TemporaryDirectory(prefix="dendri-cpp-025-esp32-") as directory:
        elf = build_sketch(source, Path(directory), None,
                           board="esp32:esp32:esp32wrover", modules=modules)
        assert elf.is_file(), elf
    print("CPP-025 ESP32 Wrover compilado")


if __name__ == "__main__":
    main()
