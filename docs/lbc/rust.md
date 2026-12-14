# Language Binding Contract (LBC) — Rust Dendri HAL (`dendri-lang-rust`)

**Status:** Normative (Wave 3 — Phase 9)
**Crate:** `crates/dendri-lang-rust`
**Language ID:** `rust` (`AuthoringLanguage::Rust`, `LanguageId::Rust`)
**Capabilities:** `["asl-core@1", "asl-oop@1"]`
**Edition / Safety:** Rust Edition 2024, `#![forbid(unsafe_code)]`, zero warnings under `rustc --edition 2024 -D warnings`.

---

## 1. Architecture & Non-Negotiable Invariants

1. **Zero `unsafe` & Edition 2024 Clean:** Board hardware handles and mutable globals live inside a single `pub struct Program` initialized by `Program::new() -> Self`, with organization blocks implemented as `&mut self` methods (`setup`, `loop_tick`, `#[dendri_irq(...)]`). Zero `static mut`, zero `unsafe` blocks.
2. **Zero Banned Machine Magic Comments (`ADR-020`):** Hardware bindings, types, traits, Function Blocks, and OBs reconcile strictly from idiomatic Rust syntax (`use dendri_hal::prelude::*;`, `PinOut::new(PinId::Gpio2)`, `trait`, `impl Trait for Fb`, `#[repr(i32)]`).
3. **Lossless ASL Round-Trip (`LOSSLESS_ASL`):** `parse(emit(M)) == M` structurally for every valid ASL module in the Wave 3 Rust HAL subset.
4. **Never Emits `M = 10^9` (`01` §3.3):** All cross-board ADC/PWM scaling emits exact reduced-rational integer arithmetic via `ReducedRationalPlan::emit_rust` (exact `u32`/`u64`/`i32`/`i64` intermediate widths proven overflow-free).
5. **First-Class Verbatim Comments (`ADR-027`, `C1–C5`):** Supports `//`, `///`, `//!`, and **nested** `/* ... */` / `/** ... */` / `/*! ... */` comments verbatim, passes the full `C3` hostile corpus across all `CommentEncoding` modes, and escapes Trojan-Source bidi controls with `WARN_COMMENT_BIDI`.

---

The lexer decodes ordinary strings and raw strings with up to 255 delimiter
hashes. It accepts Rust ASCII, Unicode and continuation escapes in ordinary
strings and reports invalid escapes at their source span. String slice types
`&str` and `&'static str` map to ASL string values. [Rust token reference](https://doc.rust-lang.org/reference/tokens.html)

## 2. POUs, Organization Blocks & Hardware Bindings

| Rust Dendri HAL Construct | Canonical ASL IR |
|---|---|
| `led: PinOut::new(PinId::Gpio2)` | `HardwareBinding { label: "led", pin: "GPIO2", kind: DigitalOut }` |
| `btn: PinIn::new(PinId::Gpio4, Pull::Up)` | `HardwareBinding { label: "btn", pin: "GPIO4", kind: DigitalIn, pull: PullUp }` |
| `pot: AdcPin::new(PinId::Gpio32)` | `HardwareBinding { label: "pot", pin: "GPIO32", kind: AnalogIn, codec: Some(default_adc), range: Some(...) }` |
| `pwm: PwmPin::new(PinId::Gpio18)` | `HardwareBinding { label: "pwm", pin: "GPIO18", kind: PwmOut, codec: Some(default_pwm) }` |
| `pub fn setup(&mut self)` (in `impl Program`) | `Pou { name: "OB_STARTUP", kind: PouKind::Ob { ob: ObKind::Startup } }` |
| `pub fn loop_tick(&mut self)` (in `impl Program`) | `Pou { name: "OB_MAIN", kind: PouKind::Ob { ob: ObKind::Main } }` |
| `#[dendri_irq(pin = btn, edge = falling)] pub fn on_btn(&mut self)` | `Pou { name: "on_btn", kind: PouKind::Ob { ob: ObKind::HwInt { pin_label: "btn", edge: Falling, priority: 1 } } }` |
| `pub fn compute(x: i32) -> i32` | `Pou { name: "compute", kind: PouKind::Fc { return_type: Dint } }` |

---

## 3. Hardware I/O & Numeric Contract

| Rust HAL Expression / Statement | Canonical ASL Lowering |
|---|---|
| `self.led.write(true)` / `.set_high()` / `.set_low()` | `DIGITAL_WRITE(led, ...)` |
| `self.btn.read()` | `DIGITAL_READ(btn)` |
| `self.pot.read_code()` / `.read_u16()` | `ANALOG_TO_CODE(pot, codec_id)` |
| `self.pwm.write_duty_code(val)` | `PWM_WRITE(pwm, ANALOG_TO_DUTY(CODE_TO_ANALOG(val, default_pwm_codec)))` (`WARN_DUTY_CLAMPED` on out-of-range constants) |
| `delay_ms(d)` / `delay_us(d)` | `WAIT_TIME(d)` / `WAIT_TIME_US(d)` |
| `millis()` / `micros()` | `MILLIS()` / `MICROS()` |
| `hal_println(x)` | `Serial.println(x)` |

---

## 4. Types, Control Flow & `asl-oop@1`

| Rust Construct | Canonical ASL IR |
|---|---|
| `bool`, `i8`/`i16`/`i32`/`i64`, `u8`/`u16`/`u32`/`u64`, `f32`/`f64`, `String` | `BOOL`, `SINT`..`LINT`, `USINT`..`ULINT`, `REAL`/`LREAL`, `STRING[128]` |
| `pub const LIMIT: i32 = 10;` | `DataDecl { scope: StorageScope::Const, ... }` |
| `[T; N]` | `TypeRef::Array { elem: T, len: N }` |
| `#[derive(Clone, Copy, Default)] pub struct Telemetry { ... }` | `TypeDecl::Struct` |
| `#[repr(i32)] pub enum Mode { ... }` | `TypeDecl::Enum` |
| `pub trait IActuator { ... }` (and `trait Sub: Super`) | `TypeDecl::Interface` (`asl-oop@1`) |
| `pub struct Motor` + `impl Default for Motor` + `impl IActuator for Motor` + `impl Motor` | `PouKind::Fb` + `TypeDecl::Implements` + `PouKind::Method` (`pub fn` = Public, `fn` = Private, `pub(crate) fn` = Protected; `self` ↔ `THIS`) |
| `if / else if / else`, `while`, `for i in a..b` / `a..=b`, `match`, `break`, `continue`, `return` | Canonical ASL `StmtKind` nodes |

---

## 5. Differential Verification (`dendri-diff`)

`dendri diff-check --suite rust-host` compiles every emitted Wave 3 Rust scenario with the real host **`rustc --edition 2024 -D warnings`** (`#![forbid(unsafe_code)]`) against a deterministic `dendri_hal` module, executes the compiled native binary, and verifies bit-identical GPIO, PWM, and state traces against `dendri-vm`.
