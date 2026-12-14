# ST-017 · Controlo de nível em reservatório ou silo portuário

O `board_id` é `level_control`. O cenário separa as duas variantes industriais através de `PlantVariant`: o **reservatório químico/alimentar** (`PlantVariant = 0`, continuidade com [CPP-017](../../cpp/CPP-017/README.md)) e o **silo de grãos portuário** (`PlantVariant = 1`, continuidade com [MPY-017](../../micropython/MPY-017/README.md)). O núcleo usa funções dedicadas com `RETURN` antecipado (`DetectSensorFault`, `EvaluateReservoirNext`, `EvaluateSiloNext`, `SafeFillCmd`, `SafePurgeCmd`), banda morta de histerese, exclusão mútua estrita entre enchimento e purga, deteção de bóias contraditórias e silenciamento do alarme sonoro.

## Variantes, estados e segurança

| Variante / Estado (`State`) | Significado | Comportamento principal |
|---|---|---|
| `0` (`STOPPED`) | Parado (reservatório) | Válvulas fechadas até flanco/ordem `StartPb` com `StopPb = TRUE` |
| `1` (`FILLING`) | A encher | `FillCmd = TRUE`, `PurgeCmd = FALSE`, `FillLight = TRUE` |
| `2` (`HOLDING`) | Banda estável | Retenção na banda morta; `LevelOkLight = TRUE` sem alarme ativo |
| `3` (`PURGING`) | Purga / descarte | `PurgeCmd = TRUE`, `FillCmd = FALSE`, `AlarmLight = TRUE`, `Buzzer` ativo |
| `4` (`FAULT_SENSOR`) | Falha de sensor retida | Bóias contraditórias ou `LevelPercent` fora de `0..100`; exige normalização + `ResetPb` |
| `5` (`FAULT_EMERGENCY`) | Emergência (`EmergencyOk = FALSE`) | Prioridade máxima; corta válvulas e exige reposição + `ResetPb` |

- **Reservatório (`PlantVariant = 0`):** perfil padrão `25% / 75% / 90%` (`HighCapacity = FALSE`) ou alta capacidade `35% / 85% / 92%` (`HighCapacity = TRUE`). A purga permanece ativa até `LevelPercent <= HighTh` e `SensorCrit = FALSE`.
- **Silo (`PlantVariant = 1`):** opera sobre os três sensores discretos `(SensorLow, SensorHigh, SensorCrit)`, aceitando apenas as `4` combinações fisicamente consistentes (`(F,F,F)`, `(T,F,F)`, `(T,T,F)`, `(T,T,T)`) e retendo `FAULT_SENSOR` nas outras `4`. A purga crítica mantém-se até `SensorCrit = FALSE` e `SensorHigh = FALSE`, podendo ser inibida com `EnablePurge = FALSE` sem perder o alarme crítico.
- **Exclusão mútua e silenciamento:** `SafeFillCmd` e `SafePurgeCmd` garantem `NOT (FillCmd AND PurgeCmd)` em todos os varrimentos; `SilencePb` silencia apenas `Buzzer` mantendo `AlarmLight` e rearmando o som sempre que surge nova classe de alarme.

## I/O lógico e traço

| Entrada em `VAR_GLOBAL` | Tipo | Saída em `VAR_GLOBAL` | Tipo |
|---|---|---|---|
| `PlantVariant`, `LevelPercent` | `DINT` | `State` | `DINT` |
| `StartPb`, `StopPb`, `EmergencyOk`, `ResetPb`, `SilencePb` | `BOOL` | `FillCmd`, `PurgeCmd` | `BOOL` |
| `HighCapacity`, `EnablePurge` | `BOOL` | `FillLight`, `LevelOkLight`, `AlarmLight`, `Buzzer` | `BOOL` |
| `SensorLow`, `SensorHigh`, `SensorCrit` | `BOOL` | `FaultLatched`, `BuzzerMuted` | `BOOL` |

O [traço de referência](trace.csv) testa `5` cenários distintos separando os dois equipamentos: `reservoir_default_hysteresis`, `reservoir_high_cap_and_discard`, `reservoir_sensor_and_estop`, `silo_all_8_float_states` (tabela exaustiva das 8 combinações de bóias) e `silo_hysteresis_purge_mute`.

## Vistas e verificação

| Vista | Artefacto | Verificação |
|---|---|---|
| ST | [level-control.st](st/level-control.st), [declarações](st/level-control.decl.st.inc), [corpo](st/level-control.body.st.inc) | Roundtrip, RuSTy nativo e `BoardVm` |
| LD | [level-control.ladder](ld/level-control.ladder) e [level-control.xml](ld/level-control.xml) | `29` rungs nativos em `NETWORK OB_MAIN` (flancos, bóias contraditórias, retenção de falha, intertravamento e silenciamento), PLCopen TC6 `<LD>`, roundtrip e `LD → ST` |
| FBD | [level-control.xml](fbd/level-control.xml) | PLCopen TC6 (`tc6_xml_v201.xsd`) e execução da rede |
| SFC | [level-control.sfc](sfc/level-control.sfc) | `SFC_CHART OB_MAIN` com etapas `Stopped`/`Filling`/`Holding`/`Purging`/`Faulted`, roundtrip e `BoardVm` |
| CFC | [level-control.drawio](cfc/level-control.drawio) | Diagrama editável e ordem de execução |
| GRAFCET | [level-control.drawio](grafcet/level-control.drawio) | Situações estáveis por varrimento |

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_017.py --compose
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_017.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```
