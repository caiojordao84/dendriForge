# ST-019 · Elevador industrial de carga de seis pisos

O `board_id` é `freight_elevator`. A cabina inicia no Piso `5`, com `SafetyBrake = TRUE` e sem destino. O Piso `0` é uma zona subterrânea restrita. O núcleo reproduz o ciclo de porta, travão, tração e falhas descrito em [CPP-019](../../cpp/CPP-019/README.md) e [MPY-019](../../micropython/MPY-019/README.md).

## Fila, acesso e sequência

`Queue[0..7]` é um buffer circular real: `QueueHead`, `QueueTail` e `QueueCount` avançam módulo `8`. Só são aceites pisos `0..5`. Uma chamada repetida na fila, igual ao destino ativo, ou igual ao piso atual não cria nova entrada. A chamada ao Piso `0` exige `CallFromCabin`, `CabinKey1` e `CabinKey2`; retirar qualquer chave cancela o pedido pendente antes da partida. Uma viagem já iniciada termina no destino autorizado.

| `State` | Etapa | Ação principal |
|---|---|---|
| `0` | Espera | Seleciona o primeiro pedido FIFO com porta segura |
| `1` | Viagem | Liberta o travão e comanda uma única direção |
| `2` | Abertura | Desliga a tração, aplica o travão e abre a porta |
| `3` | Permanência | Conta `1000 ms` após confirmação de porta aberta |
| `4` | Fecho | Fecha e tranca; obstrução regressa à abertura no mesmo varrimento |
| `5` | Falha | Corta tração e comandos de porta; descarta destino e fila |

A tração exige `DoorClosed`, `DoorLocked`, ausência de obstrução, `SafetyBrake = FALSE`, `MainsPowerOK` e `EmergencyStop`. `MotorUp` e `MotorDown` são mutuamente exclusivos. Abertura ou destrancamento sem ciclo de porta autorizado retém `ForcedDoorAlarm` e aplica o travão. Falha de alimentação corta também os comandos de porta e retém `PowerFailLight`; uma falha de emergência tem o mesmo bloqueio de tração. A reposição requer um novo flanco de `ResetPB`, alimentação e emergência normais, alinhamento de piso e porta fechada, trancada e desobstruída.

O [traço](trace.csv) verifica FIFO, pedido duplicado e inválido, autorização/revogação do Piso `0`, travagem à chegada, permanência de `1000 ms`, reabertura por obstrução, porta forçada, falha de alimentação e reposição por flanco. `QueueSlots` mostra os oito lugares físicos do buffer após cada varrimento.

## Vistas e verificação

| Vista | Artefacto | Alcance |
|---|---|---|
| ST | [fonte composta](st/freight-elevator.st), [declarações](st/freight-elevator.decl.st.inc) e [corpo](st/freight-elevator.body.st.inc) | Núcleo executável, fila circular e traço completo no RuSTy |
| LD | [rede estrutural](ld/freight-elevator.ladder) e [PLCopen `<LD>`](ld/freight-elevator.xml) | Contactos de segurança, latches, comparações, temporização, comandos e lâmpadas em rungs; FC só para operações da fila |
| FBD | [rede PLCopen](fbd/freight-elevator.xml) | Blocos de fila, sequência de porta/viagem e intertravamento |
| SFC | [carta](sfc/freight-elevator.sfc) | Etapas de espera, viagem, abertura, permanência, fecho e falha |
| CFC | [diagrama](cfc/freight-elevator.drawio) | Ligações explícitas e realimentação |
| GRAFCET | [especificação](grafcet/freight-elevator.drawio) | Recetividades e situações estáveis do ciclo |

A [sonda isolada](st/probe_oop_interface_override.st) contém `INTERFACE`, `IMPLEMENTS`, `METHOD`, `OVERRIDE` e `FINAL`. O frontend atual rejeita a sonda em `METHOD PUBLIC OVERRIDE FINAL CanMove`; o núcleo mantém a fila e os intertravamentos executáveis. O oráculo executa o traço completo no ST nativo, valida o XML e confirma a ida e volta de ST, LD e SFC. Um varrimento de arranque em `BoardVm` foi verificado nas três vistas; a paridade integral dos diagramas e da carta com o traço permanece por verificar.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_019.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```
