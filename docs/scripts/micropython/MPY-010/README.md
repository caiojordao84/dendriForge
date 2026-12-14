# MPY-010 · OLED I²C/SPI em duas configurações

| Ficheiro | Perfil |
|---|---|
| [oled_core.py](oled_core.py) | MCU-agnostic. `Protocol` `OledTransport`, *framebuffer* `bytearray(1024)` com *slices* `memoryview` de 128 bytes por página, máscara de páginas sujas e guardas `None` |
| [mpy-010-oled-i2c.py](mpy-010-oled-i2c.py) | Perfil I²C (`I2C0` a `400_000 Hz`, `SCL = GP5`, `SDA = GP4`, endereço `0x3C`, prefixos `0x00`/`0x40`) |
| [mpy-010-oled-spi.py](mpy-010-oled-spi.py) | Perfil SPI (`SPI0` modo 0 a `4_000_000 Hz`, `DC = GP16`, `CS = GP17`, `SCK = GP18`, `MOSI = GP19`) |

## Transporte polimórfico e páginas sujas

- **Contrato `OledTransport` (`Protocol`):** `OledDisplay` aceita qualquer transporte com `send_cmd(cmd)` e `send_data(data)`, desacoplando a lógica do barramento.
- **Buffer e `memoryview`:** `page_region(page)` devolve `None` fora de `0..7` ou uma vista `memoryview` de 128 colunas sem cópia sobre o `bytearray(1024)`.
- A inicialização prepara o SSD1306 de 128×64 com endereçamento horizontal e bomba de carga interna. [SSD1306](https://www.mouser.com/datasheet/2/813/SSD1306-3401599.pdf)
- `refresh()` envia as janelas e os dados apenas das páginas em `dirty_page_mask`. Uma falha mantém a página pendente, e o perfil SPI repõe `CS` em alto. Uma limpeza de página também fica pendente até ao envio.

## Verificação

O oráculo verifica `Protocol`, `Ellipsis`, `None`, `bytearray` e `memoryview`, compara os framebuffers dos dois perfis e valida os bytes de inicialização e o refrescamento de páginas. Também verifica a recuperação após escrita curta em I²C, a reposição de `CS` após falha SPI e a janela de `1000 ms` através do rollover. [Oráculo de host](../oracles/mpy-010.py) · [Procedimento do banco](../README.md#execução-dos-casos)

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
