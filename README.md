# dendriForge v2

**A deterministic, 100% pure-Rust embedded & industrial automation simulation platform and desktop workstation OS unifying MCUs, PLCs, six textual/visual languages, SPICE-class electrical co-simulation, multi-domain physics, HMI/SCADA dashboards, and validated AI assistance under ASL (Abstract Syntax Language).**

ASL is the typed representation used by the project format, static validator and simulator. The six frontends cover subsets of C++ (Arduino), IEC Structured Text, Ladder Diagram, GRAFCET/SFC, MicroPython and Rust (Dendri HAL).

---

## Quickstart (Hands-On Workstation & CLI)

Toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (`rustc 1.100.0` with `rustfmt` and `clippy`).

```bash
# Launch the native egui/eframe workstation OS shell (Floating & Tiling, Dark/Light/System themes)
cargo run --release -p dendri-editor

# Run headless SPICE-coupled simulations on the 4 hash-locked starter templates
cargo run -q -p dendri-cli -- sim assets/templates/uno-button-led.toml --spice --duration-ms 50
cargo run -q -p dendri-cli -- sim assets/templates/uno-plc-cell.toml --spice --duration-ms 50
cargo run -q -p dendri-cli -- sim assets/templates/esp32-micropython-blink.toml --spice --duration-ms 50
cargo run -q -p dendri-cli -- sim assets/templates/pico-rust-adc-pwm.toml --spice --duration-ms 50
```

On first launch, **Uno button LED** opens with the circuit wired. In Simulation, select **Play** and click the pushbutton on the bench to light the D13 LED. Click it again to release the button.

### Compatibility

`dendri translate --help` and `dendri roundtrip --help` list the six language values. `--board` sets the profile used for both parsing and emission. When omitted, the source language selects Uno for C++, the open PLC for ST, Ladder and SFC, or ESP32 for MicroPython and Rust.

`roundtrip` checks the same-language ASL and comment contract. Translation depends on whether the target frontend can represent each construct. Ladder and SFC accept conservative lifts, and their projections to text have frontend-specific limits. Same-language export preserves supported `Foreign` nodes. For cross-language export, `--allow-foreign` emits explicit markers where translation is unavailable. See the [language feature matrix](docs/lbc/feature-matrix.md).

Projects declare `asl_version = "0.0.1"` and list capabilities such as `asl-core@1` and `asl-oop@1` in `requires`. The loader checks the ASL version on open, and the validator checks the version and capabilities before execution. See the [version and migration policy](docs/architecture/01-asl-ir-and-project-schema.md#64-project-version-acceptance-and-migration).

---

## Normative Architecture Specifications (`docs/architecture/` & `docs/ui/`)

All design decisions, formal schemas, contracts, and phased gates live in authoritative specifications (RFC 2119 baseline, Rev 2):

| Document | Scope |
|---|---|
| [`00-overview-and-adrs.md`](docs/architecture/00-overview-and-adrs.md) | Product vision, Guiding Principles (`P1–P6`), 7 Engineering Invariants, ADR-001..ADR-030 |
| [`01-asl-ir-and-project-schema.md`](docs/architecture/01-asl-ir-and-project-schema.md) | ASL type system, `M = 10⁹` numeric contract, OBs/POUs (`Network`/`Chart`), `asl-oop@1`, modules/packs/`Foreign`, verbatim comments, Pratt expressions & 45 frozen diagnostic codes |
| [`02-simulation-and-electrical-engine.md`](docs/architecture/02-simulation-and-electrical-engine.md) | Cycle-based microsecond kernel, SPICE-class event + transient MNA solver, physical-topology bus fabric & pluggable physics |
| [`03-asset-and-profile-contract.md`](docs/architecture/03-asset-and-profile-contract.md) | 48×48 px grid, 8 px semantic `<g id="df-pins">`, original IEC 60617-style dual-view SVGs, provenance, sanitization & `dendri asset-check` |
| [`04-frontends-visual-and-sync.md`](docs/architecture/04-frontends-visual-and-sync.md) | Pure-Rust frontend core (zero C FFI), Language Binding Contracts (LBCs), structural Ladder/GRAFCET, `dendri-sync` & Horizon Appendix |
| [`05-ide-and-roadmap.md`](docs/architecture/05-ide-and-roadmap.md) | `egui`/`eframe` desktop IDE, 12-Gate CI suite, DoD templates, Deferral Ledger (`docs/deferrals.toml`) & Phases 0–9 |
| [`docs/ui/DESIGN.md`](docs/ui/DESIGN.md) | Workstation OS shell (`dendri-wm`), A11Y Slate themes, AccessKit, keymap, `Files`, and app layout contracts |

---

## Workspace Architecture (Current Milestone: `wave-3-exit` — 27 Crates)

The active milestone is tracked in [`docs/milestone.toml`](docs/milestone.toml) (`wave-3-exit`) and all deliberate deferrals live in [`docs/deferrals.toml`](docs/deferrals.toml) (`DEF-001` through `DEF-004` and `DEF-006` through `DEF-010` are **closed**; only `DEF-005` — future robotics `asl-motion` horizon at `post-wave-3` — remains open). Legacy v1 files remain quarantined in `legacy/v1/` strictly as historical references.

### Layer 0 — Foundations
- `crates/dendri-span` — UTF-8-safe byte spans (`Span`), `SourceMap`, rich `Diagnostic` formatting, and the frozen 45-variant `ErrorCode` enum.
- `crates/dendri-theme` — Pure-Rust **A11Y Slate** Dark & Light palettes (`ThemeMode::{System, Dark, Light}`), 12 semantic `df-pin-*` classes, and automated WCAG 2.1 contrast verification (`AAA >= 7:1`).
- `crates/dendri-stdlib` — Domain-split standard library (`std.iec.*` vs `std.arduino.*`, `std.plc.*`, `std.mpy.*`, `std.rust.*`) and live validated `assets/standards.toml` registry.

### Layer 1 — ASL IR, Expressions, Project Schema & Validator
- `crates/dendri-ast` — Canonical typed ASL IR (`PouBody::{Statements, Network, Chart}`, fixed-width types, `asl-oop@1` interfaces/implements/methods, `M = 10⁹` numeric `Codec` & `ChannelBand`, verbatim comments, assumptions, modules/packs/3-level `Foreign`, multi-board `Project`).
- `crates/dendri-expr` — Official 11-level Pratt expression parser & lossless canonical printer (`proptest`-verified `parse(print(e)) == e`).
- `crates/dendri-project` — Strict single-file v2 `.toml` loader (`#[serde(deny_unknown_fields)]`), canonical serializer, and atomic disk persistence (`write temp -> sync -> rename`).
- `crates/dendri-validate` — Full static typechecker, codec/band/comment/module/capability/`asl-oop@1`/OB/ISR/wiring validator with all **45 / 45 frozen `ErrorCode` variants live**.

### Layer 2 — Deterministic Multi-Board VM, Co-Simulation Kernel & SPICE-Class MNA Solver
- `crates/dendri-vm` — Cycle-accurate ASL virtual machine (`fiber_cycles`/`clock_hz` in exact 128-bit arithmetic, `libm` transcendentals, ordered `BTreeMap` state, `INDETERMINATE` policy, lexical frames, polymorphic `asl-oop@1` dispatch, IEC 61131-3 FBs `TON`/`TOF`/`TP`/`CTU`/`CTD`/`CTUD`/`R_TRIG`/`F_TRIG`/`SR`/`RS`, OBs `OB100`/`OB1`/`OB30`/`OB40`/`OB50`, load-time `Network`/`Chart` lowering, cooperative `WAIT_TIME` yield/resume, certified default codecs).
- `crates/dendri-sim-kernel` — Deterministic microsecond (`u64 time_us`) discrete-event orchestrator supporting heterogeneous multi-board co-simulation (`Cooperative` + `PlcScan`), pluggable `ElectricalBackend`, `InputTimeline` replay, and decoupled `SimWorker` thread.
- `crates/dendri-circuit` — Headless pure-Rust SPICE-class MNA mixed-signal electrical solver (DC/AC/Transient, Shockley diodes/LEDs/Zeners, BJT/MOSFET/Optocoupler/IGBT/SCR/TRIAC/SSR/H-Bridge, AVR PWM `DEF-001`, analytical accuracy `< 0.1%`).
- `crates/dendri-bus` — Physical-topology virtual bus fabric (`UartBus`, `I2cBus`, `SpiBus`, `ModbusNetwork` TCP `FC1..=FC6`, `FC15`, `FC16`).
- `crates/dendri-physics` — Pluggable multi-domain physical components (`PneumaticValve52`, `DoubleActingCylinder`, `LimitSwitch`, `ThermalChamber`, `FluidTank`, `LcdCharFramebuffer` HD44780U ROM A00/A02 `DEF-007`, `OledPixelFramebuffer`).

### Layer 3 — Certified Asset & Profile Contract (`assets/`)
- `crates/dendri-assets` — Strict profile schemas, SVG normalization/sanitization, `<g id="df-pins">` 48×48 px / 8 px parser, single workspace `usvg`/`resvg` render hashing (`review.toml`), 13-rule validator (`dendri asset-check`), and live `AssetCatalog`.
- `assets/boards/` & `assets/components/` — Certified **18-asset library** (100% original dual-view `physical.svg` + IEC 60617 / ISO 1219-1 / IEC 61082 `schematic.svg`):
  - **Boards (4):** `arduino-uno-r3` (5 V), `plc-1200-open-1214` (24 V, `DEF-002` 27,648-count analog bands), `esp32-devkitc-v4` (3.3 V, 12-bit ADC / 10-bit LEDC), `raspberry-pi-pico` (3.3 V, RP2040 12-bit ADC / 16-bit PWM).
  - **Components (14):** `maker-tactile-4pin`, `cmd-pushbutton-no-start`, `cmd-pushbutton-nc-stop`, `led`, `signal-pilot-lamp`, `potentiometer`, `sensor-pressure-4-20ma`, `resistor`, `pneu-valve-5-2`, `pneu-cylinder-da`, `sensor-limit-switch`, `lcd-16x2`, `oled-128x64`, `i2c-eeprom-24c32`.
- `assets/templates/` — Hash-locked starter projects (`uno-button-led.toml`, `uno-plc-cell.toml`, `esp32-micropython-blink.toml`, `pico-rust-adc-pwm.toml`).
- `assets/packs/` — Hash-locked `F1` packs (`arduino-wire`, `arduino-spi`, `arduino-servo`, `plc-modbus-tcp`) pinned in `assets/packs/checksums.toml`.

### Layer 4 — Rosetta Stone Waves 1–3 Pure-Rust Frontends, LBCs & Sync
- `crates/dendri-frontend-core` — Shared zero-C-FFI frontend engine, `C1–C5` comment conservation, `ReducedRationalPlan` numeric emitter (never emitting `M = 10⁹`), 3-level `Foreign`, `LOSSLESS_ASL` harness, and `FeatureMatrixCollector`.
- `crates/dendri-lang-cpp` — Arduino C++ subset frontend ([`docs/lbc/cpp.md`](docs/lbc/cpp.md)).
- `crates/dendri-lang-st` — IEC 61131-3 Structured Text + `asl-oop@1` + 4 comment dialects ([`docs/lbc/st.md`](docs/lbc/st.md)).
- `crates/dendri-lang-ladder` — Structural IEC 61131-3 Ladder (`PouBody::Network`) + conservative lifting ([`docs/lbc/ladder.md`](docs/lbc/ladder.md)).
- `crates/dendri-lang-sfc` — Structural IEC 60848 GRAFCET/SFC (`PouBody::Chart`) ([`docs/lbc/sfc.md`](docs/lbc/sfc.md)).
- `crates/dendri-lang-micropython` — Wave 2 MicroPython (`machine.Pin`/`ADC`/`PWM`, `read_u16`/`duty_u16`, `asl-oop@1` Protocols/classes) ([`docs/lbc/micropython.md`](docs/lbc/micropython.md)).
- `crates/dendri-lang-rust` — Wave 3 Rust HAL (Edition 2024, `#![forbid(unsafe_code)]`, `dendri_hal::prelude::*`, `asl-oop@1` traits/impls) ([`docs/lbc/rust.md`](docs/lbc/rust.md)).
- `crates/dendri-sync` — Non-destructive revisioned `BoardDoc`, dirty-buffer preservation, unified Undo/Redo, and Wave 1 + Wave 2/3 Golden Equivalence suites (6-language parity + 4-board heterogeneous co-simulation).
- [`docs/lbc/feature-matrix.md`](docs/lbc/feature-matrix.md) — Auto-generated, drift-checked 6-language feature matrix.

### Layer 5 — Workstation OS Shell, Apps, Differential Gate & CLI
- `crates/dendri-wm` — Pure-Rust, zero-`egui` window manager owning Floating (snap zones, pin-on-top) + Tiling dwindle (interactive split dividers, drag-to-dock/swap, flip, monocle) across workspaces `1..=9` (`I1–I6` proptests + fuzz).
- `crates/dendri-canvas` — 48×48 px CAD scene graph, unified transform matrix $\mathbf{M}$, batched orthogonal wire routing, and cached `usvg` layers.
- `crates/dendri-files` — Headless project manager (`DEF-010`: path confinement, bundle-aware ops, hash-locked templates, rolling backups, portable `.dendri-trash/`, off-thread badges).
- `crates/dendri-editor` — Pure-Rust `egui`/`eframe` desktop workstation shell hosting **9 integrated apps** with zero raw color literals outside `theme.rs` and full AccessKit support:
  1. **Simulation** (Physical + IEC Schematic canvas, live actuators/probes, Oscilloscope & Logic Analyzer dock, scene outline)
  2. **CodeStudio** (`C++`, `IEC ST`, `MicroPython`, `Rust`, `ASL` editable tabs + derived Ladder/GRAFCET projections, I/O Tag Table, Comments, Assumptions, `Foreign`, Packs)
  3. **Console** (live Serial monitor + diagnostics log)
  4. **LadderPLC** (visual grid editor over `PouBody::Network` with live rail & `.ET`/`.CV` overlay)
  5. **GRAFCET** (visual node-graph editor over `PouBody::Chart` with live active tokens & `<Step>.T`)
  6. **Files** (project browser, templates, import/export `.cpp`/`.st`/`.py`/`.rs`, trash & restore)
  7. **Settings** (Appearance, Desktop/Windows, Shortcuts, Startup/Workspace, System/Assets persisted to `workspace.toml`)
  8. **HMI** (Unified HMI/SCADA/IoT Builder & Runtime: Gauge, Numeric Display, Pilot Lamp, Momentary/Toggle Button, Setpoint Slider, Live Trend Chart, Alarm List with `Ack`)
  9. **Copilot** (Provider-agnostic BYOK AI assistant — OpenAI, Anthropic, Gemini, Ollama, Local Offline — with mandatory `dendri-validate` pre-apply gate and strict `ml_restricted = true` exclusion)
- `crates/dendri-diff` — Real-Toolchain Differential Gate (`ADR-004`, CI Gate 10) executing emitted code on host `g++` (Arduino shim), **RuSTy** `plc` (LLVM native ST/Ladder/SFC), host `python3`/`micropython`, host **`rustc --edition 2024 -D warnings`**, plus nightly `arduino-cli` and `avr-gcc`/`simavr` (`21/21` PR-gate scenarios bit-identical to `dendri-vm`).
- `crates/dendri-cli` (`dendri`) — `asset-check`, `asset-approve`, `packs-check`, `bench-spice`, `diff-check`, `translate`, `roundtrip`, `validate`, `sim`, `ledger-check`, `provenance-check`, `standards-check`.

---

## Twelve-Gate CI Verification Commands

```bash
# Gate 1 & 2: Formatting, strict workspace lints & single usvg check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo tree --workspace --duplicates | grep '^usvg ' && exit 1 || echo "usvg OK"

# Gate 3, 4, 7, 8, 9: Full workspace test suite (unit, proptest, 45 negative fixtures, 6-lang golden equivalence, AccessKit & color-literal guards)
cargo test --workspace

# Gate 7 (exhaustive release-mode numeric check T-NUM-1..5)
cargo test --release -p dendri-ast numeric::tests

# Gates 5, 6, 10, 12: Standards, Provenance, Assets, Packs, SPICE Benchmarks, Differential Gate & Deferral Ledger
cargo run -q -p dendri-cli -- standards-check
cargo run -q -p dendri-cli -- provenance-check
cargo run -q -p dendri-cli -- asset-check
cargo run -q -p dendri-cli -- packs-check
cargo run -q -p dendri-cli -- bench-spice
cargo run -q -p dendri-cli -- diff-check --suite pr
cargo run -q -p dendri-cli -- ledger-check

# Gate 11: Fuzz targets compile check (all 10 cargo-fuzz parser targets)
(cd fuzz && cargo check --bins)
```
