# Fase 4.2 · Auditoria Cruzada Completa dos Três Bancos (`C++`, `MicroPython` e `ST`)

Medição sistemática dos **81 cenários industriais** (`CPP-001..027`, `MPY-001..027` e `ST-001..027` nas vistas `ST`, `LD` e `SFC`), além das sondas lexicais, negativas e de fronteira, sem alterar os scripts de origem nem os *crates* dos frontends. Este levantamento alimenta diretamente as correções da **Fase 4.3** antes da reexecução final da matriz na **Fase 4.4**.

## 1. Ambiente, *Toolchains* e Oráculos Nativos (Linha de Base 4.1)

| Ferramenta | Versão / Estado |
|---|---|
| Git HEAD | `2d256fe` |
| Rust (`rustc`) | `rustc 1.100.0 (0ef1bc386 2026-11-09)` |
| Cargo | `cargo 1.100.0 (3acc79c0c 2026-11-05)` |
| Host C++ (`g++`) | `g++ (GCC) 16.2.1 20261122` |
| Python 3 | `Python 3.14.10` |
| MicroPython | `não instalado` |
| RuSTy (`plc`) | `1.0.8` |
| Arduino CLI | `arduino-cli  Version: 1.5.1 Commit: 01f3d4f2ba7c2eaafb5dc710c8a1903af7762fea Date:` |

| Verificação de Linha de Base | Estado | Duração | Resumo |
|---|---|---|---|
| Oráculos C++ (`4.1a`) (`python3 docs/scripts/cpp/oracles/run.py`) | **PASS** | 4.13s | CPP-027 (perfil CTRL_TARGET_PICO=1) OK |
| Oráculos MicroPython (`4.1b`) (`python3 docs/scripts/micropython/oracles/run.py`) | **PASS** | 0.82s | MPY-027 OK |
| Oráculos ST + espelhos (`4.1c`) (`python3 docs/scripts/st/oracles/run.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd`) | **PASS** | 9.36s | ST bank: 27 case oracle(s) passed |
| Contratos `BoardVm` do banco ST (`cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts`) | **PASS** | 2.26s | test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.77s |
| CodeStudio `source-only` (`cargo +1.100.0 test --offline --locked -p dendri-editor project_code_is_editable_translatable_and_saved_before_simulation`) | **PASS** | 13.90s | test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 114 filtered out; finished in 0.66s |

## 2. Resumo Executivo e Matriz Cruzada 4×4 (12/16 Células Ativas)

Cada linha mede o total de ficheiros que completam com êxito: **Parse** → **Validação ASL** → **TOML `0.0.1`** (gravação, reabertura, idempotência e revalidação) → **Self Round-trip** → tradução cruzada com reimportação e revalidação para **C++**, **MicroPython**, **ST** e **Rust HAL**. O termómetro desmascarado distingue `PASS_NATIVE` (`F0 = 0`, sem contratos), `PASS_CONTRACT` (`F0 = 0`, por contrato de utilidade) e `PASS_WITH_F0` (execução aprovada à custa de nós `Foreign` F0). As 4 células com origem escrita à mão em **Rust HAL** ficam reservadas para a etapa `4.1d`.

| Recorte | Ficheiros | Parse | Validate | TOML 0.0.1 | Self RT | Nativos (`PASS_NATIVE`) | Contratos (`PASS_CONTRACT`) | Mascarados (`PASS_WITH_F0`) | F0 (% médio bytes) | → C++ | → MPY | → ST | → Rust HAL |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| C++ — todas as variantes (`CPP-*/*.cpp`, `.ino`) | 64 | 4/64 (6.2%) | 1/64 (1.6%) | 1/64 (1.6%) | 1/64 (1.6%) | 0/64 (0.0%) | 0/64 (0.0%) | 1/64 (1.6%) | 1.3% | 1/64 (1.6%) | 0/64 (0.0%) | 0/64 (0.0%) | 0/64 (0.0%) |
| C++ — portátil (`mcu-agnostic`) | 26 | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) | 0.0% | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) | 0/26 (0.0%) |
| C++ — placas (`arduino`, `esp32`, `sketch`) | 31 | 1/31 (3.2%) | 1/31 (3.2%) | 1/31 (3.2%) | 1/31 (3.2%) | 0/31 (0.0%) | 0/31 (0.0%) | 1/31 (3.2%) | 1.3% | 1/31 (3.2%) | 0/31 (0.0%) | 0/31 (0.0%) | 0/31 (0.0%) |
| MicroPython — todos os módulos (`MPY-*/*.py`) | 64 | 64/64 (100.0%) | 64/64 (100.0%) | 64/64 (100.0%) | 64/64 (100.0%) | 0/64 (0.0%) | 0/64 (0.0%) | 64/64 (100.0%) | 79.9% | 0/64 (0.0%) | 64/64 (100.0%) | 0/64 (0.0%) | 0/64 (0.0%) |
| MicroPython — núcleo (`module`) | 33 | 33/33 (100.0%) | 33/33 (100.0%) | 33/33 (100.0%) | 33/33 (100.0%) | 0/33 (0.0%) | 0/33 (0.0%) | 33/33 (100.0%) | 79.6% | 0/33 (0.0%) | 33/33 (100.0%) | 0/33 (0.0%) | 0/33 (0.0%) |
| MicroPython — *entry points* (`main`, `pico`) | 31 | 31/31 (100.0%) | 31/31 (100.0%) | 31/31 (100.0%) | 31/31 (100.0%) | 0/31 (0.0%) | 0/31 (0.0%) | 31/31 (100.0%) | 80.3% | 0/31 (0.0%) | 31/31 (100.0%) | 0/31 (0.0%) | 0/31 (0.0%) |
| ST — núcleo textual (`st/*.st`) | 27 | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 0/27 (0.0%) | 0/27 (0.0%) | 0.0% | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) |
| ST — espelho Ladder (`ld/*.ladder`) | 27 | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 0/27 (0.0%) | 0/27 (0.0%) | 0.0% | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) |
| ST — espelho SFC (`sfc/*.sfc`) | 27 | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 0/27 (0.0%) | 0/27 (0.0%) | 0.0% | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) | 27/27 (100.0%) |

### Cobertura agregada por cenário (`001..027`)

- **C++ (`CPP-001..027`):** parse em 3/27 cenários; `Self RT` completo em todos os ficheiros em **0/27** (1/27 com pelo menos 1 variante verde; **`PASS_NATIVE` integral em 0/27**, com F0 mascarado em 1/27).
- **MicroPython (`MPY-001..027`):** parse em 27/27 cenários; `Self RT` completo em todos os ficheiros em **27/27** (27/27 com pelo menos 1 variante verde; **`PASS_NATIVE` integral em 0/27**, com F0 mascarado em 27/27).
- **ST (`ST-001..027` ST/LD/SFC):** parse em 27/27 cenários; `Self RT` completo em todos os ficheiros em **27/27** (27/27 com pelo menos 1 variante verde; **`PASS_NATIVE` integral em 27/27**, com F0 mascarado em 0/27).

## 3. Sondas Lexicais, Negativas e de Fronteira

| Grupo de Sondas | Ficheiros | Aceites (`PASS`) | Rejeitados (`FAIL`) | Hang (`TIMEOUT`) | Observação |
|---|---:|---:|---:|---:|---|
| C++ `lexical/` | 6 | 0 | 6 | 0 | Espera-se que o lexer/parser avalie tokens lexicais C++ (ou marque falha esperada de parser) |
| C++ `negative/` | 8 | 0 | 8 | 0 | Espera-se rejeição diagnóstica pelo frontend C++ |
| MicroPython `lexical/` | 8 | 1 | 7 | 0 | Sondas do léxico MicroPython 1.29 |
| MicroPython `negative/` | 12 | 0 | 12 | 0 | Espera-se rejeição diagnóstica pelo frontend MicroPython |
| ST `ST-*/st/probe_*.st` | 17 | 5 | 12 | 0 | Sondas isoladas de dialeto e capacidade (IEC Ed.3/Ed.4) |
| ST `exceptions/` | 7 | 4 | 3 | 0 | Sondas de divergência DendriForge vs RuSTy |

## 4. Importação Modular (`dendri import-dir`) e CodeStudio (`source-only`)

- **`dendri import-dir` nos diretórios multi-ficheiro:** **27/32** importados, **27/32** validados sem erros.
- **CodeStudio (`source-only`):** `PASS` (test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 114 filtered out; finished in 0.66s).

| Banco | Diretório | `import-dir` | `dendri validate` | Detalhe |
|---|---|---|---|---|
| cpp | [cpp/CPP-018](cpp/CPP-018) | **FAIL** | BLOCKED | `error[ERR_UNRESOLVED_FUNCTION] (board `board`): unresolved function `cell_init`` |
| cpp | [cpp/CPP-025](cpp/CPP-025) | **FAIL** | BLOCKED | `error[ERR_TOML_SYNTAX] (board `board`): expected identifier in function parameter` |
| cpp | [cpp/CPP-026](cpp/CPP-026) | **FAIL** | BLOCKED | `error[ERR_TYPE_MISMATCH] (board `board`): argument 1 to `crc8_sht3x` has type `ARRAY[6] OF USINT`, expected `USINT`` |
| cpp | [cpp/CPP-027](cpp/CPP-027) | **FAIL** | BLOCKED | `error[ERR_UNDECLARED_SYMBOL] (board `board`): undeclared symbol `DEADBAND_PERMILLE`` |
| cpp | [cpp/CPP-027/sketch](cpp/CPP-027/sketch) | **FAIL** | BLOCKED | `error[ERR_UNDECLARED_SYMBOL] (board `board`): undeclared symbol `CTRL_PIN_ENABLE`` |
| micropython | [micropython/MPY-001](micropython/MPY-001) | **PASS** | PASS | `validate report | project=MPY-001 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-002](micropython/MPY-002) | **PASS** | PASS | `validate report | project=MPY-002 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-003](micropython/MPY-003) | **PASS** | PASS | `validate report | project=MPY-003 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-004](micropython/MPY-004) | **PASS** | PASS | `validate report | project=MPY-004 | boards=1 | components=0 | wires=0 | comments=1 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-005](micropython/MPY-005) | **PASS** | PASS | `validate report | project=MPY-005 | boards=1 | components=0 | wires=0 | comments=1 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-006](micropython/MPY-006) | **PASS** | PASS | `validate report | project=MPY-006 | boards=1 | components=0 | wires=0 | comments=14 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-007](micropython/MPY-007) | **PASS** | PASS | `validate report | project=MPY-007 | boards=1 | components=0 | wires=0 | comments=5 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-008](micropython/MPY-008) | **PASS** | PASS | `validate report | project=MPY-008 | boards=1 | components=0 | wires=0 | comments=12 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-009](micropython/MPY-009) | **PASS** | PASS | `validate report | project=MPY-009 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-010](micropython/MPY-010) | **PASS** | PASS | `validate report | project=MPY-010 | boards=1 | components=0 | wires=0 | comments=15 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-011](micropython/MPY-011) | **PASS** | PASS | `validate report | project=MPY-011 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-012](micropython/MPY-012) | **PASS** | PASS | `validate report | project=MPY-012 | boards=1 | components=0 | wires=0 | comments=2 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-013](micropython/MPY-013) | **PASS** | PASS | `validate report | project=MPY-013 | boards=1 | components=0 | wires=0 | comments=11 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-014](micropython/MPY-014) | **PASS** | PASS | `validate report | project=MPY-014 | boards=1 | components=0 | wires=0 | comments=6 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-015](micropython/MPY-015) | **PASS** | PASS | `validate report | project=MPY-015 | boards=1 | components=0 | wires=0 | comments=12 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-016](micropython/MPY-016) | **PASS** | PASS | `validate report | project=MPY-016 | boards=1 | components=0 | wires=0 | comments=5 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-017](micropython/MPY-017) | **PASS** | PASS | `validate report | project=MPY-017 | boards=1 | components=0 | wires=0 | comments=6 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-018](micropython/MPY-018) | **PASS** | PASS | `validate report | project=MPY-018 | boards=1 | components=0 | wires=0 | comments=9 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-019](micropython/MPY-019) | **PASS** | PASS | `validate report | project=MPY-019 | boards=1 | components=0 | wires=0 | comments=5 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-020](micropython/MPY-020) | **PASS** | PASS | `validate report | project=MPY-020 | boards=1 | components=0 | wires=0 | comments=6 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-021](micropython/MPY-021) | **PASS** | PASS | `validate report | project=MPY-021 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-022](micropython/MPY-022) | **PASS** | PASS | `validate report | project=MPY-022 | boards=1 | components=0 | wires=0 | comments=4 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-023](micropython/MPY-023) | **PASS** | PASS | `validate report | project=MPY-023 | boards=1 | components=0 | wires=0 | comments=3 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-024](micropython/MPY-024) | **PASS** | PASS | `validate report | project=MPY-024 | boards=1 | components=0 | wires=0 | comments=11 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-025](micropython/MPY-025) | **PASS** | PASS | `validate report | project=MPY-025 | boards=1 | components=0 | wires=0 | comments=5 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-026](micropython/MPY-026) | **PASS** | PASS | `validate report | project=MPY-026 | boards=1 | components=0 | wires=0 | comments=12 | assumptions=0 | errors=0 | warnings=0` |
| micropython | [micropython/MPY-027](micropython/MPY-027) | **PASS** | PASS | `validate report | project=MPY-027 | boards=1 | components=0 | wires=0 | comments=5 | assumptions=0 | errors=0 | warnings=0` |

## 5. Causas-Raiz Priorizadas para a Fase 4.3

Agrupamento dos bloqueios nos **ficheiros de casos (`CPP-*`, `MPY-*`, `ST-*`)** por banco, etapa da primeira falha e padrão de diagnóstico, ordenados por impacto decrescente.

| # | Banco | Etapa | Ficheiros | Cenários | Diagnóstico Agrupado | Exemplo (`ficheiro:linha`) |
|---:|---|---|---:|---:|---|---|
| 1 | cpp | `parse` | 10 | 6 (CPP-001, CPP-004, CPP-006, CPP-008, CPP-015, CPP-027) | `ERR_UNDECLARED_SYMBOL: undeclared symbol `<X>`` | [cpp-001-arduino-blink.cpp:73](cpp/CPP-001/cpp-001-arduino-blink.cpp#L73) |
| 2 | cpp | `parse` | 9 | 6 (CPP-003, CPP-008, CPP-014, CPP-021, CPP-025, CPP-027) | `ERR_UNKNOWN_TYPE: unknown C++ type `<X>`` | [cpp-003-adc-pwm-calibration.cpp:35](cpp/CPP-003/cpp-003-adc-pwm-calibration.cpp#L35) |
| 3 | cpp | `parse` | 7 | 7 (CPP-004, CPP-012, CPP-013, CPP-015, CPP-018, CPP-019 (+1)) | `ERR_UNRESOLVED_FUNCTION: unresolved function `<X>`` | [cpp-004-cyclic-hardware-timers.cpp:76](cpp/CPP-004/cpp-004-cyclic-hardware-timers.cpp#L76) |
| 4 | cpp | `parse` | 4 | 2 (CPP-005, CPP-009) | `ERR_TOML_SYNTAX: expected `<X>` after assignment` | [cpp-005-arduino-button-debounce-clicks.cpp:94](cpp/CPP-005/cpp-005-arduino-button-debounce-clicks.cpp#L94) |
| 5 | cpp | `parse` | 4 | 2 (CPP-022, CPP-026) | `ERR_TOML_SYNTAX: expected top-level declaration` | [cpp-022-arduino-tinyml-inference.cpp:85](cpp/CPP-022/cpp-022-arduino-tinyml-inference.cpp#L85) |
| 6 | cpp | `parse` | 3 | 2 (CPP-016, CPP-018) | `ERR_TOML_SYNTAX: expected `<X>` closing index expression` | [cpp-016-arduino-modbus-rtu-vfd.cpp:336](cpp/CPP-016/cpp-016-arduino-modbus-rtu-vfd.cpp#L336) |
| 7 | cpp | `parse` | 3 | 2 (CPP-011, CPP-024) | `ERR_TYPE_MISMATCH: incompatible arithmetic operands `<X>` and `<X>`` | [cpp-011-arduino-capacitive-irrigation.cpp:77](cpp/CPP-011/cpp-011-arduino-capacitive-irrigation.cpp#L77) |
| 8 | cpp | `validate` | 3 | 2 (CPP-018, CPP-025) | `ERR_UNRESOLVED_IMPORT: unresolved module import `<X>`` | [cell_controller.cpp:1](cpp/CPP-018/core/cell_controller.cpp#L1) |
| 9 | cpp | `parse` | 2 | 1 (CPP-002) | `ERR_CONST_WRITE: cannot write to read-only parameter `<X>`` | [cpp-002-arduino-encoder-telemetry.cpp:123](cpp/CPP-002/cpp-002-arduino-encoder-telemetry.cpp#L123) |
| 10 | cpp | `parse` | 2 | 1 (CPP-017) | `ERR_DUPLICATE_DECL: duplicate function definition `<X>`` | [cpp-017-arduino-reservoir-hysteresis.cpp:151](cpp/CPP-017/cpp-017-arduino-reservoir-hysteresis.cpp#L151) |
| 11 | cpp | `parse` | 2 | 1 (CPP-023) | `ERR_STRING_CHARSET: C++ narrow string literal is not valid UTF-8` | [cpp-023-arduino-uart-diag-console.cpp:43](cpp/CPP-023/cpp-023-arduino-uart-diag-console.cpp#L43) |
| 12 | cpp | `parse` | 2 | 1 (CPP-007) | `ERR_TOML_SYNTAX: expected `<X>` after return` | [cpp-007-arduino-traffic-light-pedestrian.cpp:119](cpp/CPP-007/cpp-007-arduino-traffic-light-pedestrian.cpp#L119) |
| 13 | cpp | `parse` | 2 | 1 (CPP-010) | `ERR_TOML_SYNTAX: expected identifier in local variable declaration` | [cpp-010-arduino-oled-i2c-spi.cpp:231](cpp/CPP-010/cpp-010-arduino-oled-i2c-spi.cpp#L231) |
| 14 | cpp | `parse` | 2 | 1 (CPP-020) | `ERR_TOML_SYNTAX: invalid integer literal suffix `<X>`` | [cpp-020-arduino-template-sensor-node.cpp:318](cpp/CPP-020/cpp-020-arduino-template-sensor-node.cpp#L318) |
| 15 | cpp | `parse` | 2 | 2 (CPP-003, CPP-024) | `ERR_UNKNOWN_PORT: unknown hardware pin `<X>` on board profile `<X>`` | [cpp-003-arduino-adc-pwm-calibration.cpp:156](cpp/CPP-003/cpp-003-arduino-adc-pwm-calibration.cpp#L156) |
| 16 | cpp | `parse` | 1 | 1 (CPP-025) | `ERR_TOML_SYNTAX: expected `<X>` after expression statement` | [cpp-025-esp32-camera.cpp:20](cpp/CPP-025/esp32/cpp-025-esp32-camera.cpp#L20) |
| 17 | cpp | `parse` | 1 | 1 (CPP-021) | `ERR_TOML_SYNTAX: expected `<X>` closing argument list` | [cpp-021-esp32-webserver.cpp:475](cpp/CPP-021/cpp-021-esp32-webserver.cpp#L475) |
| 18 | cpp | `parse` | 1 | 1 (CPP-026) | `ERR_TOML_SYNTAX: expected identifier in declaration name` | [irrigation_component.cpp:59](cpp/CPP-026/components/irrigation_component.cpp#L59) |
| 19 | cpp | `parse` | 1 | 1 (CPP-025) | `ERR_TOML_SYNTAX: expected identifier in function parameter` | [protocol.cpp:22](cpp/CPP-025/core/protocol.cpp#L22) |
| 20 | cpp | `parse` | 1 | 1 (CPP-019) | `ERR_TYPE_MISMATCH: argument 1 to `<X>` has type `<X>`, expected `<X>`` | [cpp-019-arduino-elevator-interlock.cpp:493](cpp/CPP-019/cpp-019-arduino-elevator-interlock.cpp#L493) |
| 21 | cpp | `parse` | 1 | 1 (CPP-013) | `ERR_UNKNOWN_PORT: pin constant `<X>` refers to unknown port `<X>` on `<X>`` | [cpp-013-arduino-greenhouse-irrigation.cpp:307](cpp/CPP-013/cpp-013-arduino-greenhouse-irrigation.cpp#L307) |

### Divergências na matriz cruzada após `TOML 0.0.1` válido

| Destino | Ocorrências | Banco(s) | Diagnóstico / Estado | Exemplo |
|---|---:|---|---|---|
| `to_rust` | 65 | cpp/micropython | `FOREIGN_BLOCKED` | [CPP-012/arduino](cpp/CPP-012/cpp-012-arduino-conveyor-belt.cpp) |
| `to_st` | 65 | cpp/micropython | `FOREIGN_BLOCKED` | [CPP-012/arduino](cpp/CPP-012/cpp-012-arduino-conveyor-belt.cpp) |
| `to_cpp` | 64 | micropython | `FOREIGN_BLOCKED` | [MPY-001/module](micropython/MPY-001/beacon_core.py) |
| `to_mpy` | 1 | cpp | `FOREIGN_BLOCKED` | [CPP-012/arduino](cpp/CPP-012/cpp-012-arduino-conveyor-belt.cpp) |

## 6. Tabelas Detalhadas por Banco

### 6.1 Banco C++ (`CPP-001..027`)

| Caso | Variante | Ficheiro | Etapa | Estado | Class. | Diagnóstico (`linha:col`) | F0 (nós / %) | TOML | Self RT | → C++ | → MPY | → ST | → Rust |
|---|---|---|---|---|---|---|---:|:---:|:---:|:---:|:---:|:---:|:---:|
| CPP-001 | arduino | [cpp-001-arduino-blink.cpp](cpp/CPP-001/cpp-001-arduino-blink.cpp#L73) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (73:20): undeclared symbol `BLINK_ON_DURATION_MS` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-001 | mcu-agnostic | [cpp-001-configurable-blink.cpp](cpp/CPP-001/cpp-001-configurable-blink.cpp#L91) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (91:24): undeclared symbol `BLINK_ON_DURATION_MS` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-002 | arduino | [cpp-002-arduino-encoder-telemetry.cpp](cpp/CPP-002/cpp-002-arduino-encoder-telemetry.cpp#L123) | `parse` | **FAIL** | `FAIL` | `ERR_CONST_WRITE` (123:5): cannot write to read-only parameter `out_frame` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-002 | mcu-agnostic | [cpp-002-encoder-telemetry.cpp](cpp/CPP-002/cpp-002-encoder-telemetry.cpp#L133) | `parse` | **FAIL** | `FAIL` | `ERR_CONST_WRITE` (133:5): cannot write to read-only parameter `out_frame` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-003 | mcu-agnostic | [cpp-003-adc-pwm-calibration.cpp](cpp/CPP-003/cpp-003-adc-pwm-calibration.cpp#L35) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (35:11): unknown C++ type `long double` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-003 | arduino | [cpp-003-arduino-adc-pwm-calibration.cpp](cpp/CPP-003/cpp-003-arduino-adc-pwm-calibration.cpp#L156) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_PORT` (156:13): unknown hardware pin `PWM_OUTPUT_PIN` on board profile  | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-004 | arduino | [cpp-004-arduino-cyclic-hardware-timers.cpp](cpp/CPP-004/cpp-004-arduino-cyclic-hardware-timers.cpp#L35) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (35:40): undeclared symbol `SYS_CLK_HZ` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-004 | mcu-agnostic | [cpp-004-cyclic-hardware-timers.cpp](cpp/CPP-004/cpp-004-cyclic-hardware-timers.cpp#L76) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (76:30): unresolved function `irq_disable` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-005 | arduino | [cpp-005-arduino-button-debounce-clicks.cpp](cpp/CPP-005/cpp-005-arduino-button-debounce-clicks.cpp#L94) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (94:43): expected `;` after assignment | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-005 | mcu-agnostic | [cpp-005-button-debounce-clicks.cpp](cpp/CPP-005/cpp-005-button-debounce-clicks.cpp#L105) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (105:43): expected `;` after assignment | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-006 | arduino | [cpp-006-arduino-multiplexed-7seg.cpp](cpp/CPP-006/cpp-006-arduino-multiplexed-7seg.cpp#L33) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (33:31): undeclared symbol `DISPLAY_COMMON_ANODE` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-006 | mcu-agnostic | [cpp-006-multiplexed-7seg.cpp](cpp/CPP-006/cpp-006-multiplexed-7seg.cpp#L34) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (34:31): undeclared symbol `DISPLAY_COMMON_ANODE` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-007 | arduino | [cpp-007-arduino-traffic-light-pedestrian.cpp](cpp/CPP-007/cpp-007-arduino-traffic-light-pedestrian.cpp#L119) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (119:24): expected `;` after return | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-007 | mcu-agnostic | [cpp-007-traffic-light-pedestrian.cpp](cpp/CPP-007/cpp-007-traffic-light-pedestrian.cpp#L95) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (95:24): expected `;` after return | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-008 | arduino | [cpp-008-arduino-spi-led-matrix-countdown.cpp](cpp/CPP-008/cpp-008-arduino-spi-led-matrix-countdown.cpp#L52) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (52:8): unknown C++ type `SPISettings` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-008 | mcu-agnostic | [cpp-008-spi-led-matrix-countdown.cpp](cpp/CPP-008/cpp-008-spi-led-matrix-countdown.cpp#L91) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (91:27): undeclared symbol `DIGIT_FONT` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-009 | arduino | [cpp-009-arduino-lcd-i2c-instrumentation.cpp](cpp/CPP-009/cpp-009-arduino-lcd-i2c-instrumentation.cpp#L225) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (225:53): expected `;` after assignment | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-009 | mcu-agnostic | [cpp-009-lcd-i2c-instrumentation.cpp](cpp/CPP-009/cpp-009-lcd-i2c-instrumentation.cpp#L194) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (194:53): expected `;` after assignment | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-010 | arduino | [cpp-010-arduino-oled-i2c-spi.cpp](cpp/CPP-010/cpp-010-arduino-oled-i2c-spi.cpp#L231) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (231:14): expected identifier in local variable declaration | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-010 | mcu-agnostic | [cpp-010-oled-i2c-spi.cpp](cpp/CPP-010/cpp-010-oled-i2c-spi.cpp#L197) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (197:14): expected identifier in local variable declaration | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-011 | arduino | [cpp-011-arduino-capacitive-irrigation.cpp](cpp/CPP-011/cpp-011-arduino-capacitive-irrigation.cpp#L77) | `parse` | **FAIL** | `FAIL` | `ERR_TYPE_MISMATCH` (77:25): incompatible arithmetic operands `USINT` and `DINT` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-011 | mcu-agnostic | [cpp-011-capacitive-irrigation.cpp](cpp/CPP-011/cpp-011-capacitive-irrigation.cpp#L96) | `parse` | **FAIL** | `FAIL` | `ERR_TYPE_MISMATCH` (96:25): incompatible arithmetic operands `USINT` and `DINT` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-012 | arduino | [cpp-012-arduino-conveyor-belt.cpp](cpp/CPP-012/cpp-012-arduino-conveyor-belt.cpp) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (1.3%) | PASS | PASS | PASS | F_BLK | F_BLK | F_BLK |
| CPP-012 | mcu-agnostic | [cpp-012-conveyor-belt.cpp](cpp/CPP-012/cpp-012-conveyor-belt.cpp#L106) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (106:29): unresolved function `gpio_read` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-013 | arduino | [cpp-013-arduino-greenhouse-irrigation.cpp](cpp/CPP-013/cpp-013-arduino-greenhouse-irrigation.cpp#L307) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_PORT` (307:18): pin constant `PIN_BLOCKED_LIGHT` refers to unknown port | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-013 | mcu-agnostic | [cpp-013-greenhouse-irrigation.cpp](cpp/CPP-013/cpp-013-greenhouse-irrigation.cpp#L163) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (163:31): unresolved function `calendar_read` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-014 | arduino | [cpp-014-arduino-desk-companion.cpp](cpp/CPP-014/cpp-014-arduino-desk-companion.cpp#L111) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (111:24): unknown C++ type `Frame` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-014 | mcu-agnostic | [cpp-014-desk-companion.cpp](cpp/CPP-014/cpp-014-desk-companion.cpp#L115) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (115:24): unknown C++ type `Frame` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-015 | arduino | [cpp-015-arduino-pneumatic-station.cpp](cpp/CPP-015/cpp-015-arduino-pneumatic-station.cpp#L39) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (39:37): undeclared symbol `LED_BUILTIN` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-015 | mcu-agnostic | [cpp-015-pneumatic-station.cpp](cpp/CPP-015/cpp-015-pneumatic-station.cpp#L96) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (96:10): unresolved function `gpio_read` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-016 | arduino | [cpp-016-arduino-modbus-rtu-vfd.cpp](cpp/CPP-016/cpp-016-arduino-modbus-rtu-vfd.cpp#L336) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (336:16): expected `]` closing index expression | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-016 | mcu-agnostic | [cpp-016-modbus-rtu-vfd.cpp](cpp/CPP-016/cpp-016-modbus-rtu-vfd.cpp#L321) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (321:16): expected `]` closing index expression | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-017 | arduino | [cpp-017-arduino-reservoir-hysteresis.cpp](cpp/CPP-017/cpp-017-arduino-reservoir-hysteresis.cpp#L151) | `parse` | **FAIL** | `FAIL` | `ERR_DUPLICATE_DECL` (151:1): duplicate function definition `check_sensors` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-017 | mcu-agnostic | [cpp-017-reservoir-hysteresis.cpp](cpp/CPP-017/cpp-017-reservoir-hysteresis.cpp#L137) | `parse` | **FAIL** | `FAIL` | `ERR_DUPLICATE_DECL` (137:1): duplicate function definition `check_sensors` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-018 | module | [cell_controller.cpp](cpp/CPP-018/core/cell_controller.cpp#L1) | `validate` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_IMPORT` (1:1): unresolved module import `project.cell_controller` | 1 (99.2%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-018 | module | [modbus_tcp.cpp](cpp/CPP-018/core/modbus_tcp.cpp#L1) | `validate` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_IMPORT` (1:1): unresolved module import `project.modbus_tcp` | 1 (99.1%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-018 | arduino | [cpp-018-arduino-modbus-tcp-cell.cpp](cpp/CPP-018/cpp-018-arduino-modbus-tcp-cell.cpp#L72) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (72:22): expected `]` closing index expression | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-018 | mcu-agnostic | [cpp-018-modbus-tcp-cell.cpp](cpp/CPP-018/cpp-018-modbus-tcp-cell.cpp#L126) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (126:5): unresolved function `cell_init` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-019 | arduino | [cpp-019-arduino-elevator-interlock.cpp](cpp/CPP-019/cpp-019-arduino-elevator-interlock.cpp#L493) | `parse` | **FAIL** | `FAIL` | `ERR_TYPE_MISMATCH` (493:25): argument 1 to `gpio_write` has type `ANALOG`, expected  | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-019 | mcu-agnostic | [cpp-019-elevator-interlock.cpp](cpp/CPP-019/cpp-019-elevator-interlock.cpp#L398) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (398:13): unresolved function `gpio_write` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-020 | arduino | [cpp-020-arduino-template-sensor-node.cpp](cpp/CPP-020/cpp-020-arduino-template-sensor-node.cpp#L318) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (318:39): invalid integer literal suffix `_ms` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-020 | mcu-agnostic | [cpp-020-template-sensor-node.cpp](cpp/CPP-020/cpp-020-template-sensor-node.cpp#L310) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (310:39): invalid integer literal suffix `_ms` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-021 | mcu-agnostic | [cpp-021-embedded-webserver.cpp](cpp/CPP-021/cpp-021-embedded-webserver.cpp#L79) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (79:8): unknown C++ type `std::string` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-021 | esp32 | [cpp-021-esp32-webserver.cpp](cpp/CPP-021/cpp-021-esp32-webserver.cpp#L475) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (475:45): expected `)` closing argument list | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-022 | arduino | [cpp-022-arduino-tinyml-inference.cpp](cpp/CPP-022/cpp-022-arduino-tinyml-inference.cpp#L85) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (85:1): expected top-level declaration | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-022 | mcu-agnostic | [cpp-022-tinyml-inference.cpp](cpp/CPP-022/cpp-022-tinyml-inference.cpp#L85) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (85:1): expected top-level declaration | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-023 | arduino | [cpp-023-arduino-uart-diag-console.cpp](cpp/CPP-023/cpp-023-arduino-uart-diag-console.cpp#L43) | `parse` | **FAIL** | `FAIL` | `ERR_STRING_CHARSET` (43:33): C++ narrow string literal is not valid UTF-8 | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-023 | mcu-agnostic | [cpp-023-uart-diag-console.cpp](cpp/CPP-023/cpp-023-uart-diag-console.cpp#L44) | `parse` | **FAIL** | `FAIL` | `ERR_STRING_CHARSET` (44:33): C++ narrow string literal is not valid UTF-8 | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-024 | arduino | [cpp-024-arduino-ultrasonic-servo-robot-car.cpp](cpp/CPP-024/cpp-024-arduino-ultrasonic-servo-robot-car.cpp#L308) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_PORT` (308:13): unknown hardware pin `PIN_US_TRIG` on board profile `ar | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-024 | mcu-agnostic | [cpp-024-ultrasonic-servo-robot-car.cpp](cpp/CPP-024/cpp-024-ultrasonic-servo-robot-car.cpp#L129) | `parse` | **FAIL** | `FAIL` | `ERR_TYPE_MISMATCH` (129:10): incompatible arithmetic operands `UDINT` and `UINT` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-025 | module | [controller.cpp](cpp/CPP-025/core/controller.cpp#L1) | `validate` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_IMPORT` (1:1): unresolved module import `project.controller` | 5 (87.5%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-025 | module | [protocol.cpp](cpp/CPP-025/core/protocol.cpp#L22) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (22:60): expected identifier in function parameter | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-025 | module | [vision.cpp](cpp/CPP-025/core/vision.cpp#L6) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (6:1): unknown C++ type `GuideReading` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-025 | esp32 | [cpp-025-esp32-camera.cpp](cpp/CPP-025/esp32/cpp-025-esp32-camera.cpp#L20) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (20:21): expected `;` after expression statement | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-025 | arduino | [cpp-025-arduino-robot-motion.cpp](cpp/CPP-025/uno/cpp-025-arduino-robot-motion.cpp#L61) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (61:19): unknown C++ type `cpp025::MotorCommand` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-026 | module | [irrigation_component.cpp](cpp/CPP-026/components/irrigation_component.cpp#L59) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (59:49): expected identifier in declaration name | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-026 | esp32 | [cpp-026-esp32-esphome-irrigation.cpp](cpp/CPP-026/cpp-026-esp32-esphome-irrigation.cpp#L76) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (76:81): expected top-level declaration | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-026 | mcu-agnostic | [cpp-026-esphome-irrigation.cpp](cpp/CPP-026/cpp-026-esphome-irrigation.cpp#L68) | `parse` | **FAIL** | `FAIL` | `ERR_TOML_SYNTAX` (68:54): expected top-level declaration | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-027 | module | [controller_core.cpp](cpp/CPP-027/core/controller_core.cpp#L11) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (11:24): undeclared symbol `DEADBAND_PERMILLE` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-027 | arduino | [cpp-027-arduino-portable-controller.cpp](cpp/CPP-027/cpp-027-arduino-portable-controller.cpp#L65) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (65:20): unknown C++ type `ctrl::ControllerOutputs` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-027 | mcu-agnostic | [cpp-027-portable-controller.cpp](cpp/CPP-027/cpp-027-portable-controller.cpp#L29) | `parse` | **FAIL** | `FAIL` | `ERR_UNKNOWN_TYPE` (29:38): unknown C++ type `ctrl::ControllerOutputs` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-027 | sketch | [10_platform_hal.ino](cpp/CPP-027/sketch/10_platform_hal.ino#L7) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (7:13): undeclared symbol `CTRL_PIN_ENABLE` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-027 | sketch | [20_diagnostics.ino](cpp/CPP-027/sketch/20_diagnostics.ino#L25) | `parse` | **FAIL** | `FAIL` | `ERR_UNDECLARED_SYMBOL` (25:18): undeclared symbol `CTRL_TARGET_NAME` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |
| CPP-027 | sketch | [CPP_027.ino](cpp/CPP-027/sketch/CPP_027.ino#L15) | `parse` | **FAIL** | `FAIL` | `ERR_UNRESOLVED_FUNCTION` (15:5): unresolved function `platform_hal_init` | 0 (0.0%) | BLOCKED | BLOCKED | — | — | — | — |

### 6.2 Banco MicroPython (`MPY-001..027`)

| Caso | Variante | Ficheiro | Etapa | Estado | Class. | Diagnóstico (`linha:col`) | F0 (nós / %) | TOML | Self RT | → C++ | → MPY | → ST | → Rust |
|---|---|---|---|---|---|---|---:|:---:|:---:|:---:|:---:|:---:|:---:|
| MPY-001 | module | [beacon_core.py](micropython/MPY-001/beacon_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 1 (92.6%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-001 | main | [mpy-001-configurable-blink.py](micropython/MPY-001/mpy-001-configurable-blink.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (65.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-001 | pico | [mpy-001-pico-beacon-profile-b.py](micropython/MPY-001/mpy-001-pico-beacon-profile-b.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (61.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-002 | module | [encoder_core.py](micropython/MPY-002/encoder_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 3 (83.9%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-002 | main | [mpy-002-encoder-telemetry.py](micropython/MPY-002/mpy-002-encoder-telemetry.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 12 (80.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-003 | module | [calibration_core.py](micropython/MPY-003/calibration_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (84.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-003 | main | [mpy-003-esp32-adc-pwm.py](micropython/MPY-003/mpy-003-esp32-adc-pwm.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 7 (74.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-003 | pico | [mpy-003-pico-adc-pwm.py](micropython/MPY-003/mpy-003-pico-adc-pwm.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 7 (72.9%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-004 | main | [mpy-004-paint-booth-timers.py](micropython/MPY-004/mpy-004-paint-booth-timers.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 12 (77.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-004 | module | [timers_core.py](micropython/MPY-004/timers_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (88.8%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-005 | module | [debounce_core.py](micropython/MPY-005/debounce_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 1 (25.5%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-005 | main | [mpy-005-button-debounce.py](micropython/MPY-005/mpy-005-button-debounce.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 6 (83.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-006 | main | [mpy-006-multiplexed-7seg.py](micropython/MPY-006/mpy-006-multiplexed-7seg.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 12 (87.9%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-006 | module | [seven_seg_core.py](micropython/MPY-006/seven_seg_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 8 (85.5%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-007 | main | [mpy-007-traffic-light-pedestrian.py](micropython/MPY-007/mpy-007-traffic-light-pedestrian.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 19 (82.6%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-007 | module | [traffic_core.py](micropython/MPY-007/traffic_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (69.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-008 | module | [led_matrix_core.py](micropython/MPY-008/led_matrix_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (93.5%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-008 | main | [mpy-008-spi-led-matrix.py](micropython/MPY-008/mpy-008-spi-led-matrix.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 11 (78.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-009 | module | [lcd_core.py](micropython/MPY-009/lcd_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (76.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-009 | main | [mpy-009-lcd-i2c.py](micropython/MPY-009/mpy-009-lcd-i2c.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 17 (84.5%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-010 | main | [mpy-010-oled-i2c.py](micropython/MPY-010/mpy-010-oled-i2c.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 8 (81.6%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-010 | main | [mpy-010-oled-spi.py](micropython/MPY-010/mpy-010-oled-spi.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 9 (80.0%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-010 | module | [oled_core.py](micropython/MPY-010/oled_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 3 (84.5%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-011 | module | [irrigation_core.py](micropython/MPY-011/irrigation_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (60.8%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-011 | main | [mpy-011-capacitive-irrigation.py](micropython/MPY-011/mpy-011-capacitive-irrigation.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 9 (72.6%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-012 | module | [conveyor_core.py](micropython/MPY-012/conveyor_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 8 (85.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-012 | main | [mpy-012-conveyor-belt.py](micropython/MPY-012/mpy-012-conveyor-belt.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 19 (80.2%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-013 | module | [greenhouse_core.py](micropython/MPY-013/greenhouse_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (92.8%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-013 | main | [mpy-013-greenhouse-irrigation.py](micropython/MPY-013/mpy-013-greenhouse-irrigation.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 19 (83.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-014 | module | [companion_core.py](micropython/MPY-014/companion_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 19 (88.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-014 | main | [mpy-014-desk-companion.py](micropython/MPY-014/mpy-014-desk-companion.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 10 (77.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-015 | main | [mpy-015-pneumatic-station.py](micropython/MPY-015/mpy-015-pneumatic-station.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 11 (83.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-015 | module | [pneumatic_core.py](micropython/MPY-015/pneumatic_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 9 (86.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-016 | module | [modbus_vfd_core.py](micropython/MPY-016/modbus_vfd_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (86.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-016 | main | [mpy-016-vfd-modbus-rtu.py](micropython/MPY-016/mpy-016-vfd-modbus-rtu.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 11 (83.2%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-017 | main | [mpy-017-silo-level-control.py](micropython/MPY-017/mpy-017-silo-level-control.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 6 (79.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-017 | module | [silo_core.py](micropython/MPY-017/silo_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (87.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-018 | module | [__init__.py](micropython/MPY-018/modbus_cell/__init__.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 3 (55.0%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-018 | module | [mbap.py](micropython/MPY-018/modbus_cell/mbap.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 9 (74.2%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-018 | module | [sync_client.py](micropython/MPY-018/modbus_cell/sync_client.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 3 (90.2%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-018 | module | [transport.py](micropython/MPY-018/modbus_cell/transport.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (96.8%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-018 | main | [mpy-018-modbus-tcp-cell.py](micropython/MPY-018/mpy-018-modbus-tcp-cell.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 6 (76.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-019 | module | [elevator_core.py](micropython/MPY-019/elevator_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 10 (74.9%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-019 | main | [mpy-019-elevator-interlock.py](micropython/MPY-019/mpy-019-elevator-interlock.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 18 (82.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-020 | main | [mpy-020-hydraulic-sensor-node.py](micropython/MPY-020/mpy-020-hydraulic-sensor-node.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 9 (76.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-020 | module | [sensor_node_core.py](micropython/MPY-020/sensor_node_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 13 (95.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-021 | module | [http_server_core.py](micropython/MPY-021/http_server_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 7 (87.9%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-021 | main | [mpy-021-http-telemetry-server.py](micropython/MPY-021/mpy-021-http-telemetry-server.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 14 (94.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-022 | main | [mpy-022-tinyml-inference.py](micropython/MPY-022/mpy-022-tinyml-inference.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 9 (84.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-022 | module | [tinyml_core.py](micropython/MPY-022/tinyml_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 14 (69.2%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-023 | main | [mpy-023-uart-diag-console.py](micropython/MPY-023/mpy-023-uart-diag-console.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 10 (80.6%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-023 | module | [uart_diag_core.py](micropython/MPY-023/uart_diag_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 6 (85.0%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-024 | pico | [mpy-024-pico-ultrasonic-car.py](micropython/MPY-024/mpy-024-pico-ultrasonic-car.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 7 (85.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-024 | module | [robot_car_core.py](micropython/MPY-024/robot_car_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 2 (64.7%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-025 | module | [dual_mcu_core.py](micropython/MPY-025/dual_mcu_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 8 (86.3%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-025 | main | [mpy-025-esp32-camera-node.py](micropython/MPY-025/mpy-025-esp32-camera-node.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 7 (76.9%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-025 | pico | [mpy-025-pico-camera-car.py](micropython/MPY-025/mpy-025-pico-camera-car.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 19 (85.0%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-026 | module | [async_irrigation_core.py](micropython/MPY-026/async_irrigation_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (90.5%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-026 | pico | [mpy-026-pico-async-irrigation.py](micropython/MPY-026/mpy-026-pico-async-irrigation.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 18 (87.2%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-026 | module | [sht3x_driver.py](micropython/MPY-026/sht3x_driver.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 5 (88.1%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-027 | module | [controller_core.py](micropython/MPY-027/controller_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 3 (66.8%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-027 | main | [mpy-027-portable-controller.py](micropython/MPY-027/mpy-027-portable-controller.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 12 (91.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-027 | module | [platform_hal.py](micropython/MPY-027/platform_hal.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 4 (56.4%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |
| MPY-027 | module | [timer_core.py](micropython/MPY-027/timer_core.py) | `complete` | **PASS** | `PASS_WITH_F0` | OK | 1 (71.6%) | PASS | PASS | F_BLK | PASS | F_BLK | F_BLK |

### 6.3 Banco Structured Text (`ST-001..027`: ST, LD e SFC)

| Caso | Variante | Ficheiro | Etapa | Estado | Class. | Diagnóstico (`linha:col`) | F0 (nós / %) | TOML | Self RT | → C++ | → MPY | → ST | → Rust |
|---|---|---|---|---|---|---|---:|:---:|:---:|:---:|:---:|:---:|:---:|
| ST-001 | ladder | [andon.ladder](st/ST-001/ld/andon.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-001 | sfc | [andon.sfc](st/ST-001/sfc/andon.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-001 | st | [andon.st](st/ST-001/st/andon.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-002 | ladder | [encoder.ladder](st/ST-002/ld/encoder.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-002 | sfc | [encoder.sfc](st/ST-002/sfc/encoder.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-002 | st | [encoder.st](st/ST-002/st/encoder.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-003 | ladder | [analog-scale.ladder](st/ST-003/ld/analog-scale.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-003 | sfc | [analog-scale.sfc](st/ST-003/sfc/analog-scale.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-003 | st | [analog-scale.st](st/ST-003/st/analog-scale.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-004 | ladder | [star-delta.ladder](st/ST-004/ld/star-delta.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-004 | sfc | [star-delta.sfc](st/ST-004/sfc/star-delta.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-004 | st | [star-delta.st](st/ST-004/st/star-delta.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-005 | ladder | [latch-counter.ladder](st/ST-005/ld/latch-counter.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-005 | sfc | [latch-counter.sfc](st/ST-005/sfc/latch-counter.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-005 | st | [latch-counter.st](st/ST-005/st/latch-counter.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-006 | ladder | [seven-seg.ladder](st/ST-006/ld/seven-seg.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-006 | sfc | [seven-seg.sfc](st/ST-006/sfc/seven-seg.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-006 | st | [seven-seg.st](st/ST-006/st/seven-seg.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-007 | ladder | [dock.ladder](st/ST-007/ld/dock.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-007 | sfc | [dock.sfc](st/ST-007/sfc/dock.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-007 | st | [dock.st](st/ST-007/st/dock.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-008 | ladder | [led-matrix.ladder](st/ST-008/ld/led-matrix.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-008 | sfc | [led-matrix.sfc](st/ST-008/sfc/led-matrix.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-008 | st | [led-matrix.st](st/ST-008/st/led-matrix.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-009 | ladder | [label-printer.ladder](st/ST-009/ld/label-printer.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-009 | sfc | [label-printer.sfc](st/ST-009/sfc/label-printer.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-009 | st | [label-printer.st](st/ST-009/st/label-printer.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-010 | ladder | [recipe-pages.ladder](st/ST-010/ld/recipe-pages.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-010 | sfc | [recipe-pages.sfc](st/ST-010/sfc/recipe-pages.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-010 | st | [recipe-pages.st](st/ST-010/st/recipe-pages.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-011 | ladder | [cold-room.ladder](st/ST-011/ld/cold-room.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-011 | sfc | [cold-room.sfc](st/ST-011/sfc/cold-room.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-011 | st | [cold-room.st](st/ST-011/st/cold-room.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-012 | ladder | [conveyor.ladder](st/ST-012/ld/conveyor.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-012 | sfc | [conveyor.sfc](st/ST-012/sfc/conveyor.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-012 | st | [conveyor.st](st/ST-012/st/conveyor.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-013 | ladder | [greenhouse-sched.ladder](st/ST-013/ld/greenhouse-sched.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-013 | sfc | [greenhouse-sched.sfc](st/ST-013/sfc/greenhouse-sched.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-013 | st | [greenhouse-sched.st](st/ST-013/st/greenhouse-sched.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-014 | ladder | [bottling-line.ladder](st/ST-014/ld/bottling-line.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-014 | sfc | [bottling-line.sfc](st/ST-014/sfc/bottling-line.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-014 | st | [bottling-line.st](st/ST-014/st/bottling-line.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-015 | ladder | [pneumatic.ladder](st/ST-015/ld/pneumatic.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-015 | sfc | [pneumatic.sfc](st/ST-015/sfc/pneumatic.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-015 | st | [pneumatic.st](st/ST-015/st/pneumatic.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-016 | ladder | [vfd-modbus.ladder](st/ST-016/ld/vfd-modbus.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-016 | sfc | [vfd-modbus.sfc](st/ST-016/sfc/vfd-modbus.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-016 | st | [vfd-modbus.st](st/ST-016/st/vfd-modbus.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-017 | ladder | [level-control.ladder](st/ST-017/ld/level-control.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-017 | sfc | [level-control.sfc](st/ST-017/sfc/level-control.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-017 | st | [level-control.st](st/ST-017/st/level-control.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-018 | ladder | [modbus-tcp-cell.ladder](st/ST-018/ld/modbus-tcp-cell.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-018 | sfc | [modbus-tcp-cell.sfc](st/ST-018/sfc/modbus-tcp-cell.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-018 | st | [modbus-tcp-cell.st](st/ST-018/st/modbus-tcp-cell.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-019 | ladder | [freight-elevator.ladder](st/ST-019/ld/freight-elevator.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-019 | sfc | [freight-elevator.sfc](st/ST-019/sfc/freight-elevator.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-019 | st | [freight-elevator.st](st/ST-019/st/freight-elevator.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-020 | ladder | [hydraulic-node.ladder](st/ST-020/ld/hydraulic-node.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-020 | sfc | [hydraulic-node.sfc](st/ST-020/sfc/hydraulic-node.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-020 | st | [hydraulic-node.st](st/ST-020/st/hydraulic-node.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-021 | ladder | [http-telemetry.ladder](st/ST-021/ld/http-telemetry.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-021 | sfc | [http-telemetry.sfc](st/ST-021/sfc/http-telemetry.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-021 | st | [http-telemetry.st](st/ST-021/st/http-telemetry.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-022 | ladder | [tinyml-inference.ladder](st/ST-022/ld/tinyml-inference.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-022 | sfc | [tinyml-inference.sfc](st/ST-022/sfc/tinyml-inference.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-022 | st | [tinyml-inference.st](st/ST-022/st/tinyml-inference.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-023 | ladder | [rs232-console.ladder](st/ST-023/ld/rs232-console.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-023 | sfc | [rs232-console.sfc](st/ST-023/sfc/rs232-console.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-023 | st | [rs232-console.st](st/ST-023/st/rs232-console.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-024 | ladder | [ultrasonic-anticollision.ladder](st/ST-024/ld/ultrasonic-anticollision.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-024 | sfc | [ultrasonic-anticollision.sfc](st/ST-024/sfc/ultrasonic-anticollision.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-024 | st | [ultrasonic-anticollision.st](st/ST-024/st/ultrasonic-anticollision.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-025 | ladder | [vision-inspection.ladder](st/ST-025/ld/vision-inspection.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-025 | sfc | [vision-inspection.sfc](st/ST-025/sfc/vision-inspection.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-025 | st | [vision-inspection.st](st/ST-025/st/vision-inspection.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-026 | ladder | [chemical-dosing.ladder](st/ST-026/ld/chemical-dosing.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-026 | sfc | [chemical-dosing.sfc](st/ST-026/sfc/chemical-dosing.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-026 | st | [chemical-dosing.st](st/ST-026/st/chemical-dosing.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-027 | ladder | [multi-profile-drive.ladder](st/ST-027/ld/multi-profile-drive.ladder) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-027 | sfc | [multi-profile-drive.sfc](st/ST-027/sfc/multi-profile-drive.sfc) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |
| ST-027 | st | [multi-profile-drive.st](st/ST-027/st/multi-profile-drive.st) | `complete` | **PASS** | `PASS_NATIVE` | OK | 0 (0.0%) | PASS | PASS | PASS | PASS | PASS | PASS |

## 7. Reprodução

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/phase42_audit.py
cargo +1.100.0 run --offline --locked -p dendri-sync --example phase42_audit -- --list
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts
cargo +1.100.0 test --offline --locked -p dendri-editor project_code_is_editable_translatable_and_saved_before_simulation
```
