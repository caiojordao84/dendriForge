#!/usr/bin/env python3
"""Compile the CPP-021 embedded webserver firmware for ESP32."""

from pathlib import Path
from tempfile import TemporaryDirectory

from check_uno import ORACLES, build_sketch


def main() -> None:
    source = ORACLES.parent / "CPP-021" / "cpp-021-esp32-webserver.cpp"
    with TemporaryDirectory(prefix="dendri-cpp-021-esp32-") as directory:
        elf = build_sketch(source, Path(directory), None, board="esp32:esp32:esp32")
        assert elf.is_file(), elf
    print("CPP-021 ESP32 compilado")


if __name__ == "__main__":
    main()
