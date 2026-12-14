# Revisão de construção e semântica do banco C++

## Regressão após as correções

| Caso | Alteração | Verificação |
|---|---|---|
| [CPP-001](CPP-001/README.md) | Duração mínima por fase, medida desde a transição efectiva | Dois perfis, atraso de varrimento e rollover em host. Dois perfis e compilação negativa no Uno |
| [CPP-002](CPP-002/README.md) | Captura do encoder separada da publicação periódica | 400 bordas injectadas em 40 ms, posição final 400 publicada em 10 tramas no Uno |
| [CPP-003](CPP-003/README.md) | Pontos de calibração em milivolts e conversão por perfil | 4096 amostras em host, PWM 127/255 a 1,5 V no Uno e compilação ESP32 |
| [CPP-004](CPP-004/README.md) | TON retém PT, TP limpa ET na expiração e leitura restaura interrupções | Limites de ET/Q e ticks agrupados em host, saídas TON/TOF/TP no Uno |
| [CPP-005](CPP-005/README.md) | Indicador temporizado a 100 ms com intervalo de 50 ms | Ressalto e fila em host, pulso de 100,3 ms no Uno |
| [CPP-006](CPP-006/README.md) | Páginas de demonstração e polaridade seleccionável | Dez máscaras em host, ordem dos dígitos e aviso no Uno nos dois perfis |
| [CPP-024](CPP-024/README.md) | Disparos espaçados, estabilização após leitura e paragem até validar o eco | Perda e recuperação em host, arranque sem eco e com eco válido no Uno, compilação ESP32 |

Passaram nove execuções em host, também com AddressSanitizer e UndefinedBehaviorSanitizer. As medições do Uno são do simavr. O ESP32 Dev Module foi compilado com o core 3.3.12. A repetição da importação dos 14 ficheiros voltou a atingir os limites do parser C++ já identificados. [Executor de host](oracles/run.py) · [Executor Uno](oracles/check_uno.py) · [Falhas de importação](resultados-4.2.md)

## Registo antes das correções

Foram revistos os 14 ficheiros dos sete casos disponíveis, de `CPP-001` a `CPP-006` e `CPP-024`. As oito execuções de host passaram em C++17 com GCC 16.2.1, incluindo os dois perfis de blink. Passaram também com Clang 23.1.5, AddressSanitizer e UndefinedBehaviorSanitizer. As sete variantes Arduino foram compiladas com Arduino CLI 1.5.1 e executadas em firmware AVR no simavr com a placa `arduino:avr:uno`, core AVR 1.8.8 e Servo 1.3.0 para `CPP-024`. As variantes Arduino de `CPP-002`, `CPP-006` e `CPP-024` usaram `gnu++14` por causa dos separadores de dígitos. As medições de pinos, UART e ADC desta revisão são do Uno emulado.

## CPP-001 · Blink configurável

**Confirmado.** As duas variantes respeitam os períodos e a polaridade de cada perfil. Em host, as transições passaram também com o relógio a começar 100 ms antes do rollover de 32 bits. No Uno emulado, as activações do perfil normal ocorreram em cerca de 501 e 1500 ms. As do invertido ocorreram em cerca de 801 e 1800 ms. O perfil inválido foi rejeitado no `#error`.

**Melhoria.** Declarar que o tempo de cada fase é um mínimo entre varrimentos. Uma chamada tardia actualiza a referência para `now_ms`, portanto a cadência perde fase sob carga. Se a futura comparação precisar de uma cadência ancorada, usar um estímulo de varrimentos atrasados e acordar se a recuperação preserva a fase ou a duração de cada pulso. [Host](CPP-001/cpp-001-configurable-blink.cpp#L115) · [Arduino](CPP-001/cpp-001-arduino-blink.cpp#L95)

## CPP-002 · Encoder e telemetria

**Confirmado.** A referência portátil passou a saturação do contador de posição, a conversão de `-128`, a saturação em `UINT64_MAX` e a verificação de tramas byte a byte. No Uno, duas bordas espaçadas produziram as tramas esperadas para +1 e −1. Numa rajada de 400 bordas de subida em 40 ms, foram transmitidas **62 tramas**, com posição final +62 depois de as primeiras duas bordas se anularem. A contagem e a escrita série partilham a mesma iteração. Ao saturar a transmissão, o código deixa passar bordas sem as amostrar. [Host](CPP-002/cpp-002-encoder-telemetry.cpp#L95) · [Arduino](CPP-002/cpp-002-arduino-encoder-telemetry.cpp#L152)

**Melhoria.** Definir a taxa máxima de bordas e o modo de contagem x1. Para suportar rajadas, desacoplar captura e envio, e escolher uma taxa de publicação compatível com a trama de oito bytes. O oráculo deve verificar a posição final separadamente da quantidade de tramas transmitidas. Documentar ainda que o contador `total_pulses` e o `mode_code` são estado interno, porque a trama actual transmite posição, flags, delta e checksum. [Formato da trama](CPP-002/cpp-002-arduino-encoder-telemetry.cpp#L118)

## CPP-003 · ADC e PWM

**Divergência confirmada.** O host passou a comparação com a referência inteira independente para as **4096 amostras ADC**. No Uno, o ramo para alterar resoluções fica inactivo. A 2,5 V com referência de 5 V, o firmware leu **511/1023** e escreveu **96/255** no PWM. Os pontos de calibração continuam a ser expressos na escala de 12 bits e o software continua a quantizar para 10 bits. O ponto alto `3500` fica fora da escala do conversor AVR. [Perfil portátil](CPP-003/cpp-003-adc-pwm-calibration.cpp#L21) · [Configuração Arduino](CPP-003/cpp-003-arduino-adc-pwm-calibration.cpp#L147) · [Core AVR 1.8.8](https://github.com/arduino/ArduinoCore-avr/blob/1.8.8/cores/arduino/wiring_analog.c)

**Melhoria.** Declarar resolução e referência do ADC, os dois pontos físicos de calibração e a resolução do PWM em cada adaptador. Comparar a saída normalizada para os mesmos estímulos físicos. A compilação adicional com ESP32 3.3.12 também falhou porque `analogWriteResolution` neste core recebe pino e resolução. O alvo deve escolher o adaptador conforme o core efectivo. [Chamada no script](CPP-003/cpp-003-arduino-adc-pwm-calibration.cpp#L149) · [Core ESP32 3.3.12](https://github.com/espressif/arduino-esp32/blob/3.3.12/cores/esp32/esp32-hal-ledc.c)

## CPP-004 · Temporizadores

**Confirmado no GPIO.** O traço nominal de TON, TOF e TP passou em host e no Uno emulado. No Arduino, usou-se o Timer1 e uma entrada activa em nível baixo entre 20 e 520 ms. Os pulsos observados coincidiram com os intervalos esperados 320–520, 20–920 e 20–270 ms, respectivamente.

**Divergências de estado.** Ao iniciar um TP de 250 ms em `t=10`, baixar `IN` em `t=50` e actualizar em `t=260`, a referência devolve `Q=0, ET=250` e zera `ET` no ciclo seguinte. O bloco da VM dendriForge zera `ET` no próprio ciclo de expiração com `IN=FALSE`. Nos dois scripts, o TON também recalcula `now_ms - start_ms` após já ter disparado. A referência baixou `Q` e zerou `ET` com `IN=TRUE` após uma volta completa de cerca de 49,7 dias. Para reproduzir, iniciar em 100 ms, disparar em 400 ms e actualizar ainda com `IN=TRUE` em 99 e 100 ms da volta seguinte. [TON portátil](CPP-004/cpp-004-cyclic-hardware-timers.cpp#L113) · [TP portátil](CPP-004/cpp-004-cyclic-hardware-timers.cpp#L184) · [TP Arduino](CPP-004/cpp-004-arduino-cyclic-hardware-timers.cpp#L200) · [Contrato TP da VM](../../../crates/dendri-vm/src/fb.rs#L810)

**Melhoria.** Comparar `Q` e `ET` em todas as fronteiras, com arranque, cancelamento e entrada baixa no instante de expiração. Manter a saturação de TON enquanto `IN` estiver activo. Explicitar que a flag do relógio agrupa interrupções quando o consumidor atrasa e medir esse comportamento separadamente. [Captura atómica](CPP-004/cpp-004-arduino-cyclic-hardware-timers.cpp#L59)

## CPP-005 · Debounce e visualização de cliques

**Confirmado.** O ressalto ao atravessar o rollover de 32 bits gerou um clique na referência. O firmware Arduino também gerou um único pulso depois da pressão estável de 50 ms.

**Limitação observada.** O LED ficou activo **21,3 µs** no Uno emulado. A duração é de duas chamadas a `loop()`, portanto varia com a carga e pode caber toda no mesmo milissegundo. Para usar o LED como indicador visual comparável, definir a largura em tempo monotónico e exercitar o mesmo clique com cadências de varrimento diferentes. Os operadores pré e pós-incremento já podem continuar a ser exercitados nos contadores. [Host](CPP-005/cpp-005-button-debounce-clicks.cpp#L119) · [Arduino](CPP-005/cpp-005-arduino-button-debounce-clicks.cpp#L108)

## CPP-006 · Multiplexação de sete segmentos

**Confirmado.** O oráculo portátil verifica os dez dígitos com e sem ponto decimal, o apagamento antes da troca de segmentos, os avisos por dígito e posição inválidos e a fronteira de 200 ms. O Uno emulado seleccionou os dígitos em ordem, com intervalos de cerca de 4,1 ms entre as primeiras selecções.

**Melhoria.** A execução normal apresenta sempre `0123`. A configuração de ânodo comum e o aviso de entrada inválida estão fora do cenário de execução Arduino actual. Para que a variante Arduino exercite os mesmos caminhos, declarar uma sequência de entradas que passe por todos os dígitos e por um valor inválido, e um perfil de polaridade independente do display. [Configuração](CPP-006/cpp-006-arduino-multiplexed-7seg.cpp#L27) · [Arranque e laço](CPP-006/cpp-006-arduino-multiplexed-7seg.cpp#L177)

## CPP-024 · Ultrassons, servo e ponte H

**Confirmado em host.** Passaram a escala da largura de pulso do servo, as transições de recuperação após três timeouts e a resposta a um obstáculo a 20 cm, com os comandos de GPIO e PWM verificados.

**Divergências no ensaio sem eco.** No Uno emulado, os três disparos ocorreram com cerca de **17,4 ms** entre eles. O datasheet do módulo usado como referência recomenda mais de 60 ms entre medições. Os dois canais de motor tinham duty programado em **89/255 aos 40 ms**, sem qualquer leitura válida desde o arranque. Nos dois scripts, a primeira e segunda falhas em cruzeiro mandam avançar sempre a 35%, inclusive a partir de uma paragem. Além disso, a transição de estado usa o relógio lido antes de `pulseIn`, reduzindo a espera efectiva do servo pelo tempo de aquisição. [Medição e transições Arduino](CPP-024/cpp-024-arduino-ultrasonic-servo-robot-car.cpp#L175) · [Transições de host](CPP-024/cpp-024-ultrasonic-servo-robot-car.cpp#L211) · [Ficha HC-SR04](https://cdn.sparkfun.com/datasheets/Sensors/Proximity/HCSR04.pdf#page=2)

**Melhoria.** Definir um intervalo mínimo entre disparos, usar o instante de conclusão da leitura para contar a espera do servo e explicitar a política de movimento ao arrancar ou recuperar com dados inválidos. Exercitar primeiro arranque sem eco e depois a perda de eco após uma leitura válida. A compilação adicional no ESP32 3.3.12 encontrou a mesma assinatura incompatível de `analogWriteResolution`, além de uma referência a `SOC_LEDC_TIMER_BIT_WIDE_NUM` da Servo 1.3.0 que esse core não fornece. [Configuração do PWM](CPP-024/cpp-024-arduino-ultrasonic-servo-robot-car.cpp#L294) · [Core ESP32](https://github.com/espressif/arduino-esp32/blob/3.3.12/cores/esp32/esp32-hal-ledc.c) · [Servo 1.3.0 para ESP32](https://github.com/arduino-libraries/Servo/blob/1.3.0/src/esp32/ServoTimers.h)

## Contrato para os próximos casos

- Cada pasta deve trazer o comando executável, as dependências e o perfil mínimo de compilação. As sete instruções de host foram verificadas e passaram a compilar o oráculo que fornece `main` e HAL.
- Definir o que o par de variantes partilha, incluindo unidades, política de arredondamento e comportamento nas falhas. Com perfis físicos diferentes, comparar grandezas normalizadas ou declarar resultados próprios por alvo.
- Usar entradas que cheguem às fronteiras, saídas observáveis, uma referência independente e uma frequência de execução explícita. Registar o que foi exercitado no host, no firmware emulado e na transpilação.
- A repetição do round-trip confirmou o bloqueio anterior no parser, com inicializadores em 13 variantes e tipo qualificado em `CPP-004` portátil. A equivalência via ASL continua por testar para os 14 ficheiros. [Falhas de importação](resultados-4.2.md#importação-e-transpilação)

## Reprodução

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --simavr-prefix "$HOME/.local" \
    --arduino-libraries "$HOME/.arduino15/libraries"
```

O primeiro comando usa `g++` por defeito. O segundo requer Arduino CLI com o core `arduino:avr` e a biblioteca Servo, um compilador C de host e instalação do simavr com cabeçalhos e biblioteca. Ajuste os caminhos à instalação local. O verificador do Uno confirma a posição final após a rajada, o ciclo útil no ponto médio da calibração, a duração do LED e o comportamento com e sem eco.
