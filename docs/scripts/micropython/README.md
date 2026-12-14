# Fase 4.1b · Banco de testes MicroPython

## Referência e estado inicial do frontend (`dendri-lang-micropython`)

A referência de execução é **MicroPython 1.29.0**. Os alvos primários são **ESP32 (`esp32-devkitc-v4`)** e **Raspberry Pi Pico (`raspberry-pi-pico`, RP2040)**. Os testes funcionais no computador usam CPython e periféricos determinísticos para `machine` e `time`. O inventário lexical usa CPython 3.14 para verificar também os tokens de *template strings*. O `mpy-cross` 1.29.0 verifica o dialecto de execução. [Contrato MicroPython no dendriForge](../../lbc/micropython.md) · [Lexer MicroPython 1.29.0](https://github.com/micropython/micropython/blob/v1.29.0/py/lexer.c) · [Runner diferencial host](../../../crates/dendri-diff/src/mpy_host.rs)

O frontend `dendri-lang-micropython` executa o *lexer* sensível à indentação (`INDENT`/`DEDENT`/`NEWLINE`), o *parser* e o mapeamento para ASL em sequência. Na versão atual de [lexer.rs](../../../crates/dendri-lang-micropython/src/lexer.rs#L114):

- **Palavras reservadas:** reconhece diretamente **22 das 35** palavras-chave de Python/MicroPython (`from`, `import`, `as`, `def`, `class`, `return`, `if`, `elif`, `else`, `while`, `for`, `in`, `break`, `continue`, `pass`, `global`, `and`, `or`, `not`, `True`, `False`, `None`). As restantes 13 (`assert`, `async`, `await`, `del`, `except`, `finally`, `is`, `lambda`, `nonlocal`, `raise`, `try`, `with`, `yield`) chegam como `Ident` e dependem do *parser* ou de preservação `Foreign(F0)`.
- **Operadores e pontuação:** reconhece **43** formas diretamente; `**`, `**=`, `:=` e `@=` são partidos em outros tokens e `;` gera diagnóstico de carácter inesperado.
- **Literais e diagnósticos:** o frontend reconhece literais numéricos, texto, *f-strings* com formatos suportados e *template strings* `t`/`tr`/`rt`. As *template strings* entram na ASL como `TEMPLATE`, com valores e metadados de interpolação. Literais de bytes, escapes Unicode por nome e formatos de *f-string* fora do subconjunto suportado produzem diagnósticos. [Contrato do frontend](../../lbc/micropython.md#template-strings)
- **Divisão inteira (`COMP-001`):** no Python nativo `//` e `%` aplicam *floor division* (`-3 // 2 == -2`, `-3 % 2 == 1`), ao passo que a VM e C++ truncam para zero (`-1`, `-1`); o emissor usa ajudantes inteiros gerados para preservar o contrato ASL.

Já existem **13 testes de conformidade** em Rust, o contrato modular multi-ficheiro do reservatório para ESP32/Pico/ST/C++/Rust e os cenários diferenciais em `dendri-diff`. O banco em `docs/scripts/micropython/` complementa essa base com oráculos independentes em Python, sondas lexicais isoladas (`lexical/`) e casos negativos (`negative/`). [Entrada do frontend](../../../crates/dendri-lang-micropython/src/lib.rs#L66) · [Testes de conformidade](../../../crates/dendri-lang-micropython/tests/conformance.rs#L78) · [Exemplo modular do reservatório](../../../examples/micropython_reservoir/main.py) · [Contrato modular](../../../crates/dendri-sync/tests/cross_language_contracts.rs#L600)

### Comandos de verificação

```sh
cargo +1.100.0 test --offline --locked -p dendri-lang-micropython -p dendri-diff
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
python3 -m py_compile probe.py
target/debug/dendri roundtrip --lang micropython probe.py --board esp32-devkitc-v4
target/debug/dendri translate --from micropython --to cpp probe.py --board esp32-devkitc-v4
target/debug/dendri diff-check --suite micropython
```

### Execução dos casos

```sh
python3 docs/scripts/micropython/oracles/run.py
python3 docs/scripts/micropython/oracles/run_lexical.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
python3 docs/scripts/micropython/oracles/run_native.py --micropython /caminho/para/micropython
```

O teste com `--mpy-cross` verifica a versão 1.29.0 antes de compilar os
casos. `run_native.py` verifica a mesma versão no port Unix, arranca todos os
perfis com periféricos simulados e executa verificações adicionais do
protocolo Modbus, do publicador de câmara, das tarefas assíncronas e da rampa
nos três perfis do MPY-027. O executável Unix deve ter `asyncio` disponível.
Use `--case MPY-026` para executar um caso isolado. Os 27 oráculos de host e
as 33 verificações de perfil no port Unix passaram na revisão final.

Para repetir a execução diferencial com o port Unix, indique o
executável nativo em `DENDRI_MICROPYTHON_BIN`. O cenário OOP executa com a
classe base nativa emitida pelo gerador.
[Código-fonte MicroPython 1.29.0](https://github.com/micropython/micropython/releases/tag/v1.29.0) · [Guia de compilação](https://docs.micropython.org/en/v1.29.0/develop/gettingstarted.html)

```sh
DENDRI_MICROPYTHON_BIN=/caminho/para/micropython target/debug/dendri diff-check --suite micropython
```

Os casos MPY-001 a MPY-027 mantêm a lógica em módulos MCU-agnostic e os
periféricos nos adaptadores `mpy-NNN-*.py`. Os comentários e as docstrings do
código estão em inglês. Cada perfil expõe `setup()` e `loop()` para avançar
um ciclo de cada vez. Para executar numa placa, copie os módulos auxiliares
ou o pacote `modbus_cell/` e o perfil escolhido com o nome `fixture.py`.
Use o lançador abaixo ou invoque as funções no REPL. O MPY-026 também
oferece um [lançador assíncrono](MPY-026/README.md#execução-no-pico).

```python
import time
import fixture

fixture.setup()
while True:
    fixture.loop()
    time.sleep_ms(1)
```

Para testar a importação modular no dendriForge, use uma pasta temporária com
o módulo portátil ou pacote do caso e o perfil escolhido com o nome `main.py`.

```sh
timeout 12s target/debug/dendri import-dir --board raspberry-pi-pico --out /tmp/fixture.toml /caminho/para/a/pasta
```

### Importação ASL dos casos MPY-001 a MPY-018

A importação modular dos perfis tem os bloqueios abaixo. A conversão
cruzada depende da importação bem-sucedida para ASL.

| Perfis | Primeiro bloqueio observado em `dendri import-dir` |
|---|---|
| MPY-001 (ESP32 e Pico) | `ERR_UNRESOLVED_FUNCTION` em `Beacon` |
| MPY-002, MPY-018 | `ERR_TOML_SYNTAX`. `Colon` onde o parser espera `]` |
| MPY-003 (ESP32 e Pico), MPY-008, MPY-010 (I²C e SPI), MPY-011, MPY-014 | `ERR_TOML_SYNTAX`. `Ident("is")` onde o parser espera `:` |
| MPY-004 | `ERR_UNDECLARED_SYMBOL` em `_last_outputs` |
| MPY-005 | `ERR_UNKNOWN_TYPE` em `tuple` |
| MPY-006 | `ERR_TOML_SYNTAX`. `KwFor` onde o parser espera `)` |
| MPY-007, MPY-012 | `ERR_TOML_SYNTAX`. `Comma` inesperado numa expressão |
| MPY-009 | `ERR_UNSUPPORTED_CAPABILITY` na avaliação única de `ord(ch)` dentro de uma comparação encadeada |
| MPY-013 | `ERR_TOML_SYNTAX`. `KwIn` onde o parser espera `:` |
| MPY-015 | Excede 12 s sem diagnóstico. A tradução de `pneumatic_core.py` isolado também bloqueia quando o trecho inclui a classe `ValveCmd` |
| MPY-016 | `ERR_TOML_SYNTAX`. `Colon` inesperado numa expressão |
| MPY-017 | `ERR_TOML_SYNTAX`. `LBracket` onde o parser espera `:` |

### Importação ASL dos casos MPY-019 a MPY-027

| Perfis | Primeiro bloqueio observado em `dendri import-dir` |
|---|---|
| MPY-019 | `ERR_TOML_SYNTAX`. `Ident("is")` onde o parser espera `:` |
| MPY-020 | Excede 12 s sem diagnóstico |
| MPY-021, MPY-023 | `ERR_UNSUPPORTED_CAPABILITY` para literais `bytes` |
| MPY-022 | `ERR_TOML_SYNTAX`. `KwIn` inesperado numa expressão |
| MPY-024, MPY-025 (Pico e ESP32) | `ERR_TOML_SYNTAX`. `Comma` inesperado numa expressão |
| MPY-026 | `ERR_TOML_SYNTAX`. `Star` onde o parser espera um identificador de parâmetro |
| MPY-027 | `ERR_TOML_SYNTAX`. `Ident("is")` onde o parser espera `)` |

## Matriz de cobertura lexical a fechar

Cada família terá casos válidos, fronteiras e casos negativos esperados. O teste lexical verifica tokenização, indentação, junção de linhas, captura verbatim de `#` e diagnósticos antes do mapeamento semântico. Os exemplos funcionais `MPY-001` a `MPY-027` cobrem as formas naturais de engenharia; os casos raros e erros ficam em `lexical/` e `negative/`. [N4659 / MicroPython LBC](../../lbc/micropython.md)

| Família | Estado atual e fronteiras a exercitar | Cenários iniciais |
|---|---|---|
| Ficheiro, codificação, indentação e linhas lógicas | UTF-8 sem/com BOM, `# -*- coding: utf-8 -*-`, LF/CRLF, `INDENT`/`DEDENT`/`NEWLINE` e `#` verbatim já suportados. Cobrir mistura de tabs/espaços (`TabError`), *dedent* desalinhado (`IndentationError`), `;`, continuação implícita (`()`, `[]`, `{}`) vs explícita (`\`), linha final sem *newline* e comentários bidi/CRLF. | MPY-001, 023, 027 |
| Identificadores, palavras reservadas e convenções | Identificadores ASCII/Unicode UTF-8, `_privado`, `__protegido`, `__dunder__`, 22 palavras-chave diretas no lexer e 13 via `Ident`/`Foreign`, além de nomes contextuais (`match`, `case`, `type`, `_`). | MPY-010, 015, 018, 019, 023 |
| Inteiros | Quatro bases (`0b`/`0B`, `0o`/`0O`, `0x`/`0X`, decimal), separador `_` e precisão arbitrária. Ambos rejeitam dígitos fora da base e `007` e aceitam `0x_1`. MicroPython 1.29.0 aceita ainda `1_`, `1__0` e `0x__1`. | MPY-002, 006, 008, 022, 024 |
| Ponto flutuante e complexos | Decimal, `.5`, `1.`, expoente `e`/`E` com sinal e `_`. Cobrir extremos, expoente incompleto (`1e`, `1e+`), `_` inválido (`1._5`) e literais imaginários (`1j`, `2.5J`) para diagnóstico de capacidade ou preservação `Foreign`. | MPY-003, 022, 025 |
| Strings, *bytes* e *f-strings* | Aspas `'`, `"`, `'''`, `"""`, prefixos `r`/`u`/`b`/`br`/`rb`/`f`/`fr`/`rf` (maiúsculas/minúsculas), escapes `\a`..`\v`, `\x`, `\u`, `\U`, octais, concatenação adjacente, `{{`/`}}`, especificadores estáticos e `f"{x=}"`, `NUL` embebido, bytes não-UTF-8 e diagnósticos para `\N{...}`, `!r`/`!s`/`!a` e strings abertas. | MPY-003, 009, 020, 023 |
| Booleanos, `None`, `Ellipsis` e anotações | `True`, `False`, `None`, `...` (`Ellipsis`), anotações PEP-484 (`Final[int]`, `list[int]`, `tuple[...]`, `-> None`, `"int16"` para largura fixa na ASL). | MPY-007, 010, 011, 020 |
| Operadores e pontuação | Aritméticos (`+`, `-`, `*`, `/`, `//`, `%`, `**`), bit-a-bit (`&`, `\|`, `^`, `~`, `<<`, `>>`), atribuições compostas (incluindo `//=` e `**=`), comparações encadeadas (`a < b < c`), identidade/pertença (`is`, `is not`, `in`, `not in`), *walrus* (`:=`), decorador/matriz (`@`), *unpacking* (`*`, `**`) e fatias `a[i:j:k]`. | MPY-004 a 014, 016, 019, 027 |
| Construções, OOP e periféricos MicroPython | `@dataclass`, `IntEnum`, `Protocol` (`asl-oop@1`), `super()`, `global`, `try`/`except`/`finally`/`raise`, `with`, `lambda`, geradores (`yield`), `async`/`await`, pacotes multi-ficheiro (`config.py`, subpastas), `machine` (`Pin`, `ADC`, `PWM`, `I2C`, `SPI`, `UART`, `WDT`, `Timer`), `time.ticks_ms`/`ticks_us`/`ticks_diff` (anel de 30 bits), `struct`, `bytearray`/`memoryview` e `micropython.const`. | MPY-001 a 027 |

## Lista de scripts a implementar

Cada caso fica em `docs/scripts/micropython/MPY-NNN/`. Nos casos implementados (`MPY-001` a `MPY-027`),
os perfis `mpy-NNN-*.py` ligam os periféricos da placa aos seus módulos
portáteis `*_core.py` ou ao pacote `modbus_cell/`. Os testes no computador exercitam a lógica com
entradas simuladas e os adaptadores com `machine` e `time` simulados. A
numeração acompanha os domínios do banco C++ para a matriz da fase 4.2.
[Oráculos de execução](oracles/run.py) · [Controlos lexicais](lexical/README.md) · [Controlos negativos](negative/README.md) · [Banco C++](../cpp/README.md)

| ID | Script funcional | Léxico ou construção sob teste | Oráculo observável |
|---|---|---|---|
| [MPY-001](MPY-001/README.md) | Blink configurável | Comentários `#` verbatim, LF/CRLF, `micropython.const`, `Pin.OUT`, `ticks_ms`/`ticks_diff` | Instante inicial e ordem das transições GPIO para dois perfis de polaridade e período |
| [MPY-002](MPY-002/README.md) | Telemetria de encoder | Inteiros em 4 bases (`0b`, `0o`, `0x`, decimal), `_`, `irq`, `struct.pack`, saturação lógica | Contagem de flancos, saturação, bytes exatos e retoma de escrita parcial |
| [MPY-003](MPY-003/README.md) | Calibração de ADC com PWM | Ponto flutuante (`.5`, `1.`, `e`/`E`), `read_u16()`/`read()`, `duty_u16()`, racional reduzido | Pontos de calibração, clamping de fora de escala e duty convertido por placa |
| [MPY-004](MPY-004/README.md) | Temporizadores cíclicos IEC (TON/TOF/TP) | Aritmética de `ticks_ms`/`ticks_diff` (wrap 30 bits), classes/funções e precedência | Tempos de subida/descida de TON, TOF, TP, cancelamento e rollover de 30 bits |
| [MPY-005](MPY-005/README.md) | Debounce de botão e contagem de cliques | Atribuições aumentadas (`+=`, `-=`), referências de objeto, `Pin.PULL_UP` e contagem sem sinal | Um clique por pressão estável sob ressalto e wrap de relógio |
| [MPY-006](MPY-006/README.md) | Display de sete segmentos multiplexado | Máscaras, deslocamentos (`<<`, `>>`), bit-a-bit (`&`, `\|`, `^`, `~`), tuplos/tabelas de pinos | Segmentos ativos e sequência de varrimento dos dígitos `0` a `9` |
| [MPY-007](MPY-007/README.md) | Semáforo com pedido de peões | `and`, `or`, `not`, comparações encadeadas vs explícitas, curto-circuito e `True`/`False` | Ciclo nominal, retenção de pedido, tempos mínimos e zero fases verdes conflitantes |
| [MPY-008](MPY-008/README.md) | Matriz LED em SPI | `machine.SPI`, `bytearray`/`bytes`, compressão de bits e atribuições compostas (`\|=`, `<<=`) | Ordem exata dos bytes SPI `[linha, máscara]`, dígito e cadência de refrescamento |
| [MPY-009](MPY-009/README.md) | LCD I²C de instrumentação | `machine.I2C`, strings simples/concatenadas, escapes, fatias e truncagem de texto | Endereço I²C, sequência de nibbles do HD44780, texto alinhado e truncagem a 16 colunas |
| [MPY-010](MPY-010/README.md) | OLED I²C/SPI em duas configurações | `Protocol`, polimorfismo de transporte, `None`, despacho por perfil e `bytearray` framebuffer | Regiões modificadas do framebuffer e sequência de transferências por backend |
| [MPY-011](MPY-011/README.md) | Rega por sensor capacitivo | `Final[int]`, calibração ADC para `[0..100]%`, banda morta e histerese | Abertura abaixo do limiar seco, retenção na banda e bloqueio por sensor avariado |
| [MPY-012](MPY-012/README.md) | Tapete rolante com contagem de peças | `if`/`elif`/`else`, deteção de flanco, máquina de estados em dicionário/função e paragem de lote | Uma contagem por peça com pulso prolongado e paragem ao atingir o alvo |
| [MPY-013](MPY-013/README.md) | Rega por relógio e temporizador | `for ... in range(...)`, `while`, `break`, `continue`, calendário e wrap de tempo | Janela exata de início/duração, cancelamento manual e prioridade de bloqueios |
| [MPY-014](MPY-014/README.md) | *Desk companion* com animação e estados | Listas 1D/2D (`list[list[int]]`), iteração, índices negativos e *timeout* de inatividade | Sequência de quadros em repouso, reação a botão e transição por *timeout* |
| [MPY-015](MPY-015/README.md) | Sequência pneumática A+B+A−B− e variantes | `IntEnum`, `@dataclass`, ciclos `for`/`while`, *timeouts* e intertravamento | Quatro sequências, intertravamento de válvulas a cada escrita e falha sem fim de curso |
| [MPY-016](MPY-016/README.md) | Variador Modbus RTU sobre UART | `machine.UART`, `bytearray`/`memoryview`, manipulação de bytes, CRC-16 e *timeout* de trama | Bytes exatos de resposta `0x03`/`0x06`, silêncio em CRC mau, exceções e *watchdog* |
| [MPY-017](MPY-017/README.md) | Controlo de nível com histerese | Parâmetros por defeito, anotações, funções tipadas e deteção de bóias contraditórias | Enchimento, retenção na banda, purga de segurança, silenciamento e falha de sensor |
| [MPY-018](MPY-018/README.md) | Célula híbrida PLC–MCU por Modbus TCP | Módulos/pacotes (`import`, `from ... import ... as ...`), `sockets` abstraídos e TxID MBAP | Mapa de registos, remontagem de tramas TCP, descarte de *stale frames*, *timeout* e reconexão |
| [MPY-019](MPY-019/README.md) | Elevador industrial com intertravamento de porta | Classes, `Protocol`, herança, fila FIFO em lista, `raise`/`try` | Ordem dos pisos, acesso ao Piso 0 com duas chaves, obstrução, abertura forçada e falha de energia |
| [MPY-020](MPY-020/README.md) | Nó de sensores de uma central hidráulica | Genéricos, `Protocol`, `@dataclass`, `super()`, buffer circular e unidades inteiras escaladas | Mesmas transições para temperatura, pressão e corrente. Falhas preservam a janela do canal |
| [MPY-021](MPY-021/README.md) | Servidor HTTP embarcado de telemetria | *Closures*, `lambda`, *callbacks* de rotas, construção de cabeçalhos/JSON e validação | Estado HTTP (`200`/`400`/`404`/`405`/`409`), `Content-Length` exato e integridade de estado |
| [MPY-022](MPY-022/README.md) | Inferência TinyML quantizada | Tabelas estáticas (`tuple`), aritmética inteira com sinal, *clamping* e arredondamento simétrico | Logits bit-a-bit para os 4 *Golden Vectors*, extremos `-128`/`127` e desempate |
| [MPY-023](MPY-023/README.md) | Consola de diagnóstico UART | Strings `r`/`u`/`f`, `'''`/`"""`, escapes (`\x`, `\u`, `\U`), `bytes` com `NUL`, terminadores `\r`/`\n` | Respostas byte a byte, edição de linha, retoma de escrita parcial e recuperação após excesso |
| [MPY-024](MPY-024/README.md) | Carro robô com ultrassons e PWM | `machine.time_pulse_us`, *timeout* sem eco, largura de pulso, conversão inteira e escala de duty | Distância, decisão de movimento/recuo e paragem segura sem eco |
| [MPY-025](MPY-025/README.md) | Carro robô dual MCU com câmara | Protocolo UART numerado, CRC-8, captura por interrupção e EMA em ponto fixo | Perceção dos cinco PGM do CPP-025, PWM, paragem por perda de ligação ou eco e rearme |
| [MPY-026](MPY-026/README.md) | Nó de telemetria/rega assíncrono (`uasyncio`) | `async`/`await`, *callbacks*, adaptador de biblioteca externa (SHT3x CRC-8) e `WDT` | Mesmo estado de entidades e transições de alarme para um traço reproduzível |
| [MPY-027](MPY-027/README.md) | Portabilidade entre ESP32, Pico e Uno (HAL) | Seleção de alvo por `sys.platform`/configuração, múltiplos ficheiros, escala ADC/PWM e `Timer` | Mesma sequência lógica com capacidades PWM e fatores físicos verificados por alvo |

## Contrato de execução para 4.2–4.4

1. **Fonte e oráculo independentes.** Validar a sintaxe com `python3 -m py_compile` (e `micropython` quando disponível no ambiente). Obter um traço determinístico no *shim* host (`machine` + `time`) com entradas fixas, relógio virtual (`ticks_ms`/`ticks_us`), fronteiras numéricas e falhas simuladas de periférico.
2. **Léxico e mapeamento.** Verificar indentação, tokens e comentários `#` antes do *parser*. Registar a primeira divergência com código, linha, intervalo em bytes, token esperado e trecho de origem; distinguir rejeições lexicais esperadas (`negative/`) de diagnósticos de capacidade (`ERR_UNSUPPORTED_CAPABILITY`) e preservação `Foreign(F0)`.
3. **ASL persistida.** Gravar o projeto em TOML com `asl_version = "0.0.1"`, reabrir com o leitor de produção e revalidar tipos, ligações de hardware (`GPIO`/`GP`) e contratos de tempo antes de pedir as saídas geradas. [Persistência do projecto](../../../crates/dendri-project/src/lib.rs#L46)
4. **Ida e volta.** Reimportar cada saída emitida, validar a ASL resultante e gerar de volta para MicroPython, cobrindo os pares cruzados com C++, Structured Text e Rust HAL bem como o *round-trip* próprio (`LOSSLESS_ASL`).
5. **Editor e alvos.** Ensaiar edição e geração no CodeStudio sem placa conectada, comparando em seguida os perfis `esp32-devkitc-v4` (`12-bit` / `GPIO`) e `raspberry-pi-pico` (`read_u16`/`duty_u16` / `GP`) com a semântica declarada.
6. **Equivalência e regressão.** Comparar traços do script original, da ASL reaberta e dos alvos emitidos contra o mesmo oráculo e a VM `dendri-vm`, incluindo o tratamento de divisão inteira truncada (`COMP-001`) e a conservação integral de comentários (`ADR-027`).
