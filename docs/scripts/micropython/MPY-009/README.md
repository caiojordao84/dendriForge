# MPY-009 · LCD I²C de instrumentação

| Ficheiro | Perfil |
|---|---|
| [lcd_core.py](lcd_core.py) | MCU-agnostic. Formatação 2×16, truncagem por fatias (`[:width]`), alinhamento `Left`/`Center`/`Right`, escapes (`\t`, `\r`, `\n`, `\x20`), concatenação de strings e pacotes `[RS \| backlight, dado]` |
| [mpy-009-lcd-i2c.py](mpy-009-lcd-i2c.py) | Adaptador para PCF8574 (`I2C0` a `100_000 Hz`, `SCL = GP5`, `SDA = GP4`, endereço `0x27`) com inicialização HD44780 e alternância de cabeçalho a cada `1000 ms` |

## Protocolo I²C e formatação 2×16

- O núcleo gera pares de flags e dados. O adaptador envia o nibble alto seguido do baixo, com `E` em baixo, alto e baixo para cada nibble. O mapeamento do módulo usa `P0 = RS`, `P1 = R/W` mantido em baixo, `P2 = E`, `P3 = backlight` e `P4..P7 = D4..D7`. [PCF8574](https://www.nxp.com/docs/en/data-sheet/PCF8574_PCF8574A.pdf)
- O arranque envia `0x3, 0x3, 0x3, 0x2` com as esperas de estabilização e depois configura o display em modo de quatro bits. A limpeza e o retorno à origem também aguardam a conclusão do comando. [HD44780U, arranque de quatro bits](https://cdn-shop.adafruit.com/datasheets/HD44780.pdf#page=46)
- `sanitize_lcd_text()` normaliza `\t`, `\r`, `\n` e `\\` em espaços e substitui caracteres fora do ASCII imprimível por `?`. `write_packets()` posiciona o cursor na DDRAM, corta o texto à capacidade restante e avança o cursor lógico para a linha seguinte quando preenche a atual.

## Verificação

O oráculo verifica o alinhamento, a truncagem e as escritas exatas no endereço `0x27`, incluindo o arranque, os pulsos de `E` e os endereços de linha. Também verifica a alternância a `1000 ms` através do rollover e a ausência de esperas no ciclo de demonstração. [Oráculo de host](../oracles/mpy-009.py) · [Procedimento do banco](../README.md#execução-dos-casos)

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
