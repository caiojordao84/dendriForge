# ST-012 · Tapete rolante com contagem de lotes

O controlador implementa um sistema de tapete rolante de duas secções com
máquina de quatro estados em `CASE` (`0 = Idle`, `1 = Running`, `2 = BatchFull`,
`3 = Fault`, com ramo `ELSE` seguro para `Fault`), deteção de flanco único por
`R_TRIG`, contagem bidirecional de peças ativas com `CTUD` (`StorageCnt`) e
acumulação de lotes concluídos com `CTU` (`TotalBatches`).

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/conveyor.decl.st.inc) · [Implementação](st/conveyor.body.st.inc) · [Fonte composta](st/conveyor.st) |
| LD | [Rede Ladder](ld/conveyor.ladder) com 14 linhas, blocos `FB R_TRIG`, `FB CTUD`, `FB CTU` e `STRUCTURED_POU` para transição e saídas |
| FBD | [PLCopen XML 2.01](fbd/conveyor.xml) com instâncias `StartEdge`/`ResetEdge`/`EntryEdge`/`ExitEdge`, `StorageCnt` e `TotalBatches` |
| SFC | [Carta SFC](sfc/conveyor.sfc) com etapas `Idle`, `Running`, `FullBatch` e `FaultState` |
| CFC | [Diagrama editável em draw.io](cfc/conveyor.drawio) com realimentação explícita de `State`, `BatchFull` e `BeltEmpty` |
| GRAFCET | [Especificação editável em draw.io](grafcet/conveyor.drawio) equivalente em etapas `Idle`, `Running`, `FullBatch` e `FaultState` |

## Contrato de varrimento

| Símbolo | Tipo | Contrato |
|---|---|---|
| `StartPb`, `ResetPb` | `BOOL` | Botões normalmente abertos (`NA`); atuam por flanco ascendente (`R_TRIG`) |
| `StopPb`, `EmergencyOk` | `BOOL` | Contactos normalmente fechados (`NC`); `TRUE` em operação segura, `FALSE` para parar/entrar em falha |
| `EntrySensor`, `ExitSensor` | `BOOL` | Sensores de entrada/saída (`R_TRIG`); geram 1 contagem por pulso mesmo quando mantidos ativos |
| `BatchTarget` | `DINT` | Meta `PV` do `CTUD`; ao ser atingida para `Motor1`, acende `AlarmLight` e incrementa `TotalBatches` |
| `State` | `DINT` | `0 = Idle`, `1 = Running`, `2 = BatchFull`, `3 = Fault` |
| `Motor1`, `Motor2` | `BOOL` | `Motor1` liga apenas em `Running`; `Motor2` escoa em `Running`/`BatchFull` enquanto `NOT BeltEmpty` |
| `GreenLight`, `RedLight`, `AlarmLight` | `BOOL` | Sinalização mutuamente consistente para marcha, paragem/falha e lote cheio/emergência |
| `ActiveParts`, `BatchFull`, `BeltEmpty`, `CompletedBatches` | `DINT`, `BOOL` | Telemetria de `StorageCnt` (`.CV`, `.QU`, `.QD`) e `TotalBatches.CV` |

- **Continuidade:** preserva a máquina de estados, a contagem por flanco único, a proteção contra subcontagem negativa e a reposição após emergência de [CPP-012](../../cpp/CPP-012/README.md) e [MPY-012](../../micropython/MPY-012/README.md).

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) contém 48
varrimentos em seis cenários (`nominal_batch_and_discharge`,
`prolonged_sensor_single_count`, `batch_full_pause_and_resume`,
`stop_and_restart_preserves_count`, `emergency_stop_and_reset` e
`empty_belt_exit_guard`).

```sh
python3 docs/scripts/st/oracles/run_012.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_012_conveyor
python3 docs/scripts/st/oracles/run_012.py
```

### Fronteiras registadas para a 4.2/4.3

- Como no `ST-005`, a biblioteca padrão do RuSTy (`counters.st`) define `CTU` e
  `CTUD` com `PV`/`CV : INT` (vs. `DINT` no DendriForge), pelo que `run_012.py`
  liga a compilação nativa a blocos `R_TRIG`, `CTU` e `CTUD` conformes a `DINT`.
