#!/usr/bin/env python3
"""Compile the CPP-026 ESPHome irrigation and telemetry firmware for ESP32."""

from pathlib import Path
from tempfile import TemporaryDirectory

from check_uno import ORACLES, build_sketch


def main() -> None:
    case_dir = ORACLES.parent / "CPP-026"
    source = case_dir / "cpp-026-esp32-esphome-irrigation.cpp"
    comp_dir = case_dir / "components"
    modules = tuple(
        comp_dir / file
        for file in (
            "env_sensor_lib.hpp",
            "esphome_adapter.hpp",
            "irrigation_component.hpp",
            "irrigation_component.cpp",
        )
    )
    with TemporaryDirectory(prefix="dendri-cpp-026-esp32-") as directory:
        elf = build_sketch(
            source,
            Path(directory),
            None,
            board="esp32:esp32:esp32",
            modules=modules,
        )
        assert elf.is_file(), elf
    print("CPP-026 ESP32 compilado")


if __name__ == "__main__":
    main()
