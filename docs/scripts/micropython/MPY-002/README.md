# MPY-002 · Telemetria binária de encoder incremental

| Ficheiro | Perfil |
|---|---|
| [encoder_core.py](encoder_core.py) | MCU-agnostic. Recebe o nível de B a cada flanco ascendente de A e gera tramas sem dependências de GPIO ou UART |
| [mpy-002-encoder-telemetry.py](mpy-002-encoder-telemetry.py) | Raspberry Pi Pico. Liga o descodificador a `machine.Pin` e `machine.UART` |

## Contagem e telemetria

O descodificador conta em quadratura 1x. Um flanco ascendente em A soma 1
se B estiver em nível baixo e subtrai 1 se estiver em nível alto. A posição
satura entre −10 000 e +10 000. A marca de saturação indica um flanco que
tentou ultrapassar o limite. O sentido e a posição são publicados juntos
num único inteiro pequeno, que o ciclo principal lê antes de montar a trama.

O adaptador do Pico regista uma interrupção de hardware em A. O callback
lê B e atualiza o contador. A montagem da trama e a transmissão ficam no
ciclo principal. A primeira amostragem ocorre após 50 ms. Se a UART
aceitar só parte de uma trama, o próximo ciclo tenta enviar os bytes
restantes antes de criar outra. [Callbacks de interrupção](https://docs.micropython.org/en/v1.29.0/reference/isr_rules.html) · [UART.write](https://docs.micropython.org/en/v1.29.0/library/machine.UART.html#machine.UART.write)

## Pinagem e formato da trama

| Sinal | Raspberry Pi Pico |
|---|---|
| Encoder A | GP14, entrada com pull-up e IRQ no flanco ascendente |
| Encoder B | GP15, entrada com pull-up |
| UART0 | GP0 (TX), GP1 (RX), 115 200 baud |

| Bytes | Campo |
|---|---|
| 0–1 | Cabeçalho `0xAA_55` |
| 2–3 | Posição de 16 bits com sinal, big-endian. −2 é `FF FE` |
| 4 | Status com máscara `0o0_7`. Bit 0 saturação superior, bit 1 saturação inferior, bit 2 último flanco incremental |
| 5 | XOR dos cinco bytes anteriores |

As constantes usam quatro bases com separadores de dígitos, incluindo
`10_000`, `0xAA_55`, `0b0000_0001` e `0o0_7`. A trama usa
`struct.pack(">HhBB", ...)` e tem seis bytes.

## Verificação

O [oráculo de host](../oracles/mpy-002.py) verifica os dois sentidos, os
limites e a inversão após saturação, o nível de B por flanco, os bytes
exatos e o checksum. Também exercita a mudança de volta do relógio e a
retoma de uma escrita parcial com uma amostra mais recente à espera.
Para executar os testes ou carregar o caso numa placa, siga o
[procedimento do banco](../README.md#execução-dos-casos).

O `mpy-cross` 1.29.0 compila os dois ficheiros. O parser do dendriForge
ainda rejeita a fatia `_pending_frame[_sent_bytes:]` na importação modular.
O módulo portátil isolado falha a comparação `LOSSLESS_ASL`.

[Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
