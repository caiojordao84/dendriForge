#!/usr/bin/env python3
"""Host deterministic oracle for MPY-010 (SSD1306 OLED over I2C and SPI Profiles)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimSPI, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-010"
CORE_SRC = CASE_DIR / "oled_core.py"
I2C_SRC = CASE_DIR / "mpy-010-oled-i2c.py"
SPI_SRC = CASE_DIR / "mpy-010-oled-spi.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    i2c_text = I2C_SRC.read_text(encoding="utf-8")
    spi_text = SPI_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(i2c_text, filename=str(I2C_SRC)), str(I2C_SRC), "exec")
        compile(ast.parse(spi_text, filename=str(SPI_SRC)), str(SPI_SRC), "exec")

    has_protocol = any(
        isinstance(n, ast.ClassDef) and n.name == "OledTransport" for n in core_tree.body
    )
    has_ellipsis = any(
        isinstance(n, ast.Constant) and n.value is Ellipsis for n in ast.walk(core_tree)
    )
    has_none = any(
        isinstance(n, ast.Constant) and n.value is None for n in ast.walk(core_tree)
    )
    assert has_protocol and has_ellipsis and has_none
    assert "bytearray(" in core_text and "memoryview(" in core_text


def check_core_framebuffer_and_none_guard() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import oled_core as oc
    finally:
        sys.path.pop(0)

    disp = oc.OledDisplay(None)
    assert disp.init(0) is False
    assert disp.set_contrast(0x40) is False
    assert disp.refresh(0) == 0
    assert disp.page_region(-1) is None
    assert disp.page_region(oc.OLED_PAGES) is None

    view0 = disp.page_region(0)
    assert isinstance(view0, memoryview) and len(view0) == oc.OLED_COLS_PER_PAGE
    disp.draw_pixel(10, 5, True)
    assert disp.dirty_page_mask == 0x01
    assert disp.framebuffer[10] == (1 << 5)
    disp.draw_pixel(10, 5, False)
    assert disp.framebuffer[10] == 0x00


def check_dual_backends_and_dirty_pages() -> None:
    import oled_core as oc

    # 1. I2C Backend Profile
    sim_i2c = SimEnvironment(start_ms=TICKS_MAX - 250)
    mod_i2c = sim_i2c.load_module(I2C_SRC, "mpy_010_i2c")
    mod_i2c.setup()
    disp_i2c = mod_i2c.get_display()
    assert disp_i2c.powered_on is True
    assert sim_i2c.i2c_config == (0, 400_000, mod_i2c.PIN_SCL, mod_i2c.PIN_SDA, {})

    # 25 init commands plus 8 pages of 7 transfers I2C writes
    assert len(sim_i2c.i2c_transfers) == 25 + 8 * 7
    init_cmds = [pkt[1] for _, addr, pkt, _ in sim_i2c.i2c_transfers[:25] if addr == 0x3C and pkt[0] == 0x00]
    assert init_cmds == [
        0xAE, 0x20, 0x00, 0x40, 0xA1, 0xC8, 0xA8, 0x3F, 0xD3, 0x00,
        0xDA, 0x12, 0xD5, 0x80, 0xD9, 0xF1, 0xDB, 0x30, 0x81, 0x7F,
        0xA4, 0xA6, 0x8D, 0x14, 0xAF,
    ]

    data_pkts = [pkt for _, addr, pkt, _ in sim_i2c.i2c_transfers if addr == 0x3C and pkt[0] == 0x40 and len(pkt) == 129]
    assert len(data_pkts) == 8

    # Modify a single pixel on page 3 -> wait 1000 ms across rollover -> only page 3 sent (7 transfers)
    sim_i2c.i2c_transfers.clear()
    disp_i2c.draw_pixel(42, 26, True)  # y=26 -> page 3, bit 2
    assert disp_i2c.dirty_page_mask == (1 << 3)
    sim_i2c.advance_ms(999)
    assert mod_i2c.loop() == 0
    sim_i2c.advance_ms(1)
    assert mod_i2c.loop() == 1
    assert len(sim_i2c.i2c_transfers) == 7
    assert [pkt[1] for _, _, pkt, _ in sim_i2c.i2c_transfers[:6]] == [0x21, 0x00, 127, 0x22, 3, 3]
    assert sim_i2c.i2c_transfers[6][2][0] == 0x40
    assert sim_i2c.i2c_transfers[6][2][1 + 42] == disp_i2c.page_region(3)[42]

    # Contrast update via I2C
    sim_i2c.i2c_transfers.clear()
    assert disp_i2c.set_contrast(0xAA) is True
    assert [pkt for _, _, pkt, _ in sim_i2c.i2c_transfers] == [bytes((0x00, 0x81)), bytes((0x00, 0xAA))]

    # 2. SPI Backend Profile
    sim_spi = SimEnvironment(start_ms=0)
    mod_spi = sim_spi.load_module(SPI_SRC, "mpy_010_spi")
    mod_spi.setup()
    disp_spi = mod_spi.get_display()
    assert disp_spi.powered_on is True
    assert sim_spi.spi_config[:6] == (0, 4_000_000, 0, 0, 8, SimSPI.MSB)

    # Identical demo framebuffer regardless of transport backend!
    disp_i2c_fresh = oc.OledDisplay()
    disp_i2c_fresh.draw_demo()
    assert bytes(disp_spi.framebuffer) == bytes(disp_i2c_fresh.framebuffer)

    assert len(sim_spi.spi_transfers) == 25 + 8 * 7
    for idx, (_t, pkt, pins) in enumerate(sim_spi.spi_transfers[:25]):
        assert pins[mod_spi.PIN_CS] == 0 and pins[mod_spi.PIN_DC] == 0 and len(pkt) == 1
    # Check page 0 data packet (after 25 init and 6 addressing commands)
    _t, pkt0, pins0 = sim_spi.spi_transfers[25 + 6]
    assert pins0[mod_spi.PIN_CS] == 0 and pins0[mod_spi.PIN_DC] == 1 and len(pkt0) == 128

    # A cleared page remains dirty until its bytes have been written.
    disp_i2c.clear_page(0)
    assert disp_i2c.dirty_page_mask == 1
    writeto = mod_i2c._i2c.writeto
    mod_i2c._i2c.writeto = lambda addr, buf: len(buf) - 1 if buf[0] == 0x40 else writeto(addr, buf)
    try:
        disp_i2c.refresh(0)
    except OSError:
        assert disp_i2c.dirty_page_mask == 1
    else:
        raise AssertionError("Short I2C write must leave the page pending")
    mod_i2c._i2c.writeto = writeto
    assert disp_i2c.refresh(0) == 1 and disp_i2c.dirty_page_mask == 0
    assert sim_i2c.i2c_transfers[-1][2] == b"\x40" + bytes(128)

    def broken_spi(_buf):
        raise OSError("SPI write failed")

    mod_spi._spi.write = broken_spi
    disp_spi.clear_page(0)
    try:
        disp_spi.refresh(0)
    except OSError:
        assert disp_spi.dirty_page_mask == 1
        assert sim_spi.get_pin(mod_spi.PIN_CS) == 1
    else:
        raise AssertionError("SPI failure must release CS")

    assert sim_i2c.sleep_calls == 0 and sim_spi.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_core_framebuffer_and_none_guard()
    check_dual_backends_and_dirty_pages()


if __name__ == "__main__":
    run()
