# MPY-020 · Nó de sensores reutilizável para central hidráulica

O nó monitoriza a temperatura do óleo, a pressão da linha e a corrente do
motor da bomba. Os três canais usam a mesma janela de média e as mesmas
regras de alarme. Cada canal mantém o seu histórico.

| Ficheiro | Perfil |
|---|---|
| [sensor_node_core.py](sensor_node_core.py) | MCU-agnostic. `SensorChannelProtocol`, filtro `SlidingWindowFilter(Generic[T])`, dataclasses `ChannelConfig` e `ChannelReading` e orquestração em `SensorNode` |
| [mpy-020-hydraulic-sensor-node.py](mpy-020-hydraulic-sensor-node.py) | Raspberry Pi Pico. Lê três canais ADC e atualiza indicadores de alarme por `setup()` e `loop()` |

## Conversão, janela e alarmes

| Canal | Intervalo bruto válido | Unidade inteira | Alarme baixo (`<=`) | Alarme alto (`>=`) |
|---|---:|---|---:|---:|
| `TemperatureChannel` | `0..1200` | `d°C` (0,1 °C) | 150 | 750 |
| `PressureChannel` | `0..2500` | `dbar` (0,1 bar) | 500 | 2000 |
| `CurrentChannel` | `0..2500` | `cA` (0,01 A) | 100 | 1500 |

Os três canais da especificação usam escala `1/1`. Cada contagem bruta
válida já representa uma unidade inteira escalada. Uma configuração
reutilizável permite outras conversões pela fórmula
`(raw * scale_num) // scale_den`.

O filtro guarda as últimas quatro amostras válidas num buffer circular.
Durante o enchimento divide pelo número de amostras presentes. Os limites
dos alarmes são inclusivos e aplicam-se à média inteira. Uma leitura fora
da gama devolve `SENSOR_FAULT` com `scaled = None` e conserva
`filtered` com a última média válida, ou `None` antes da primeira amostra.
A leitura inválida deixa a janela intacta. A próxima leitura válida volta
a avaliar os limites normalmente.

As subclasses chamam `super()` para a inicialização e a amostragem.
`SensorNode.sample()` devolve uma lista na ordem dos canais fornecidos.
`reset()` esvazia as janelas. Os fallbacks no módulo permitem executar
o caso em MicroPython quando `typing` e `dataclasses` não estão disponíveis.

## Perfil de bancada Pico

| Sinal | Pino |
|---|---|
| ADC de temperatura, pressão e corrente | GP26, GP27 e GP28 |
| Indicadores de alarme de processo por canal | GP15, GP16 e GP17 |
| Indicador de falha de qualquer sensor | GP18 |

O adaptador reduz `ADC.read_u16()` para 12 bits e amostra os três canais
no mesmo ciclo de `20 ms`. Os indicadores de processo assinalam
`LOW_ALARM` ou `HIGH_ALARM`. O indicador separado assinala
`SENSOR_FAULT`. `loop()` devolve as leituras quando faz uma amostragem
e `None` entre amostras.

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-020.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
```

O oráculo verifica o enchimento e a rotação do buffer, a escala racional,
as transições comuns dos três canais, os limiares inclusivos, a rejeição
imediata de amostras inválidas e a recuperação. Também verifica os
indicadores e o período de amostragem através do rollover. Os cenários
passaram em CPython e no port Unix do MicroPython 1.29.0 com I/O simulado.
`mpy-cross` 1.29.0 compilou os dois módulos. O núcleo passou a verificação
com `mypy --strict`. [Oráculo do MPY-020](../oracles/mpy-020.py) · [Procedimento do banco](../README.md#execução-dos-casos)

A importação modular para ASL excedeu o limite de `12 s` sem emitir um
diagnóstico. A conversão cruzada fica pendente.
