# ST-005 · Arranque e paragem com alarme retido e contagem

O controlador combina um trinco de alarme com prioridade à ativação (`SR`),
um trinco de marcha com prioridade à paragem (`RS`), deteção de flanco ascendente
(`R_TRIG`) e descendente (`F_TRIG`), contagem de lote até `BatchLimit` com reposição
(`CTU`) e contadores totais persistentes declarados em `VAR_GLOBAL RETAIN` com
incremento explícito.

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/latch-counter.decl.st.inc) · [Implementação](st/latch-counter.body.st.inc) · [Fonte composta](st/latch-counter.st) |
| LD | [Rede Ladder](ld/latch-counter.ladder) com 8 linhas, caixas `FB SR`/`RS`/`R_TRIG`/`F_TRIG`/`CTU` e `IncIf`/`CopyDint` |
| FBD | [PLCopen XML 2.01](fbd/latch-counter.xml) com instâncias `AlarmLatch`, `RunLatch`, `PressEdge`, `ReleaseEdge` e `PressCounter` |
| SFC | [Carta SFC](sfc/latch-counter.sfc) com etapas `Idle`, `Running` e `Alarmed`, `FUNCTION IncIf` e transições exclusivas |
| CFC | [Diagrama editável em draw.io](cfc/latch-counter.drawio) com realimentação tracejada para `RetainedTotal` e `ReleaseCount` |
| GRAFCET | [Especificação editável em draw.io](grafcet/latch-counter.drawio) declarativa com controlo de flancos e contagem |

## Contrato de varrimento

| Símbolo | Tipo / Classe | Contrato |
|---|---|---|
| `StartBtn`, `StopBtn` | `BOOL` | Arranque e paragem do motor (`RS`: `StopBtn` tem prioridade sobre `StartBtn`) |
| `AlarmTrip`, `AlarmAck` | `BOOL` | Disparo e reconhecimento de alarme (`SR`: `AlarmTrip` tem prioridade sobre `AlarmAck`) |
| `PartSensor` | `BOOL` | Sensor de peça; gera apenas 1 contagem por pressão estável enquanto `MotorRun = TRUE` |
| `CountReset` | `BOOL` | Repõe `BatchCount` e `BatchReached` no `CTU` (prevalece sobre `CU` simultâneo; não apaga `RetainedTotal`) |
| `BatchLimit` | `DINT` | Meta `PV` do contador de lote (`CTU`) |
| `AlarmActive`, `MotorRun` | `BOOL` | Saídas dos trincos `AlarmLatch.Q1` e `RunLatch.Q1` |
| `CountPulse`, `ReleasePulse` | `BOOL` | Pulsos de um varrimento nas bordas de subida e descida de `PartSensor` com motor ativo |
| `BatchReached`, `BatchCount` | `BOOL`, `DINT` | Campos `.Q` e `.CV` do `PressCounter` |
| `RetainedTotal`, `ReleaseCount` | `DINT` (`VAR_GLOBAL RETAIN`) | Totais persistentes incrementados explicitamente em flancos válidos |

- **Prioridade dos trincos e retenção de flanco:** se `AlarmTrip = TRUE` e `AlarmAck = TRUE` ocorrerem em simultâneo, `AlarmActive` mantém-se `TRUE` (`SR`). Se `StartBtn = TRUE` e `StopBtn = TRUE` (ou `AlarmActive = TRUE`), `MotorRun` desliga (`RS`). Manter `PartSensor = TRUE` através de vários varrimentos ou ao arrancar o motor nunca gera contagens extras.
- **Continuidade:** espelha os ensaios de flanco único, saturação/limite, prioridade de reposição e persistência entre ciclos de [CPP-005](../../cpp/CPP-005/README.md) e [MPY-005](../../micropython/MPY-005/README.md).

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) tem 37 varrimentos
em seis cenários: contagem nominal com retenção e reposição de lote, prioridade
de paragem do `RS`, prioridade de ativação do `SR`, rejeição de flancos com motor
parado ou sensor pré-acionado, `CountReset` simultâneo ao `CU` e excesso acima
de `BatchLimit`.

```sh
python3 docs/scripts/st/oracles/run_005.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_005_latch_counter
python3 docs/scripts/st/oracles/run_005.py
```

O teste Rust valida `ST`, `LD`, `LD -> ST` e `SFC`, o qualificador `StorageScope::Retain`
nos dois acumuladores e a preservação retentiva num reinício simulado na `BoardVm`.
O [oráculo Python](../oracles/run_005.py) verifica a composição byte-a-byte, `roundtrip`,
compilação nativa RuSTy 1.0.8 para `ST` e `LD -> ST` e execução direta de FBD, CFC e GRAFCET.

### Fronteiras registadas para a 4.2/4.3

- A biblioteca padrão do RuSTy (`bistable_functionblocks.st` e `counters.st`) usa
  nomes de pinos `SET1`/`RESET` no `SR`, `SET`/`RESET1` no `RS` e `PV`/`CV : INT` no
  `CTU` (em vez dos pinos IEC `S1`/`R`, `S`/`R1` e `DINT` usados pelo DendriForge).
  Por isso, `run_005.py` liga a execução nativa a blocos `R_TRIG`, `F_TRIG`, `SR`, `RS`
  e `CTU` conformes aos pinos do contrato.
