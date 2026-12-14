# ST-018 · Célula híbrida PLC–MCU por Modbus TCP

O `board_id` é `modbus_tcp_cell`. O núcleo representa um cliente PLC/MCU de uma célula de embalamento farmacêutico ligado ao servidor `192.168.1.10:502`, `Unit ID = 1`. O transporte TCP é injetado no ensaio através dos campos de resposta; a saída `TxFrame[0..18]` contém os bytes a enviar. O perfil lógico segue o mapa de [CPP-018](../../cpp/CPP-018/README.md). [MPY-018](../../micropython/MPY-018/README.md) usa um mapa de leitura e um período de consulta diferentes; aqui a leitura é `0x0010..0x0013` a cada `200 ms`, conforme o contrato desta célula.

## Mapa e ciclo de comunicação

| Operação | Endereços | Conteúdo |
|---|---|---|
| `0x03` | `0x0010..0x0013` | Estado, dose real, contagem de frascos e *heartbeat* do PLC |
| `0x10` | `0x0000..0x0002` | Palavra de comando, dose alvo e lote alvo |

Cada pedido tem cabeçalho MBAP de sete bytes, `Protocol ID = 0`, `Unit ID = 1` e `TxID` crescente em `1..65535`, com retorno de `65535` a `1`. A leitura usa comprimento MBAP `6` e quadro de `12` bytes; a escrita usa comprimento `13` e quadro de `19` bytes. A resposta só atualiza a telemetria se o `TxID`, o protocolo, a unidade, a função e o comprimento forem válidos. Um identificador ou cabeçalho fora de ordem incrementa `StaleFrames` sem encerrar o pedido pendente.

O estado `0` significa desligado, `1` sincronização e `2` operação. A primeira operação após cada ligação é uma leitura `0x03`; só depois é permitido enviar `0x10`. O período de consulta é `200 ms`, a espera da resposta termina aos `1000 ms`, três falhas consecutivas desligam a ligação, e a retentativa ocorre após `2000 ms`. A palavra de comando inclui `Run_Cmd` apenas com `RunSwitch` ativo e `EmergencyActive` falso; o bit de *heartbeat* alterna a cada escrita. A dose é limitada a `100..5000 mg` e o lote a `1..1000`. `LinkLossAlarm` indica ausência de operação sincronizada; `SyncOKLight`, `CellRunLight` e `PLCFaultLight` expõem respetivamente sincronização, marcha confirmada e emergência/falha do PLC.

## Entradas, saídas e traço

O transporte de ensaio fornece `LinkCarrier`, `NowMs`, `ResponseReady`, `ResponseTxID`, `ResponseProtocolID`, `ResponseUnitID`, `ResponseFunction`, `ResponseLength`, os campos da leitura e o eco da escrita. `RunSwitch`, `ResetPB`, `DoseSetpoint` e `BatchTarget` são comandos locais. `TxReady` assinala um único varrimento de envio; `TxFrameLength` e `TxFrame` permitem comparar todos os bytes. O [traço](trace.csv) cobre sincronização, resposta antiga, protocolo e unidade errados, emergência, três *timeouts*, reconexão, limites da receita, alternância do *heartbeat* e retorno de `TxID` a `1`.

## Vistas e verificação

| Vista | Artefacto | Alcance |
|---|---|---|
| ST | [fonte composta](st/modbus-tcp-cell.st), [declarações](st/modbus-tcp-cell.decl.st.inc) e [corpo](st/modbus-tcp-cell.body.st.inc) | Núcleo executável; traço completo no RuSTy e arranque no `BoardVm` |
| LD | [rede estrutural](ld/modbus-tcp-cell.ladder) e [PLCopen `<LD>`](ld/modbus-tcp-cell.xml) | Contactos, comparações, contadores, memórias, intertravamentos e lâmpadas em rungs; FC apenas para MBAP e palavra de comando |
| FBD | [rede PLCopen](fbd/modbus-tcp-cell.xml) | Blocos separados para validação MBAP, supervisão da ligação, intertravamento, codificação e indicadores |
| SFC | [carta](sfc/modbus-tcp-cell.sfc) | Etapas `Disconnected`, `Syncing` e `Online`; ações sobre variáveis globais |
| CFC | [diagrama](cfc/modbus-tcp-cell.drawio) | Topologia editável, ligações e realimentação |
| GRAFCET | [especificação](grafcet/modbus-tcp-cell.drawio) | Transições de ligação, sincronização e perda |

A [sonda isolada](st/probe_namespace_using.st) exercita `NAMESPACE`/`END_NAMESPACE` e `USING` sem introduzir essas construções no núcleo. O oráculo executa o traço completo no ST nativo e valida os formatos das cinco vistas. O arranque de um varrimento em `BoardVm` foi verificado para ST, LD e SFC; os diagramas FBD/CFC e a carta SFC representam os subsistemas e a sequência, sem comparação integral de traço entre vistas.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_018.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```
