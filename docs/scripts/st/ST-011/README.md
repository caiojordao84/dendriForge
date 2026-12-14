# ST-011 · Termóstato de câmara frigorífica

O controlador regula uma câmara frigorífica em décimos de grau Celsius
(`TempTenths`), utilizando `VAR CONSTANT`, operadores relacionais (`<`, `<=`,
`>=`, `<>`), histerese de banda morta (`2.0..8.0 °C`), deteção de falha do
sensor PT100 (`<-40.0 °C` ou `>80.0 °C`) e duas proteções `TON`: intervalo
mínimo após paragem (`RestartGuard`, `T#3000ms`) e bloqueio por marcha contínua
excessiva (`MaxRunGuard`, `T#10000ms`).

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/cold-room.decl.st.inc) · [Implementação](st/cold-room.body.st.inc) · [Fonte composta](st/cold-room.st) |
| LD | [Rede Ladder](ld/cold-room.ladder) com 12 linhas, blocos `FB TON` (`RestartGuard`, `MaxRunGuard`) e `STRUCTURED_POU` para as funções puras |
| FBD | [PLCopen XML 2.01](fbd/cold-room.xml) com instâncias `RestartGuard`/`MaxRunGuard` e funções ST embutidas |
| SFC | [Carta SFC](sfc/cold-room.sfc) com etapas `Standby`, `IdleOff`, `Cooling` e `Faulted` |
| CFC | [Diagrama editável em draw.io](cfc/cold-room.drawio) com realimentação explícita para `CompressorOn`, `HadRun`, `RunLockout` e `FaultCount` |
| GRAFCET | [Especificação editável em draw.io](grafcet/cold-room.drawio) equivalente em etapas `Standby`, `IdleOff`, `Cooling` e `Faulted` |

## Contrato de varrimento

| Símbolo | Tipo | Contrato |
|---|---|---|
| `Enable` | `BOOL` | Ativa a câmara; em `FALSE`, desliga o compressor e limpa `RunLockout`, `HadRun` e temporizadores |
| `TempTenths` | `DINT` | Temperatura em décimos de °C; válido em `[-400..800]` (`-40.0..80.0 °C`) |
| `FaultReset` | `BOOL` | Limpa `RunLockout` quando o sensor estiver válido |
| `CompressorOn` | `BOOL` | Liga a `>= 80` (`8.0 °C`), desliga a `<= 20` (`2.0 °C`), retém em `(20..80)` |
| `SensorFault`, `FaultCount` | `BOOL`, `DINT` | Sinalizam PT100 fora de `[-400..800]` e contam flancos distintos de avaria |
| `RestartBlocked`, `OffElapsed` | `BOOL`, `TIME` | Impedem rearranque antes de `T#3000ms` desligado após uma marcha |
| `RunLockout`, `RunElapsed` | `BOOL`, `TIME` | Bloqueiam o compressor ao atingir `T#10000ms` contínuos até `FaultReset` |

- **Continuidade:** espelha a banda morta, proteção contra ciclos curtos, limite máximo contínuo e corte imediato por falha de sensor de [CPP-011](../../cpp/CPP-011/README.md) e [MPY-011](../../micropython/MPY-011/README.md).

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) contém 47
varrimentos em seis cenários (`disabled_standby`, `deadband_hysteresis`,
`min_off_restart_guard`, `pt100_sensor_fault_and_recovery`,
`max_run_lockout_and_reset` e `disable_clears_lockout_and_timers`). Tal como no
`ST-004`, os flancos de `CompressorOn` incluem um varrimento de amostragem
imediata com `dt = 0` para manter equivalência exata entre o `TON` da `BoardVm`
e a semântica IEC no RuSTy.

```sh
python3 docs/scripts/st/oracles/run_011.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_011_cold_room
python3 docs/scripts/st/oracles/run_011.py
```
