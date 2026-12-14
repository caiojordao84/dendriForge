# CPP-025 · Carro robô dual MCU com câmara e ultrassons

O caso segue a divisão de trabalho do kit Elegoo V4.0. O Uno lê o HC-SR04
e controla os motores. O ESP32-WROVER capta imagens e envia observações
pela UART. O código e o protocolo do cenário são próprios. Os mapas de
pinos vieram do firmware oficial do Uno e do pacote da câmara WROVER V1.2,
que selecciona o perfil de pinos `M5STACK_WIDE`. [Firmware oficial Elegoo](https://github.com/elegooofficial/ELEGOO-Smart-Robot-Car-Kit-V4.0-New) · [Pacote oficial da câmara](https://github.com/elegooofficial/ELEGOO-Smart-Robot-Car-Kit-V4.0/blob/main/ESP32-WROVER-Camera.zip)

| Ficheiros | Papel |
|---|---|
| [Controlador portátil](core/controller.cpp) | Frescura das leituras, EMA em ponto fixo, decisão e PWM das duas rodas |
| [Percepção portátil](core/vision.cpp) | Amostragem de um quadro cinzento e cálculo do desvio da faixa |
| [Protocolo portátil](core/protocol.cpp) | Codificação e recepção incremental de mensagens com sequência e CRC |
| [Firmware Uno](uno/cpp-025-arduino-robot-motion.cpp) | UART, ultrassons com captura por interrupção e saída para o driver dos motores |
| [Firmware ESP32](esp32/cpp-025-esp32-camera.cpp) | Captura do OV2640, gestão do framebuffer e envio UART |
| [Quadros de teste](frames/) | Cinco imagens PGM sintéticas com resultados determinísticos |

## Comportamento

A câmara capta em escala de cinzentos, a 160×120, com um framebuffer.
O algoritmo amostra 12×6 pontos na metade inferior. A posição média dos
pontos escuros produz um desvio de −63 a +63. Imagens uniformes, buffers
incompletos e quadros com mais de 150 ms de idade geram uma observação
inválida. O nó tenta publicar com pelo menos 100 ms entre envios. A
aquisição da câmara decorre no ESP32, enquanto o Uno continua a tratar
as suas entradas. [API do driver da câmara](https://github.com/espressif/esp32-camera)

| Quadro PGM | Percepção esperada |
|---|---|
| `left.pgm` | Válida, desvio −34 |
| `center.pgm` | Válida, desvio 0 |
| `right.pgm` | Válida, desvio +34 |
| `blank.pgm`, `dark.pgm` | Inválida |

O Uno arranca em standby e exige duas observações válidas aceites e uma
distância frontal válida superior a 250 mm para mover. As distâncias
entram num EMA com peso de 1/4 para a nova amostra. Se a distância bruta
ou filtrada estiver até 450 mm, a base PWM desce de 120 para 64. O desvio
da imagem ajusta os dois lados em sentidos opostos. A distância bruta
até 250 mm, um eco inválido ou uma observação inválida param de imediato.

O Uno dispara o HC-SR04 com intervalo nominal de 65 ms, lê as bordas do eco
por interrupção e expira uma tentativa aos 25 ms. A candidatura a movimento
também expira após 150 ms sem uma distância válida ou 300 ms sem mensagem
de sequência nova. Após expirar a UART, duas novas observações válidas
permitem o rearme. [Ficha HC-SR04](https://cdn.sparkfun.com/datasheets/Sensors/Proximity/HCSR04.pdf#page=2)

## UART e pinos

A ligação usa 9600 baud, 8N1. A trama tem seis bytes.

| Byte | Conteúdo |
|---|---|
| 0 | Início `A5` |
| 1 | Sequência de 0 a 127, com retorno a 0 |
| 2 | Validade, 0 ou 1 |
| 3 | Desvio + 63. Uma observação inválida usa 63 |
| 4 e 5 | Nibbles alto e baixo do CRC-8 dos bytes 1 a 3, polinómio `07`, inicial `00` |

O receptor usa o delimitador para recuperar depois de uma trama incompleta.
Desde a última sequência aceite, um avanço modular entre 1 e 63 é novo.
CRC errado, repetições ou sequências antigas deixam o prazo da UART correr.
Por exemplo, a sequência 127 com leitura válida e desvio +34 produz
`A5 7F 01 61 01 05`.

| Função | Perfil de bancada |
|---|---|
| Observações | ESP32 UART2 TX GPIO4 → Uno RX D0 pela ligação do kit |
| PWM direito / esquerdo | Uno D5 / D6 |
| Direcção direita / esquerda | Uno D7 / D8 |
| Standby dos motores | Uno D3 |
| Trigger / Echo do HC-SR04 | Uno D13 / D12 |

## Testes

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
python3 -B docs/scripts/cpp/oracles/check_cpp025_esp32.py
```

O host passa os quadros PGM pela percepção, codificação UART e controlador.
Verifica também o CRC, a ressincronização após uma trama truncada, a
passagem de sequência 127 para 0, o rollover do relógio, o EMA e os prazos
de expiração. O Uno emulado recebe bytes pela UART e pulsos no pino Echo,
com asserções sobre o standby e os dois PWM. A câmara foi compilada para
`esp32:esp32:esp32wrover` com Arduino-ESP32 3.3.12. A captura física do
OV2640 e a ligação entre as duas placas ficam por verificar. [Oráculo de host](../oracles/cpp-025.cc) · [Executor Uno](../oracles/check_uno.py) · [Compilação ESP32](../oracles/check_cpp025_esp32.py)

A importação dos dois conjuntos modulares no dendriForge parou no parser
C++ com `ERR_TOML_SYNTAX`. A gravação em ASL e a transpilação cruzada ficam
pendentes.
