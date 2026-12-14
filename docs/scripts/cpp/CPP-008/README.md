# CPP-008 · Matriz LED 8×8 em SPI com contagem decrescente

| Ficheiro | Perfil |
|---|---|
| [cpp-008-spi-led-matrix-countdown.cpp](cpp-008-spi-led-matrix-countdown.cpp) | MCU-agnostic, com relógio, GPIO e SPI fornecidos pelo HAL |
| [cpp-008-arduino-spi-led-matrix-countdown.cpp](cpp-008-arduino-spi-led-matrix-countdown.cpp) | Arduino Uno, com a biblioteca SPI do core e `micros()` |

## Protocolo e temporização

Cada transacção envia dois bytes com CS activo a nível baixo. O primeiro
é a máscara da linha, de `0x01` a `0x80`. O segundo guarda as oito colunas,
com a coluna esquerda no bit 7. A subida de CS aplica a linha e as colunas
em conjunto. O perfil do Uno usa D10 para CS, D11 para MOSI e D13 para SCK,
com SPI a 1 MHz, modo 0 e bit mais significativo primeiro. O periférico
de bancada recebe a máscara e as colunas como sinais activos a nível alto.

O primeiro envio é a linha 0 do dígito 9, com os bytes `01 3C`.
O intervalo nominal é de 2 ms por linha e 16 ms por quadro completo,
correspondendo a 62,5 Hz. A contagem avança a cada segundo de relógio.
O novo dígito é aplicado na próxima linha 0, mantendo o mesmo mapa de bits
nas oito linhas do quadro. Ao chegar a 0, mantém o dígito e continua
a refrescar. Um varrimento atrasado envia uma linha de cada vez e
retoma o intervalo nominal. Se o atraso atravessar mais de um segundo,
a contagem recupera o valor correspondente ao tempo decorrido no
início do quadro seguinte.

A fonte inclui a tabela bidimensional de glifos do rascunho, um vector de
linhas e uma trama de dois bytes. O empacotamento dos píxeis, os contadores
e a temporização exercitam `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`,
`<<=` e `>>=`.

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-008 docs/scripts/cpp/oracles/cpp-008.cc
/tmp/cpp-008
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O executável de host verifica os dois bytes de cada linha dos dez dígitos,
a ordem dos endereços, a cadência, a ausência de quadros mistos, o atraso
de varrimento e a passagem pelo rollover de `micros()`. O executor Uno
compila a variante com `-std=gnu++14` por causa dos separadores de dígitos e
observa os bytes emitidos pelo periférico SPI entre as bordas de CS.
Também verifica a configuração do SPI e o tempo entre quadros.
[Oráculo de host](../oracles/cpp-008.cc) · [Executor Uno](../oracles/check_uno.py)

No Uno emulado foram observados os dez glifos em ordem e intervalos de
**16,05 a 16,21 ms** entre quadros. O round-trip no dendriForge ficou
bloqueado nas duas variantes na segunda dimensão de `DIGIT_FONT[10][MATRIX_ROWS]`.
A validação via ASL fica pendente.
