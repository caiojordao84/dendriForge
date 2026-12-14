# ST-004 · Arranque estrela-triângulo

O controlador gere o arranque estrela-triângulo de um motor trifásico com
tempo morto explícito entre contactores, buzina de aviso de arranque em
pulso (`TP`), comutação estrela-tempo-morto-triângulo com atrasos à
ativação (`TON`), ventilação pós-paragem (`TOF`), paragem de emergência e
cancelamento a meio do ciclo. O núcleo usa entradas lógicas e presets em
`TIME` para ensaiar as seis vistas sobre o mesmo traço sem placa.

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/star-delta.decl.st.inc) · [Implementação](st/star-delta.body.st.inc) · [Fonte composta](st/star-delta.st) |
| LD | [Rede Ladder](ld/star-delta.ladder) com 12 linhas, caixas `FB TP`/`TON`/`TOF`, contactos de exclusão e `CopyTime` para `.ET` |
| FBD | [PLCopen XML 2.01](fbd/star-delta.xml) com instâncias `HornTimer`, `StarTimer`, `DeltaTimer` e `FanTimer` e portas `.Q`/`.ET` |
| SFC | [Carta SFC](sfc/star-delta.sfc) com etapas `Idle`, `Star`, `DeadPhase` e `Delta` e transições exclusivas |
| CFC | [Diagrama editável em draw.io](cfc/star-delta.drawio) com instâncias persistentes de temporizadores e ordem explícita |
| GRAFCET | [Especificação editável em draw.io](grafcet/star-delta.drawio) com três faixas paralelas IEC 60848 (`M_*`, `H_*`, `F_*`) declarativas |

## Contrato de varrimento

| Símbolo | Tipo | Contrato |
|---|---|---|
| `StartCmd` | `BOOL` | Pedido de marcha do motor enquanto verdadeiro |
| `EmergencyOk` | `BOOL` | Contacto NC de emergência (`TRUE` em operação normal; `FALSE` corta de imediato) |
| `HornTime` | `TIME` | Duração do pulso de aviso `TP` (`>= T#0ms`) |
| `StarTime` | `TIME` | Duração da fase estrela (`> T#0ms`) |
| `DeadTime` | `TIME` | Intervalo morto entre abertura de estrela e fecho de triângulo (`> T#0ms`) |
| `FanTime` | `TIME` | Tempo de pós-ventilação `TOF` após paragem de `MainContactor` (`>= T#0ms`) |
| `MainContactor` | `BOOL` | Contactor de linha (KM1) |
| `StarContactor` | `BOOL` | Contactor de estrela (KM2), sempre exclusivo em relação a `DeltaContactor` |
| `DeltaContactor` | `BOOL` | Contactor de triângulo (KM3), só fecha após `StarTime + DeadTime` com `StarContactor = FALSE` |
| `WarningHorn` | `BOOL` | Saída `Q` do pulso `TP` (não re-disparável enquanto ativo; conclui o pulso mesmo se `StartCmd` cair) |
| `CoolingFan` | `BOOL` | Saída `Q` do `TOF` (liga com `MainContactor` e retarda a paragem em `FanTime`) |
| `HornElapsed`, `StarElapsed`, `DeltaElapsed`, `FanElapsed` | `TIME` | Campos `.ET` dos quatro temporizadores |

- **Exclusão mútua e comutação com tempo morto:** durante `0 <= t < StarTime`, ligam `MainContactor` e `StarContactor`. Entre `StarTime` e `StarTime + DeadTime`, `StarContactor` abre antes de `DeltaContactor` fechar (`StarContactor AND DeltaContactor = FALSE` em todos os varrimentos).
- **Cancelamento e emergência:** se `StartCmd` ou `EmergencyOk` cair durante estrela ou tempo morto, os três contactores abrem no mesmo varrimento e `StarTimer`/`DeltaTimer` reiniciam (`ET = 0`). `WarningHorn` (`TP`) conclui o pulso em curso e não re-dispara caso `StartCmd` regresse antes do fim; `CoolingFan` (`TOF`) conta `FanTime` após a paragem e cancela o desligamento se `MainContactor` voltar a ligar antes do fim.
- **Presets inválidos:** `StarTime <= 0` ou `DeadTime <= 0` impedem o arranque. `HornTime = 0` suprime a buzina mantendo o arranque; `FanTime = 0` desliga o ventilador imediatamente ao parar `MainContactor`.
- **Continuidade:** exercita os mesmos três temporizadores IEC e política de cancelamento/não re-disparo de [CPP-004](../../cpp/CPP-004/README.md) e [MPY-004](../../micropython/MPY-004/README.md) em escala industrial trifásica.

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) tem 52 varrimentos
em seis cenários: arranque nominal completo, cancelamento em estrela durante o pulso,
cancelamento em tempo morto com rearranque, emergência em triângulo, tentativa de
re-disparo de `TP` com cancelamento de `TOF` e presets inválidos ou auxiliares nulos.

```sh
python3 docs/scripts/st/oracles/run_004.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_004_star_delta
python3 docs/scripts/st/oracles/run_004.py
```

O teste Rust valida `ST`, `LD`, a projeção `LD -> ST` e `SFC` na VM após reabertura em
ASL TOML 0.0.1. O [oráculo Python](../oracles/run_004.py) verifica a invariante de exclusão
no traço, valida o XML FBD contra `tc6_xml_v201.xsd` quando `--tc6-schema` for indicado,
confere a tipagem no RuSTy 1.0.8 com `timers.st` oficial, compila e executa `ST` e `LD -> ST`
com relógio virtual determinístico, e executa diretamente FBD, CFC e GRAFCET sobre os
mesmos 52 varrimentos.

### Fronteiras registadas para a 4.2/4.3

- Os blocos `TON` e `TOF` da VM (`dendri-vm`) acumulam `dt` já no varrimento em que `IN`
  muda se `dt > 0` (ao contrário de `TP`, que rastreia flanco interno). Por isso, [trace.csv](trace.csv)
  amostra as transições de `StartCmd` e `EmergencyOk` com `dt = 0` para manter equivalência
  exata com IEC 61131-3 em todas as vistas.
- A biblioteca padrão compilada do RuSTy (`libiec61131std.a`) lê tempo real de relógio
  (`std::time::Instant::now`). Por isso, `run_004.py` valida a conformidade de tipos contra
  `timers.st` com `plc --check` e liga a execução nativa a um par `TON`/`TOF`/`TP` de
  relógio virtual para verificar os 52 varrimentos sem depender de atrasos reais.
- Na carta [star-delta.sfc](sfc/star-delta.sfc), a etapa de tempo morto foi nomeada
  `DeadPhase` porque nomeá-la `DeadTime` colide com a variável global `DeadTime : TIME` no
  resolução de nomes atual do validador.
- A projeção `SFC -> ST` continua a emitir as variáveis de estado de etapa (`sfc_step_*`)
  em `VAR` local de `OB_MAIN`, que a VM reinicializa entre varrimentos (mesma fronteira
  documentada no [ST-001](../ST-001/README.md#divergência-registada-para-a-42)).
