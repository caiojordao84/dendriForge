# MPY-025 · Carro robô dual MCU com câmara e ultrassons

O ESP32 analisa o quadro da câmara e envia uma observação UART. O
Raspberry Pi Pico mede a distância frontal e controla os motores. O caso
usa o protocolo e a aritmética inteira do [CPP-025](../../cpp/CPP-025/README.md).

| Ficheiro | Perfil |
|---|---|
| [dual_mcu_core.py](dual_mcu_core.py) | MCU-agnostic. Perceção em cinzentos, publicação de observações, CRC-8 incremental, temporização de eco, EMA e controlo de tração |
| [mpy-025-pico-camera-car.py](mpy-025-pico-camera-car.py) | Pico. Lê a UART, captura as bordas do eco por interrupção e aplica os comandos aos motores |
| [mpy-025-esp32-camera-node.py](mpy-025-esp32-camera-node.py) | ESP32-WROVER. Recebe quadros de uma função de captura e publica as observações na UART |

## Ligação e movimento

A UART usa `9600 8N1`. Cada mensagem tem seis bytes, com início `A5`,
sequência `0..127`, validade `0` ou `1`, desvio somado a `63` e dois
nibbles do CRC-8. O CRC usa o polinómio `07` e inicial `00` sobre os
três bytes de sequência, validade e desvio. Uma sequência nova tem
avanço modular entre `1` e `63` em relação à última aceite.

O Pico arranca parado. Após duas observações válidas e uma distância
frontal válida superior a 250 mm, pode aplicar tração. O EMA usa peso de
1/4 para a nova amostra. Até 450 mm na leitura bruta ou filtrada reduz a
base PWM de 120 para 64. O desvio da faixa ajusta as duas rodas em
sentidos opostos.

Um eco inválido, distância bruta até 250 mm ou nova observação inválida
corta a tração. A distância caduca após 150 ms e a UART após 300 ms
sem sequência nova. CRC incorreto e sequências repetidas ou antigas
deixam o prazo correr. Depois de perder a ligação, o Pico volta a
exigir duas observações válidas.

## Perfil Pico

| Sinal | GPIO Pico |
|---|---|
| UART0 RX das observações | GP1, ligado ao TX GPIO4 do ESP32 |
| UART0 TX configurado | GP0 |
| Ultrassons Trigger / Echo | GP2 / GP3 |
| Direção / PWM esquerdo | GP4 / GP6 |
| Direção / PWM direito | GP7 / GP9 |
| Standby dos motores | GP10 |

O perfil dispara um pulso de 10 µs a cada 65 ms e faz a leitura de eco
por interrupção. Uma tentativa sem eco termina após 25 ms. Ligue o GND
dos MCUs em comum e use adaptação de nível no Echo de 5 V antes de o
ligar ao GPIO de 3,3 V do Pico. A direção e o PWM ligam às entradas
lógicas do driver dos motores. [HC-SR04](https://cdn.sparkfun.com/datasheets/Sensors/Proximity/HCSR04.pdf#page=2) · [Raspberry Pi Pico, limites GPIO](https://datasheets.raspberrypi.com/pico/pico-datasheet.pdf#page=19)

## Nó de câmara

Para usar o OV2640 do kit, o Pico pode receber dados diretamente do
[firmware da câmara do CPP-025](../../cpp/CPP-025/esp32/cpp-025-esp32-camera.cpp).
Para usar o publicador MicroPython, passe a `setup(capture)` a função
do driver que devolve `(pixels, largura, altura, instante_ms)` ou `None`.
O instante deve usar o mesmo relógio `time.ticks_ms()` do publicador.
Para um quadro de 160×120, `pixels` contém 19 200 bytes de cinzentos,
sem compressão, em ordem de linhas. O publicador recebe esses quadros
do driver ou de uma fonte simulada.

O núcleo amostra 12×6 pontos na metade inferior. A cada 100 ms pode
publicar uma observação nova. Uma imagem uniforme, um buffer incompleto
ou um quadro captado há mais de 150 ms produz uma observação inválida.
O perfil retoma as escritas UART parciais no varrimento seguinte.

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-025.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
MICROPYPATH="$PWD/docs/scripts/micropython/MPY-025" micropython docs/scripts/micropython/oracles/mpy-025.py
```

O oráculo reutiliza os cinco PGM do CPP-025. Verifica os desvios
`−34`, `0` e `+34`, as duas imagens inválidas, a trama de referência,
CRC, ressincronização, rollover, EMA e rearme. Os dois perfis executaram
no MicroPython 1.29.0 Unix com GPIO, UART e câmara simulados. A captura
física do OV2640 e a ligação entre as placas ficam por verificar.
[Oráculo do MPY-025](../oracles/mpy-025.py) · [Quadros de teste](../../cpp/CPP-025/frames/)

A importação modular para ASL devolveu `ERR_TOML_SYNTAX` nos dois
perfis. O primeiro diagnóstico registado foi `Comma` inesperado numa
expressão MicroPython. A conversão cruzada fica pendente.
