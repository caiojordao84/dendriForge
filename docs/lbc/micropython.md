# Language Binding Contract (LBC) — MicroPython (`dendri-lang-micropython`)

**Status:** Normative (Wave 2 — Phase 9)
**Crate:** `crates/dendri-lang-micropython`
**Language ID:** `micropython` (`AuthoringLanguage::Micropython`, `LanguageId::Micropython`)
**Capabilities:** `["asl-core@1", "asl-oop@1"]`
**Primary Targets:** `esp32-devkitc-v4` (ESP32), `raspberry-pi-pico` (RP2040); portable across `arduino-uno-r3` and `plc-1200-open-1214`.
**Runtime Reference:** MicroPython 1.29.0. [Conformance scripts](../scripts/micropython/README.md)

---

## 1. Architecture & Non-Negotiable Invariants

1. **Zero Banned Machine Magic Comments (`ADR-020`):** Hardware pins, types, POUs, and `asl-oop@1` classes reconcile purely from idiomatic MicroPython syntax (`from machine import Pin, ADC, PWM`, PEP-484 type annotations, `Protocol`, `@dataclass`, `IntEnum`).
2. **Lossless ASL Round-Trip (`LOSSLESS_ASL`):** `parse(emit(M)) == M` structurally for every valid ASL module in the Wave 2 MicroPython subset.
3. **Never Emits `M = 10^9` (`01` §3.3):** All cross-board ADC/PWM scaling emits exact reduced-rational integer arithmetic via `ReducedRationalPlan::emit_micropython` (`min(n_max2, (val * D2_red) // D1_red)` or bit-shift when `D1_red` is a power of two).
4. **First-Class Verbatim Comments (`ADR-027`, `C1–C5`):** Every `# ...` comment is preserved verbatim in `[[boards.comments]]` (zero trimming, zero Unicode normalization, LF line endings), passes the full `C3` hostile corpus across all `CommentEncoding` policies, and escapes Trojan-Source bidi controls with `WARN_COMMENT_BIDI`.
5. **Directly Executable Output:** Emitted MicroPython automatically injects `global ...` declarations for mutated module-level variables so the output executes identically on MicroPython firmware and host `python3` differential harnesses (`dendri-diff`).

---

The lexer decodes ordinary, raw, Unicode-prefixed and triple-quoted text.
F-strings accept expression fields, doubled braces, adjacent literals and
default or right-aligned decimal formatting. The binding uses ASL string values,
concatenation and integer formatting. Bytes and unsupported f-string format
specifiers produce capability diagnostics.
[MicroPython lexer](https://github.com/micropython/micropython/blob/v1.29.0/py/lexer.c) ·
[f-string differences](https://docs.micropython.org/en/v1.29.0/genrst/core_language.html#f-strings)

### Template strings

The `t`, `tr` and `rt` literals produce ASL `TEMPLATE` values. Each
interpolation captures its value once, in source order, and stores its
expression text, conversion flag and format specification. Literal segments
include decoded escapes, raw text where requested and expanded debug labels.
`+` concatenates two templates while preserving their interpolations.
The MicroPython emitter uses `string.templatelib.Template` and
`Interpolation` constructors to preserve both the current ASL expression and
its original expression text. The runtime must enable `MICROPY_PY_TSTRINGS`.
The ASL VM retains the captured fields for inspection. Python's template
property and iteration APIs require additional ASL lowering.
[MicroPython template strings](https://docs.micropython.org/en/v1.29.0/library/string.templatelib.html)

## 2. POUs, Organization Blocks & Hardware Bindings

| MicroPython Construct | Canonical ASL IR |
|---|---|
| `led = Pin(2, Pin.OUT)` | `HardwareBinding { label: "led", pin: "GPIO2" \| "GP2", kind: DigitalOut }` |
| `btn = Pin(4, Pin.IN, Pin.PULL_UP)` | `HardwareBinding { label: "btn", kind: DigitalIn, pull: PullUp }` |
| `pot = ADC(Pin(32))` | `HardwareBinding { label: "pot", kind: AnalogIn, codec: Some("mpy_adc_u16"), range: Some(0..3.3 V) }` |
| `pwm = PWM(Pin(18), freq=1000)` | `HardwareBinding { label: "pwm", kind: PwmOut, codec: Some("mpy_pwm_u16") }` |
| `def setup() -> None:` | `Pou { name: "OB_STARTUP", kind: PouKind::Ob { ob: ObKind::Startup } }` |
| `def loop() -> None:` | `Pou { name: "OB_MAIN", kind: PouKind::Ob { ob: ObKind::Main } }` |
| `btn.irq(trigger=Pin.IRQ_FALLING, handler=on_btn)` | `Pou { name: "on_btn", kind: PouKind::Ob { ob: ObKind::HwInt { pin_label: "btn", edge: Falling, priority: 1 } } }` |
| `def compute(x: int) -> int:` | `Pou { name: "compute", kind: PouKind::Fc { return_type: Dint } }` |

For integer operands, native `//` and `%` map to `DIV_FLOOR` and `MOD_FLOOR`. ASL's truncating integer division and remainder use generated integer helpers and preserve their result across all operand signs within the ASL type's range. Python raises `ZeroDivisionError` on a zero divisor. The Python runtime uses arbitrary-precision integers where supported by the port. Fixed-width overflow remains governed by the VM when executing ASL.

### Pin & Capability Validation
- Unknown pin numbers or port names emit `ERR_UNKNOWN_PORT` with exact byte span.
- Binding input-only pins (`GPIO34`, `GPIO35`, `GPIO36`, `GPIO39` on ESP32) as `Pin.OUT`, `PWM`, or with internal pull resistors emits `ERR_PIN_CAPABILITY_MISMATCH`.
- Binding the same physical port more than once emits `ERR_HARDWARE_PIN_CONFLICT`.
- Calling `time.sleep_ms(...)` or `time.sleep_us(...)` inside an `irq` handler emits `ERR_ISR_FORBIDDEN_OP`.
- Referencing an undefined `handler=` in `.irq(...)` emits `ERR_UNRESOLVED_ISR`.

---

## 3. Hardware I/O & Numeric Contract

| MicroPython Expression / Statement | Canonical ASL Lowering |
|---|---|
| `led.value(True)` / `led.on()` / `led.off()` | `DIGITAL_WRITE(led, TRUE \| FALSE)` |
| `btn.value()` | `DIGITAL_READ(btn)` |
| `pot.read_u16()` | `ANALOG_TO_CODE(pot, "mpy_adc_u16")` (`CODE<mpy_adc_u16>`, span `0..65535`) |
| `pot.read()` | `ANALOG_TO_CODE(pot, "<board_raw_adc_codec>")` (`12-bit` on ESP32/Pico) |
| `pwm.duty_u16(val)` | `PWM_WRITE(pwm, ANALOG_TO_DUTY(CODE_TO_ANALOG(val, "mpy_pwm_u16")))` (warns `WARN_DUTY_CLAMPED` if constant outside `0..=65535`) |
| `time.sleep_ms(d)` / `time.sleep_us(d)` | `WAIT_TIME(d)` / `WAIT_TIME_US(d)` |
| `time.ticks_ms()` / `time.ticks_us()` | `MILLIS()` / `MICROS()` |
| `time.ticks_diff(a, b)` | Signed difference on the default 30-bit MicroPython tick ring, lowered through ASL `TIME_DIFF` and a mask |
| `time.ticks_add(a, delta)` | Addition modulo the same tick period |
| `print(x)` | `Serial.println(x)` |

---

The normalized input and output operations retain the source API range of
0 to 65,535 when a board uses a different native ADC or PWM codec.
The hardware binding describes the selected pin and its codec.

## 4. Types, Control Flow & `asl-oop@1`

MicroPython integer inference uses `DINT` across board profiles. An explicit
`int16` annotation maps to `INT`. The generator emits the string annotation
`"int16"` to preserve that width on re-import.

| MicroPython Construct | Canonical ASL IR |
|---|---|
| `bool`, `int`, `int8/16/32/64`, `uint8/16/32/64`, `float`, `float64`, `str` | `BOOL`, `DINT`, `SINT`..`LINT`, `USINT`..`ULINT`, `REAL`, `LREAL`, `STRING[128]` |
| `LIMIT: Final[int] = 10` | `DataDecl { scope: StorageScope::Const, ... }` |
| `samples: list[int] = [0, 0, 0, 0]` | `TypeRef::Array { elem: DINT, len: 4 }` |

| `@dataclass class Telemetry:` | `TypeDecl::Struct` |
| `class Mode(IntEnum):` | `TypeDecl::Enum` |
| `class IActuator(Protocol):` | `TypeDecl::Interface` (`asl-oop@1`) |
| `class Motor(IActuator):` | `PouKind::Fb` + `TypeDecl::Implements` (`asl-oop@1`) |
| `def __init__(self): self.speed: int = 0` | FB `locals` field declarations with initializers |
| `def set_speed(self, v: int) -> None:` | `PouKind::Method { owner_fb: "Motor", access: Public, ... }` (`self` ↔ `THIS`) |
| `def _clamp(self, v: int) -> int:` | `PouKind::Method { owner_fb: "Motor", access: Private, ... }` |
| `def __helper(self, ...)` | `PouKind::Method { owner_fb: "Motor", access: Protected, ... }` |
| `if / elif / else`, `while`, `for i in range(...)`, `break`, `continue`, `return` | Canonical ASL `StmtKind` nodes (chained comparisons `a < b < c` rejected with `ERR_TOML_SYNTAX`) |

---

## 5. Three-Level `Foreign(F0)` & Derived Visual Projections

- Unsupported imports (e.g. `import utime`, `import network`), decorators, `try/except/finally` blocks, `with` blocks, and list comprehensions are preserved verbatim at fidelity `F0` (`Decl::Foreign`, `Stmt::Foreign`, `Expr::Foreign`).
- Same-language MicroPython round-trips NEVER block `Foreign(F0)`.
- Cross-language foreign constructs embedded in a board program emit four-part `ERR_FOREIGN_EXPORT_BLOCKED` unless `allow_foreign_export = true` (`--allow-foreign`), which emits a demarcated `# NOT TRANSLATED` comment block.
- Boards whose `OB_MAIN` uses `PouBody::Network` (Ladder) or `PouBody::Chart` (GRAFCET/SFC) project deterministically into readable, executable MicroPython via `dendri-lang-ladder` and `dendri-lang-sfc`.

---

## 6. Differential Verification (`dendri-diff`)

`dendri diff-check --suite micropython` emits canonical MicroPython from ASL scenarios (ESP32 digital/button I/O, Pico `read_u16`/`duty_u16`, `asl-oop@1` class/method dispatch, and `C3` hostile comments), executes the emitted program on `micropython` (or host `python3` with a deterministic `machine` + `time` shim), and asserts bit-identical I/O and state traces against `dendri-vm`.

The emitter represents the `Protocol` base with the builtin `object`.
ASL validates interface conformance before execution, and the same-language
importer restores the interface contract from the emitted class declaration.
