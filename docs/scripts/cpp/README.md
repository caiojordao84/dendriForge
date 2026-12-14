# Fase 4.1a · Banco de testes C++

## Referência e resultado da validação inicial

A referência lexical é **C++17**, a edição usada pelo ensaio diferencial C++ no host. A compilação de sketches tem um perfil próprio. Nesta estação, o core `arduino:avr@1.8.8` do Uno usa `-std=gnu++11` por defeito. Cada caso terá edição mínima, extensões e dependências explícitas. O ensaio de léxico usa `g++ -std=c++17 -pedantic-errors -fsyntax-only`. O ensaio do sketch usa o FQBN, a versão do core e as flags efectivas do alvo. Para casos com abas `.ino`, regista-se também a concatenação e a geração de protótipos antes da compilação. [Convenções lexicais do N4659](https://timsong-cpp.github.io/cppwp/n4659/lex) · [Pré-processamento do Arduino](https://docs.arduino.cc/arduino-cli/sketch-build-process/) · [Ensaio diferencial C++](../../../crates/dendri-diff/src/cpp_host.rs)

O frontend executa o lexer, o parser e o mapeamento semântico para ASL em sequência. O lexer reconhece directamente **46 das 70 grafias** de operador ou pontuador de pré-processamento da lista do N4659. Das 24 restantes, `new` e `delete` chegam como identificadores, `#` introduz um bloco de texto de directiva e `##` pode ficar dentro desse bloco. Os 11 operadores alfabéticos chegam como identificadores. Os seis dígrafos e os três compostos `...`, `.*` e `->*` são partidos em outros tokens ou absorvidos em directivas. A contagem refere-se às grafias que `lex_operator` reconhece como uma unidade. A medição LLVM de **393/666 linhas (59,0%)** é histórica e tem outro denominador. [Lexer](../../../crates/dendri-lang-cpp/src/lexer.rs#L755) · [Entrada do frontend](../../../crates/dendri-lang-cpp/src/lib.rs#L64) · [Lista de operadores e pontuadores](https://timsong-cpp.github.io/cppwp/n4659/lex.operators) · [Medição de linhas](../../TECHNICAL_AUDIT_REPORT.md#35-regressão-do-script-de-sensores-ultrassónicos)

Dos 27 fragmentos C++ do anexo *Arquitetura do Banco de Testes*, 15 passam isoladamente em `g++ 16.2.1` com as flags acima. Os restantes precisam de cabeçalhos, de mover instruções para funções ou de corrigir o fragmento. Por exemplo, `CPP-021` tenta capturar uma variável global como se fosse local. Os rótulos `CPP-001` a `CPP-027` servem como referência para o planeamento. O número de fragmentos por si só é insuficiente para demonstrar cobertura lexical.

### Ensaios executados

Passaram **25 testes de conformidade C++** e **3 testes diferenciais**, incluindo a comparação de 24 cenários nativos com a VM, dos quais oito são de C++. A tabela regista **18 sondas adicionais**, executadas como unidades independentes com o compilador nativo e o binário `dendri` reconstruído. O round-trip C++ e a geração de ST usaram o perfil implícito Uno, com um cabeçalho de declarações de `Serial` fornecido apenas ao `g++` nos casos de texto. Os estatutos de ST referem-se à geração. A recarga do TOML e a execução dos alvos integram o ensaio cruzado da 4.2. [Testes C++](../../../crates/dendri-lang-cpp/tests/conformance.rs) · [Teste diferencial](../../../crates/dendri-diff/tests/phase6b_differential.rs#L205) · [Comandos da CLI](../../../crates/dendri-cli/src/frontend.rs#L165)

Também passou o contrato cruzado existente da bomba modular, que usa a entrada C++ em múltiplos ficheiros e compara as projecções com o traço na VM. [Contrato da bomba modular](../../../crates/dendri-sync/tests/cross_language_contracts.rs#L822)

| Entrada ou trecho central | `g++` | Round-trip C++ | Geração ST |
|---|---|---|---|
| `.5f`, `1.f`, `1e1f`, `0xFFUL`, `0b10UL`, `077UL`, `1'000UL` | Aceita | Passa | Gera |
| `Serial.println("caf\xC3\xA9")` e `Serial.println(R"msg(A\nB)msg")` | Aceita | Passa | Gera |
| `float gain = 0x1.fp+2f;` | Aceita | `ERR_TOML_SYNTAX`, sufixo inteiro | Mesmo erro |
| `float gain = 1e0'1f;` | Aceita | `ERR_TOML_SYNTAX`, diagnóstico de carácter | Mesmo erro |
| `Serial.println(u8"café")` | Aceita | `ERR_TOML_SYNTAX`, prefixo separado | Mesmo erro |
| `Serial.println("A" "B")` | Aceita | `ERR_TOML_SYNTAX`, faltou concatenação | Mesmo erro |
| `int tensão = 5;` e `int tens\u00E3o = 5;` (dois ficheiros) | Aceita ambos | `ERR_TOML_SYNTAX`, caractere inesperado | Mesmo erro |
| `int thresh\` seguido de nova linha e `old = 5;` | Aceita | `ERR_TOML_SYNTAX`, barra inesperada | Mesmo erro |
| `return a and b;` em função booleana | Aceita | `ERR_TOML_SYNTAX`, esperava ponto e vírgula | Mesmo erro |
| `int pulse() <% return 8; %>` | Aceita | `ERR_TOML_SYNTAX`, esperava chave | Mesmo erro |
| `#if 1` / `#else` / `#endif` com declaração de `gain` em ambos os ramos | Aceita | Passa com um `Foreign` | `ERR_FOREIGN_EXPORT_BLOCKED` |
| `template <typename T> T gain(T arg) { return arg; }` | Aceita | Passa com um `Foreign` | `ERR_FOREIGN_EXPORT_BLOCKED` |
| `#if 1` com declaração e sem `#endif` | Rejeita | **Aceita indevidamente** como `Foreign` | `ERR_FOREIGN_EXPORT_BLOCKED` |
| `int gain = 5; #define LEVEL 2` numa linha | Rejeita | **Aceita indevidamente** | Gera |
| `int gain = 1';` | Rejeita | **Aceita indevidamente** | Gera |
| `int gain = 0b102;` | Rejeita | Rejeita, mensagem de sufixo | Mesmo erro |
| `/*` sem fecho | Rejeita | `ERR_COMMENT_FIELD` | Mesmo erro |

Para repetir, use um ficheiro por sonda. Nos casos de `Serial`, coloque as chamadas em `void setup()`, inicialize a serial com `Serial.begin(9600);` e deixe um `void loop() {}`. O cabeçalho de teste pode declarar `struct SerialShim { void begin(int); void println(const char*); }; extern SerialShim Serial;`.

```sh
cargo +1.100.0 test --offline --locked -p dendri-lang-cpp -p dendri-diff
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
g++ -std=c++17 -pedantic-errors -fsyntax-only probe.cpp
# Para casos com Serial, acrescente -include serial.h ao comando g++.
target/debug/dendri roundtrip --lang cpp probe.cpp
target/debug/dendri translate --from cpp --to st probe.cpp
```

## Matriz de cobertura a fechar

Cada família terá casos válidos, fronteiras e, quando aplicável, casos inválidos. Para atribuir a primeira falha à etapa correcta, o teste do lexer verifica tipo de token, grafia ou valor, limites em bytes, linhas e diagnóstico antes de chamar o parser. Cria-se uma linha por variante lexical verificável, com referência à produção ou à entrada da tabela no N4659 e ao ficheiro que a exerce. A listagem inclui todas as palavras reservadas, os nomes contextuais, as 70 grafias, as formas de cada literal e as alternativas do pré-processador. Os exemplos de engenharia cobrem as formas que usam naturalmente. Os controlos mínimos complementam as variantes raras, evitando código morto inserido apenas para contar tokens. [N4659 §5](https://timsong-cpp.github.io/cppwp/n4659/lex) · [N4659 §19](https://timsong-cpp.github.io/cppwp/n4659/cpp)

| Família | Estado actual e fronteiras a exercitar | Cenários iniciais |
|---|---|---|
| Ficheiro, espaços e linhas lógicas | LF/CRLF, comentários ordinários e de documentação, posições e linhas em branco já têm suporte. Cobrir BOM UTF-8 conforme o perfil, tabulação vertical e form feed, continuação fora de directiva e string, fim sem newline, junção de linha em comentário e limites de ficheiro. | CPP-001, 023, 027 |
| Identificadores, palavras reservadas e contextuais | Identificadores ASCII e distinção de maiúsculas. Cobrir Unicode literal e universal (`\u`, `\U`), início versus continuação, reservados da implementação, tabela de palavras reservadas, `final` e `override` em ambos os contextos. Palavras-chave chegam como `Ident` e são interpretadas pelo parser. | CPP-010, 015, 018, 019, 023 |
| Tokens de pré-processamento | Directivas são capturadas como texto e `#include`/constantes simples são tratados no parser. Cobrir `header-name` com aspas e ângulos em contexto, `pp-number` antes da conversão, limites de token e caracteres avulsos reservados para diagnóstico. | CPP-001, 018, 027 |
| Directivas e macros | Testar início de linha lógica, directiva vazia, `include`, `define`, `undef`, `line`, `error`, `pragma`, `_Pragma`, condicionais aninhados com `defined` e `__has_include`, macros com e sem argumentos, variádicos, expansão, `#`, `##` e ramos inactivos. Hoje a maioria preserva texto em `Foreign`. | CPP-001, 018, 027 |
| Inteiros e `pp-number` | Quatro bases, separadores e sufixos U/L/LL nas duas ordens, em maiúsculas e minúsculas conforme a gramática. Exercitar os limites de representação e promoções, mudança de tipo por base e perfil, separador fora de posição, dígito inválido, alcance excedido e sufixo inválido. | CPP-002, 006, 008, 022, 024 |
| Ponto flutuante | Decimal com e sem ponto, expoente decimal e sinais, `f/F` e `l/L`. Falham hexadecimais com expoente binário e separadores no expoente. Verificar precisão de `long double`, porque o lexer armazena em `f64` e só distingue `is_f32`. Testar extremos e expoente incompleto. | CPP-003, 022, 025 |
| Carácter, texto e codificações | Texto estreito comum e raw, escapes simples, octais, hex e universais. Cobrir `u8`, `u`, `U`, `L` onde a gramática admite, variantes raw, carácter múltiplo quando o compilador o admite, concatenação, NUL, bytes que não formam UTF-8, delimitador raw de zero e 16 caracteres e casos de fecho inválido. O payload de fio e o texto têm oráculos distintos. | CPP-003, 020, 023 |
| Literais booleanos, nulos e definidos pelo utilizador | `true` e `false` passam pelo caminho de identificador. Verificar `nullptr` com tipo e comparação, e as quatro classes de literais definidos pelo utilizador, incluindo a resolução do sufixo e o valor resultante. | CPP-007, 010, 020, 023 |
| Operadores e pontuação | Exercitar todas as grafias, correspondência mais longa, alternativas alfabéticas e dígrafos, a excepção lexical de `<::`, `...`, `.*` e `->*`. No parser, verificar precedência, curto-circuito, efeitos pré/pós-incremento e separação de `>>` em templates aninhados. | CPP-004 a 014, 019, 020, 027 |
| Construções e mapeamento semântico | Agrupar tipos, casts, arrays, structs, unions, referências, ponteiros, overloads, classes, templates, lambdas, atributos `[[...]]`, duração de armazenamento, excepções e directivas de ligação. Medir a etapa sintáctica e o mapeamento. GPIO, temporizadores IEC, UART e outros periféricos exigem ainda contratos das APIs. | CPP-010 a 027 |

As variantes de dialecto, extensões GNU, intrínsecos do core e edições posteriores terão inventário e testes próprios quando o perfil os declarar. O denominador de C++17 é a lista congelada de variantes verificáveis acima. Cada linha conta para a meta lexical depois de passar a asserção de tokenização ou de rejeição esperada. Um erro esperado de sintaxe ou uma preservação `Foreign` é evidência da etapa correspondente e deixa a célula de equivalência cruzada em aberto.

## Lista de scripts a implementar

Todos os 27 casos (`CPP-001` a `CPP-027`) têm C++ portátil e perfis Arduino/ESP32/Pico nas suas pastas (`CPP-021` e `CPP-026` visam ESP32; `CPP-027` cobre Uno, ESP32 e Pico; os restantes visam AVR/Uno). Os READMEs de cada caso descrevem o comportamento e os perfis testados. [CPP-025](CPP-025/README.md) · [Regressão do primeiro lote](revisao-scripts.md#regressão-após-as-correções) · [Resultados da importação](resultados-4.2.md)

Cada caso tem um directório `docs/scripts/cpp/CPP-NNN/` para variantes, abas Arduino e cabeçalhos. Os oráculos de execução com HAL determinístico ficam em `oracles/`, os controlos lexicais isolados em [lexical/](lexical/README.md) e os negativos em [negative/](negative/README.md) (validados por [run_lexical.py](oracles/run_lexical.py)). Cada caso declara os símbolos de I/O, os tempos, a edição e as bibliotecas que condicionam a execução.

| ID | Script funcional | Léxico ou construção sob teste | Oráculo observável |
|---|---|---|---|
| [CPP-001](CPP-001/README.md) | Blink configurável | Comentários e EOL, `#include`, `#define`, `#if`, `#pragma`, `setup` e `loop` | Instante inicial e ordem das transições GPIO para duas configurações |
| [CPP-002](CPP-002/README.md) | Telemetria de encoder | Inteiros de largura fixa, quatro bases, separadores, sufixos e literais de fronteira | Contagem, saturação e bytes de saída para pulsos em ambos os sentidos |
| [CPP-003](CPP-003/README.md) | Calibração de ADC com PWM | `float`, `double`, `long double`, expoentes, casts, booleanos | Pontos de calibração, limites e duty com a resolução declarada |
| [CPP-004](CPP-004/README.md) | Temporizadores cíclicos e de hardware | Aritmética, precedência, unidades, ISR, `volatile`, chamadas de TON/TOF/TP | TON, TOF, pulso, cancelamento e latência perante bordas fixas |
| [CPP-005](CPP-005/README.md) | Debounce de botão e contagem de cliques | `++` e `--` pré e pós, referências e tempo unsigned | Um evento por pressão estável, incluindo ressalto e wrap do relógio |
| [CPP-006](CPP-006/README.md) | Display de sete segmentos multiplexado | Máscaras, deslocamentos, bitwise, constantes e tabelas de pinos | Segmentos acesos e sequência de activação dos dígitos de 0 a 9 |
| [CPP-007](CPP-007/README.md) | Semáforo com pedido de peões | Booleanos, operadores simbólicos e alfabéticos, comparações e curto-circuito | Ciclo normal, pedido retido, tempo mínimo e nenhuma fase verde conflitante |
| [CPP-008](CPP-008/README.md) | Matriz LED em SPI | Atribuições compostas, arrays, compressão de linhas e bits | Ordem dos bytes SPI, endereços de linha e tempo de refrescamento |
| [CPP-009](CPP-009/README.md) | LCD I²C de instrumentação | Ternário, vírgula, argumentos, strings e escapes | Endereço e sequência de escritas I²C, texto, alinhamento e truncagem |
| [CPP-010](CPP-010/README.md) | OLED I²C/SPI em duas configurações | Ponteiro, referência, acesso a membro, `nullptr`, `->*` e buffer | Regiões modificadas do framebuffer e sequência de transferências por backend |
| [CPP-011](CPP-011/README.md) | Rega por sensor capacitivo | `const`, `constexpr`, referências, calibração ADC e constantes de histerese | Rega ao cruzar o limiar seco, bloqueio no limiar húmido e sensor avariado |
| [CPP-012](CPP-012/README.md) | Tapete rolante com contagem de peças | `if`, `switch`, `case`, `default`, borda, `break`, agrupamento de casos | Uma contagem por borda e paragem ao atingir lote, mesmo com pulso prolongado |
| [CPP-013](CPP-013/README.md) | Rega por relógio e temporizador | `for`, `while`, `do`, `break`, `continue`, calendário e wrap | Início e duração da janela, cancelamento e prioridade de bloqueios |
| [CPP-014](CPP-014/README.md) | Desk companion com animação e estados | Arrays 1D/2D, range-for, inicialização por listas e índices | Sequência de quadros em repouso, resposta a botão e timeout |
| [CPP-015](CPP-015/README.md) | Sequência pneumática A+B+A−B− e variantes | `enum` e `enum class`, tipo subjacente, `switch`, transições e temporização | Quatro sequências, intertravamento a cada escrita e timeout com fim de curso ausente |
| [CPP-016](CPP-016/README.md) | Modbus RTU sobre UART | `union` com membro activo, deslocamentos, bytes, CRC e temporização de trama | Bytes da trama, validação do CRC, timeout e resposta para registos conhecidos |
| [CPP-017](CPP-017/README.md) | Reservatório com histerese | Sobrecarga, argumentos por defeito, funções, retorno e estados | Limiar baixo/alto, retenção na banda e resposta a sensor inconsistente |
| [CPP-018](CPP-018/README.md) | Célula híbrida PLC–MCU por Modbus TCP | Namespaces, `using`, `::`, cabeçalhos, configuração e módulos | Mapa de registos, identificador de transacção, perda e restabelecimento de ligação |
| [CPP-019](CPP-019/README.md) | Elevador didáctico com intertravamento de porta | Classes, construtor, interface e despacho, `override`, `final`, estados | Fila de chamadas e tracção inibida com porta aberta, incluindo obstrução e piso inválido |
| [CPP-020](CPP-020/README.md) | Nó de sensores com configuração reutilizável | Templates de classe e função, instanciação aninhada, operador literal e tipos | Mesmas amostras e alarmes com dados de cada instanciação |
| [CPP-021](CPP-021/README.md) | Webserver embarcado de telemetria | Lambdas, captura local, callbacks, tipo de retorno e cabeçalhos | Estado HTTP, corpo e mudança de estado por pedido, incluindo entrada inválida |
| [CPP-022](CPP-022/README.md) | Inferência TinyML quantizada | `sizeof`, `alignof`, `static_assert`, atributos, tabelas, inteiros com sinal e escala | Saídas de vectores fixos com modelo pequeno, pesos estáticos e regra de arredondamento declarada |
| [CPP-023](CPP-023/README.md) | Consola de diagnóstico UART | Caracteres, escapes, raw, concatenação, codificações e identificadores Unicode | Bytes exactos de cada mensagem e interpretação de comandos e terminadores |
| [CPP-024](CPP-024/README.md) | Carro robô com ultrassons e PWM | `pulseIn`, timeout, largura de inteiros, temporização e escala de duty | Distância e decisão de movimento para obstáculo, leitura perdida e recuperação |
| [CPP-025](CPP-025/README.md) | Carro robô dual MCU com câmara | Trabalho assíncrono, amostras e buffers, EMA, encapsulamento de biblioteca | Mensagens numeradas, percepção de quadros fixos e reacção à perda de ligação |
| [CPP-026](CPP-026/README.md) | Nó ESPHome de rega ou telemetria | Componente C++, adaptador, callbacks, classes e biblioteca externa | Mesmo estado da entidade e alarmes para um traço de sensores reproduzível |
| [CPP-027](CPP-027/README.md) | Portabilidade de controlador entre Uno, ESP32 e Pico | Macros de plataforma, múltiplas abas, condicionais, ligações e API de temporizador | Mesma sequência de comandos lógicos, com escalas e capacidade de PWM verificadas por alvo |

O banco começa por **CPP-001, CPP-004, CPP-005 e CPP-024**, com LED, temporização, debounce e o padrão de ultrassons/PWM que motivou a auditoria. Para as variantes industriais, usar os traços existentes de pneumática, tapete e reservatório. Para o elevador, há referências em TOML no legado. O exemplo avançado retorna hoje `ERR_UNKNOWN_FIELD` em `[metadata]` no leitor v2. Primeiro extrair o comportamento e os estímulos para um oráculo v2. O teste em C++ deve partir desse comportamento, com fonte independente do código que será gerado por dendriForge. [Pneumática simulada](../../../crates/dendri-physics/tests/phase5_exit_scenarios.rs#L176) · [Tapete ST](../../../examples/st_industrial_conveyor/conveyor.st) · [Reservatório C++](../../../examples/cpp_smart_pump/smart_pump.ino) · [Elevador avançado](../../../legacy/v1/content/fixtures/examples/plc-elevator-advanced.toml) · [Elevador GRAFCET](../../../legacy/v1/content/fixtures/sfc/G04-elevator-nested.sfc.toml) · [Regressão de ultrassons](../../../crates/dendri-sync/tests/cross_language_contracts.rs#L5782)

Nos casos de periféricos, bibliotecas e ESPHome, cada adaptador declara o contrato do alvo e é ensaiado separadamente no ambiente nativo configurado. No TinyML, guardar os vectores e os resultados esperados junto da referência dos pesos. Na célula híbrida, identificar o papel de cada nó e ensaiar o protocolo com os prazos declarados. Para Modbus TCP já existe um pack a avaliar. [Pack Modbus TCP](../../../assets/packs/plc-modbus-tcp.pack.toml)

## Contrato de execução para 4.2–4.4

1. **Fonte e oráculo independentes.** Compilar a fonte original no modo declarado. Obter um traço nativo ou de referência com entradas fixas, relógio virtual, fronteiras numéricas, falhas de periférico e efeitos observáveis. Guardar a versão do compilador, do core e das bibliotecas. Identificar os casos cujo comportamento depende da implementação, como larguras de tipos e representação de caracteres.
2. **Léxico e mapeamento.** Verificar os tokens antes do parser. Ao importar, registar a primeira divergência por camada com código, linha, intervalo em bytes, token esperado e trecho de origem. Tipos, valores, ordem dos efeitos, I/O e temporização fazem parte do contrato semântico.
3. **ASL persistida.** Validar e gravar em TOML com `asl_version = "0.0.1"`, reabrir com o leitor de produção e validar novamente. O projecto usa apenas a versão ASL para compatibilidade. A partir da mesma revisão reaberta, pedir as quatro saídas em todas as execuções e registar o resultado individual de cada uma. [Persistência do projecto](../../../crates/dendri-project/src/lib.rs#L46)
4. **Ida e volta.** Importar de novo cada saída, validar a ASL resultante e gerar de volta para a linguagem de origem. Na fila C++ há três pares bidireccionais com MicroPython, Structured Text e Rust HAL, mais o round-trip C++. Quando os quatro bancos estiverem prontos, testar 12 direcções cruzadas e quatro round-trips próprios, com fontes escritas em cada linguagem. Reservar a área de declarações `VAR` na preparação do banco ST. Ladder, SFC e GRAFCET podem usar os mesmos estímulos numa extensão posterior.
5. **Editor e alvos.** Testar primeiro CodeStudio em projecto vazio, com edição da fonte e pedidos de geração sem placa ou simulador. A ausência de placa não bloqueia a edição nem a geração. Comparar depois com perfis anexados por opção, semanticamente explícitos para `int` e `double` de C++ e bindings de I/O. Uma falha de um destino ou de um binding físico fica na etapa a que pertence. O texto fonte continua editável e os outros destinos são avaliados.
6. **Equivalência e regressão.** Comparar traços da fonte, da ASL reaberta e dos alvos emitidos com o mesmo oráculo. Verificar também compilação e execução nativas dos alvos aplicáveis, incluindo drivers com dependências. Registar preservação `Foreign`, diagnósticos e ausência de toolchain como resultados próprios. Fechar a aprovação cruzada apenas com equivalência verificada em todos os casos e perfis declarados.

O relatório de falhas de 4.2 deve identificar caso, perfil, origem e destino, etapa, diagnóstico, versão da ferramenta e reprodução mínima. A 4.3 corrige a causa e a 4.4 repete a matriz completa. A meta lexical de 100% mede variantes com teste directo de tokenização ou diagnóstico. A meta semântica de 100% mede as células equivalentes, incluindo o percurso em disco pelo TOML. As duas ficam em aberto com esta validação inicial.
