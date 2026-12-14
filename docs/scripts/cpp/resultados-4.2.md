# Fase 4.2 · Primeiro lote C++

Resultados para `CPP-001` a `CPP-006` e `CPP-024`, cada um com uma variante MCU-agnostic e uma variante Arduino. A linha de base usa os 14 ficheiros originais.

Os números de linha e os intervalos em bytes desta linha de base referem-se aos ficheiros antes das correções semânticas. O round-trip posterior voltou a rejeitar os 14 casos no parser. [Regressão após as correções](revisao-scripts.md#regressão-após-as-correções)

## Compilação nativa e comportamento

- **MCU-agnostic.** Os sete ficheiros foram compilados com `g++ 16.2.1`, C++17 estrito, e ligados a adaptadores HAL determinísticos no host. As oito execuções passaram, incluindo os dois perfis de blink. Os oráculos ficam disponíveis com `python3 docs/scripts/cpp/oracles/run.py`. [Oráculos nativos](oracles/)
- **Arduino Uno.** Com Arduino CLI 1.5.1, FQBN `arduino:avr:uno` e core AVR 1.8.8, quatro dos sete ficheiros geraram firmware com `gnu++11`. `CPP-002`, `CPP-006` e `CPP-024` usam separadores de dígitos como `115'200UL` e `25'000UL`. Os três geraram firmware após acrescentar `-std=gnu++14` às flags C++. O ensaio de `CPP-024` usou Servo 1.3.0. Este resultado cobre compilação e ligação do firmware.
- **Configuração do blink.** Os perfis `1` e `2` compilaram para host e para Uno. O perfil `3` foi rejeitado no `#error` previsto nas duas variantes.

| Caso | Entrada e resultado verificado no host |
|---|---|
| CPP-001 | Perfil 1 no pino 13 com transições em 0/500/1000/1500/2000 ms. Perfil 2 no pino 2 com polaridade invertida e transições em 0/800/1000/1800/2000 ms. |
| CPP-002 | Sem trama em repouso. As séries com deltas +127 e −128 saturam a posição em +32767 e −32768, com flags, valor transmitido e checksum verificados byte a byte. |
| CPP-003 | Amostras 100, 1850 e 4095 produzem duties 0, 512 e 1023 com a resolução de 10 bits. Foram verificadas as flags de fora de escala. |
| CPP-004 | Pulso de comando entre 10 e 500 ms. As saídas TON, TOF e TP mantêm-se activas nos intervalos 310–500, 10–900 e 10–260 ms, com o limite final excluído. |
| CPP-005 | Uma pressão com ressalto que atravessa o wrap de 32 bits gera um clique e dois ciclos do indicador. |
| CPP-006 | O multiplexador apaga os dígitos antes de escrever os segmentos de 0 a 3 e activa um dígito por varrimento. A entrada inválida verifica o segmento de aviso, o ponto decimal e o tempo do indicador. |
| CPP-024 | Eco de 50 cm, três timeouts consecutivos, varrimento, manobra de recuperação e obstáculo a 20 cm. Foram verificados pulsos de servo, tempo de leitura, duty e sentido via GPIO. |

## Importação e transpilação

O lexer tokenizou os 14 ficheiros sem devolver diagnóstico. Esse resultado inclui directivas que o lexer conserva como texto. O parser rejeitou as **14 variantes** antes da validação ASL. O fluxo `source-only` do `SyncEngine` reteve o texto exacto de cada entrada no rascunho e manteve a revisão em zero. Para este lote ficaram bloqueados a gravação da ASL e os quatro destinos por variante. Os resultados da CLI no perfil Uno mostraram a mesma primeira falha em cada ficheiro.

Cada célula abaixo indica a primeira falha, com linha, coluna e intervalo de bytes no formato início inclusivo e fim exclusivo. O parser emitiu o código `ERR_TOML_SYNTAX` nos 14 ficheiros.

| Caso | MCU-agnostic | Arduino |
|---|---|---|
| CPP-001 | [84:33](CPP-001/cpp-001-configurable-blink.cpp#L84), `3016..3017`, lista de inicialização de `g_blink` | [66:29](CPP-001/cpp-001-arduino-blink.cpp#L66), `2543..2544`, `g_blink` |
| CPP-002 | [72:29](CPP-002/cpp-002-encoder-telemetry.cpp#L72), `2934..2935`, lista de inicialização de `g_enc` | [58:29](CPP-002/cpp-002-arduino-encoder-telemetry.cpp#L58), `2479..2480`, `g_enc` |
| CPP-003 | [77:33](CPP-003/cpp-003-adc-pwm-calibration.cpp#L77), `2751..2752`, lista de inicialização de `g_cal` | [60:33](CPP-003/cpp-003-arduino-adc-pwm-calibration.cpp#L60), `2300..2301`, `g_cal` |
| CPP-004 | [213:11](CPP-004/cpp-004-cyclic-hardware-timers.cpp#L213), `6363..6365`, tipo qualificado `plc::TON` | [225:20](CPP-004/cpp-004-arduino-cyclic-hardware-timers.cpp#L225), `6609..6610`, lista de inicialização de `g_ton` |
| CPP-005 | [51:28](CPP-005/cpp-005-button-debounce-clicks.cpp#L51), `1622..1623`, lista de inicialização de `g_btn` | [40:28](CPP-005/cpp-005-arduino-button-debounce-clicks.cpp#L40), `1373..1374`, `g_btn` |
| CPP-006 | [24:49](CPP-006/cpp-006-multiplexed-7seg.cpp#L24), `975..976`, lista de inicialização de `SEGMENT_PINS` | [23:49](CPP-006/cpp-006-arduino-multiplexed-7seg.cpp#L23), `1022..1023`, `SEGMENT_PINS` |
| CPP-024 | [115:27](CPP-024/cpp-024-ultrasonic-servo-robot-car.cpp#L115), `4137..4138`, lista de inicialização de `g_bot` | [99:27](CPP-024/cpp-024-arduino-ultrasonic-servo-robot-car.cpp#L99), `3617..3618`, `g_bot` |

Um controlo C++ com um contador inteiro e `void loop() { tempo = tempo + 1; }` passou no mesmo fluxo sem placa. O programa foi gravado e reaberto como projecto com `[source]`, `asl_version = "0.0.1"` e ausência de placas. A mesma revisão gerou C++, MicroPython, Structured Text e Rust HAL. As quatro saídas foram reimportadas e voltaram a gerar C++. Também passou o teste de edição, tradução e gravação do CodeStudio sem placa. [Teste do CodeStudio](../../../crates/dendri-editor/src/app/code.rs#L2034)

## Causas isoladas para 4.3

1. **Listas de inicialização.** A declaração global chama o parser de expressões depois de `=`. A chaveta inicial é rejeitada com `expected expression` em 13 variantes. `struct State { bool phase; }; State s = {false};` e `uint8_t pins[2] = {2,3};` reproduzem a falha com um tipo definido pelo utilizador e com um array de tamanho literal. O `g++` aceitou ambas as reproduções. [Declaração global](../../../crates/dendri-lang-cpp/src/parser.rs#L1269)
2. **Tipos qualificados.** Ao ler `plc::TON`, o parser consome `plc` e espera o nome da variável no token `::`. A redução `namespace plc { struct Tick { bool signal; }; } plc::Tick state;` compila em C++17 e reproduz o diagnóstico. [Parser de tipo](../../../crates/dendri-lang-cpp/src/parser.rs#L1332)
3. **Dimensões de array por constante nomeada.** Após remover a lista de inicialização do exemplo mínimo, `constexpr int N = 2; uint8_t pins[N];` passa no parser e falha no mapeamento com `ERR_ARRAY_BOUNDS_CONST`. Este segundo bloqueio é relevante para as tabelas de pinos de `CPP-006`. [Declaração de origem](CPP-006/cpp-006-multiplexed-7seg.cpp#L24)

## Reprodução

```sh
python3 docs/scripts/cpp/oracles/run.py
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
for source in docs/scripts/cpp/CPP-*/*.cpp; do
    target/debug/dendri roundtrip --lang cpp "$source"
done
cargo +1.100.0 test --offline --locked -p dendri-editor project_code_is_editable_translatable_and_saved_before_simulation
```

Para a compilação nativa Arduino, monte cada variante isoladamente numa pasta de sketch temporária, com um `.ino` vazio de nome igual ao da pasta e o ficheiro `.cpp` original. Compile com `arduino-cli compile -b arduino:avr:uno <pasta>`. Para os três casos que requerem C++14, acrescente `--build-property 'compiler.cpp.extra_flags=-std=gnu++14'`. A variante Arduino de `CPP-024` exige a biblioteca Servo disponível para a CLI.
