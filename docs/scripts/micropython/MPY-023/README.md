# MPY-023 · Consola de diagnóstico UART

A consola partilha o protocolo de bancada do CPP-023. Exercita literais
raw, Unicode, f-strings, aspas triplas, concatenação e respostas binárias
com `NUL` embebido. [Caso CPP-023](../../cpp/CPP-023/README.md)

| Ficheiro | Perfil |
|---|---|
| [uart_diag_core.py](uart_diag_core.py) | MCU-agnostic. Recebe um byte de cada vez em `feed_byte()` e devolve uma resposta em `bytes` quando termina uma linha |
| [mpy-023-uart-diag-console.py](mpy-023-uart-diag-console.py) | Raspberry Pi Pico. UART0 a `9600 8N1`, indicadores GPIO e pontos de entrada `setup()` e `loop()` |

## Comandos

| Comando | Resposta ou efeito |
|---|---|
| Linha vazia | Prompt `> ` |
| `HELP` | Banner, lista de comandos e caminho de exemplo em 90 bytes |
| `RAW` | `A\nB\|C\tD\|E\"F` com as barras invertidas literais e terminador CRLF |
| `UTF8` | `café 25°C 10Ω` em UTF-8, seguido de CRLF |
| `ESC` | Sequência de 16 bytes com escapes ANSI e caracteres de controlo |
| `ENC` | `ENC:41,00B0,000003A9,005A` seguido de CRLF |
| `BIN` | Seis bytes `AA 00 FF 80 00 55` |
| `INFO` | `V=3300mV ERR=0 MODE=1 OFF=12` ao arrancar, seguido de CRLF |
| `SET <mV>` | Atualiza o valor de diagnóstico e limpa o erro. Aceita de um a cinco dígitos decimais ASCII entre `0` e `5000` |
| `CLR` | Responde `OK:CLR` com CRLF e limpa o erro |

Os comandos distinguem maiúsculas de minúsculas. Um comando desconhecido
devolve `ERR:UNKNOWN` e estado `1`. Uma linha acima de 32 bytes é descartada
até ao terminador e devolve `ERR:OVERFLOW` e estado `2`. Um argumento inválido
de `SET` preserva o valor de diagnóstico e devolve `ERR:ARG` e estado `3`.
As três respostas terminam em CRLF.

`CR`, `LF` e `CRLF` terminam linhas. `CRLF` conta uma vez mesmo quando
chega em leituras separadas. `Backspace` (`08`) e `DEL` (`7F`) apagam o
byte anterior de uma linha ainda dentro do limite.

## Perfil Pico

| Sinal | Pino |
|---|---|
| UART0 TX e RX | GP0 e GP1 |
| Indicador de estado | GP15 |
| Indicador de erro (`ERR != 0`) | GP16 |

O perfil interpreta até 32 bytes de entrada por varrimento. Se a UART
aceitar só parte de uma resposta, guarda os bytes restantes e retoma a
escrita antes de processar o comando seguinte. `loop()` devolve o número
de bytes aceites pela UART nesse varrimento.

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-023.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
MICROPYPATH="$PWD/docs/scripts/micropython/MPY-023" micropython docs/scripts/micropython/oracles/mpy-023.py
```

O oráculo compara os bytes de todas as respostas e cobre terminadores
fragmentados, edição, limite de 32 bytes, recuperação após excesso,
escritas parciais e a integridade de comandos pendentes. O núcleo
executa diretamente no port Unix do MicroPython 1.29.0 com Unicode.
O perfil Pico foi verificado no mesmo runtime com UART e GPIO simulados.
Num traço comum, os 390 bytes de resposta coincidiram com o CPP-023.
[Oráculo do MPY-023](../oracles/mpy-023.py) · [Procedimento do banco](../README.md#execução-dos-casos)

A importação modular para ASL devolveu `ERR_UNSUPPORTED_CAPABILITY` para
os literais `bytes`. A ida e volta cruzada via ASL fica pendente.
