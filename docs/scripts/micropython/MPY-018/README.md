# MPY-018 · Célula Híbrida PLC–MCU por Modbus TCP

| Ficheiro / Módulo | Perfil |
|---|---|
| [mbap.py](modbus_cell/mbap.py) | Cabeçalho MBAP de 7 bytes (*Big-Endian*), gestão de `TxID` (`1..65535 -> 1`) e PDUs `0x03`/`0x06`/`0x10` |
| [transport.py](modbus_cell/transport.py) | Abstração de *socket* (`BaseTransport` / `TcpSocketTransport`) com interface não bloqueante |
| [sync_client.py](modbus_cell/sync_client.py) | Máquina de estados de sincronização usando `import modbus_cell.mbap as mbap` e `from modbus_cell.transport import BaseTransport as Transport` |
| [mpy-018-modbus-tcp-cell.py](mpy-018-modbus-tcp-cell.py) | Adaptador de placa (`MODBUS_PORT = 502`, `UNIT_ID = 1`) com ciclo não bloqueante |

## Gestão de `TxID`, *stale frames* e reconexão

- **Descarte de *stale frames*:** em `WAIT_RESPONSE`, qualquer resposta cujo `TxID != expected_tx_id`, `Protocol ID != 0x0000` ou `Unit ID != 0x01` é descartada incrementando `stale_frame_count` sem alterar os registos locais, mantendo o pedido pendente ativo.
- ***Timeout* e modo seguro:** após `MAX_TIMEOUTS = 3` falhas consecutivas de `RESPONSE_TIMEOUT_MS = 1000`, encerra a ligação, força `PLC_CMD_WORD = 0` (`STOP`), ativa `COMM_LOST_SAFE` (`0x0004`) e passa para `RECONNECT_WAIT`.
- **Reconexão e sincronização obrigatória:** após `RECONNECT_DELAY_MS = 2000` sem bloqueio, restabelece a ligação e executa obrigatoriamente uma leitura `0x03` (`0x0000..0x0002`) antes de reativar a operação local e retomar a alternância `0x03` / `0x10` a cada `250 ms`.
- O cliente remonta tramas fragmentadas entre leituras TCP e separa tramas recebidas juntas. Encerra a ligação em caso de EOF ou comprimento MBAP fora de `2..254`. O transporte guarda escritas parciais e a tentativa de ligação tem um prazo de `1000 ms`.
- O perfil de placa pressupõe uma interface de rede ativa. Passe o endereço e a porta do PLC a `setup(host=..., port=...)`. O oráculo fornece um transporte local em memória.

## Verificação

O oráculo verifica os imports com alias, o codec MBAP, o rollover de `TxID`, a remontagem de tramas, o descarte de respostas antigas, o comprimento inválido e os prazos de resposta e de ligação. Também cobre a leitura obrigatória após a reconexão e a alternância `0x03`/`0x10`. [Oráculo de host](../oracles/mpy-018.py) · [Procedimento do banco](../README.md#execução-dos-casos)

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
