# Validação inicial do léxico ST

A validação compara três etapas independentes. Os testes unitários chamam
diretamente o lexer e verificam a classe, o valor e os intervalos em bytes
dos tokens. O CLI do DendriForge testa análise, validação e emissão via ASL.
O RuSTy 1.0.8 fornece um frontend externo para comparar os mesmos ficheiros
com `plc --check`. Os ensaios do CLI usam o perfil PLC padrão de ST. Uma
aceitação no RuSTy é evidência de portabilidade para
essa versão, enquanto os requisitos normativos vêm da IEC.
[IEC 61131-3:2025](https://webstore.iec.ch/en/publication/68533) ·
[RuSTy](https://plc-lang.github.io/rusty/)

## Repetir a verificação

Execute na raiz do repositório.

```sh
cargo +1.100.0 test --offline --locked -p dendri-lang-st -p dendri-lang-ladder -p dendri-lang-sfc
cargo +1.100.0 test --offline --locked -p dendri-lang-st lexer::audit -- --nocapture
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
python3 docs/scripts/st/oracles/run_lexical.py
```

Os 65 testes passaram, incluindo 6 verificações diretas do lexer, 26 de
conformidade ST, 17 de LD e 16 de SFC. A verificação do modelo também
passou a ida e volta no DendriForge com os quatro dialetos de comentários
e a análise com RuSTy. As sondas adicionais imprimem as diferenças
observadas para que uma correção futura apareça no resultado sem obrigar
o teste a preservar o defeito.
[Testes do lexer](../../../crates/dendri-lang-st/src/lexer_audit.rs) ·
[Sondas de frontend](oracles/run_lexical.py)


## Estado de `PROGRAM` e convenção das sondas

Na IEC 61131-3, `VAR` de um `PROGRAM` retém o valor entre varrimentos
cíclicos; apenas `VAR_TEMP` é reinicializado em cada chamada. A VM atual
do DendriForge reinicializa variáveis `VAR` locais de `PROGRAM` entre
varrimentos. O banco coloca estado interno persistente (`PhaseStart`,
`WasRunning`, `Armed`) em `VAR_GLOBAL` como adaptação temporária,
acompanhada na Fase 4.3.

Quando uma construção é rejeitada pelo parser/ASL ou preservada como
`Foreign`, mantenha o núcleo do cenário executável nas seis vistas, na
VM e no RuSTy, com o mesmo `trace.csv`. Coloque a construção de fronteira
numa sonda isolada em `exceptions/` ou `st/probe_*.st` e registe a primeira
etapa divergente (léxico, parser, ASL, emissão ou execução). Esta regra
abrange `ARRAY[1..3]`, `WSTRING`, `D#`/`TOD#`, `DT#`, `VAR_EXTERNAL`,
`CLASS`, `REF_TO`, `**` e `CONFIGURATION`.

## Cobertura confirmada

| Família | Evidência verificada |
|---|---|
| Palavras, tipos e identificadores | 69 grafias reservadas do lexer atual, incluindo TRUE/FALSE, em maiúsculas e minúsculas. Tipos como DINT e nomes de blocos como TON são tokens de identificador e ganham significado nas etapas seguintes |
| Delimitadores e operadores | 24 grafias simbólicas, com distinção entre ponto e intervalo, atribuição e ligação de saída, igualdade e comparações, multiplicação e exponenciação |
| Inteiros e reais | Decimais, bases 2/8/16, inteiros tipados, expoente com ou sem fração, sinal em literal tipado, erro de expoente incompleto, dígito inválido, valor não finito e estouro de SINT tipado |
| Tempo e texto | T#/TIME# positivo e negativo, duração composta, BOOL tipado, STRING e escapes IEC com $. A sonda hexadecimal testa uma sequência UTF-8 completa |
| Endereços e pragmas | Endereço completo da forma %IX0.1, %QW64 ou %ML42, normalização de caixa, rejeição de endereço inválido e preservação do texto de um pragma |
| Comentários e ficheiro | LF e CRLF nos ensaios, comentários com UTF-8 e posição do token seguinte em bytes. Os quatro modos distinguem `//`, `(* *)`, `/* */` e aninhamento de `(* *)` |

O nome do dialeto no CLI controla o tratamento de comentários. Uma
sintaxe aceite em iec-ed3, rusty, strict-ed2 e classic-plc não demonstra
por si só conformidade com as quatro gramáticas.
[Tabela de dialetos do DendriForge](../../lbc/st.md)

## Divergências e fronteiras registadas

| Sonda | Resultado verificado | Impacto no banco |
|---|---|---|
| BOM UTF-8 e identificadores como óleo_β | O lexer devolve ERR_TOML_SYNTAX. UTF-8 em comentários e strings passou | Usar UTF-8 sem BOM e identificadores ASCII na linha de base. Manter controlos de portabilidade separados |
| 10#42 e 1__2 | DendriForge aceita, RuSTy devolve E007. O lexer do DendriForge também lê 16#_FF_ como 255 | Evitar estas grafias nos positivos comuns e conservar sondas que evidenciem permissividade |
| 2#102 | Ambos rejeitam. O DendriForge identifica o dígito inválido para base 2 | Controlo negativo comum |
| 1. e .5 | O lexer separa inteiro e ponto | Usar mantissa explícita, como 1.0 e 0.5. Manter estas formas como fronteira de dialeto |
| WSTRING, D# e TOD# | DendriForge devolve ERR_UNKNOWN_TYPE e RuSTy aceita os exemplos | Casos de texto largo, calendário e relógio têm sondas dedicadas. Preservar a diferença entre duração e hora do dia |
| DT#, LTIME# e USTRING# | Rejeição no lexer auditado. O exemplo USTRING# devolve ERR_TOML_SYNTAX | Cobertura pendente. A edição 4 inclui cadeias UTF-8. Ensaiar a sintaxe e os tipos próprios dessa edição |
| VAR_EXTERNAL | Sai do lexer como identificador. O parser ST rejeita o bloco testado, que passa no RuSTy | Registar a lacuna de declarações externas |
| VAR_ACCESS, CLASS, CONFIGURATION, RESOURCE, TASK | Saem como identificadores comuns nas sondas lexicais | Inventariar o suporte do parser e o mapeamento de tarefas em testes próprios |
| %I0.0 e %I* | Rejeitados pelo lexer do DendriForge. O exemplo completo com %I0.0 também falha no RuSTy | Ensaiar endereços explicitamente dimensionados e transferir variantes de fabricante para sondas específicas |
| ARRAY[1..3] | O RuSTy aceita. O parser DendriForge devolve ERR_ARRAY_BOUNDS_CONST após ler os limites | Lacuna da representação de arrays em ASL, já depois do lexer |
| 2 ** 3 | O lexer reconhece **. A ida e volta no DendriForge regista um nó Foreign. No RuSTy, a análise devolve E048 por falta de EXPT no ensaio | Investigar ligação de bibliotecas e comparar o valor executado antes de declarar suporte cruzado |
| Escape $FF num STRING | O lexer entrega o carácter ÿ, pois essa sequência isolada não é UTF-8 válida | Usar ARRAY OF BYTE no caso de protocolo binário e comparar os octetos diretamente |
| Variantes de `TYPE` (`ENUM`) | Frontends ST/LD/SFC e RuSTy aceitam (`roundtrip OK`), mas `dendri-validate` devolve `ERR_UNDECLARED_SYMBOL` e a VM não resolve variantes | Manter núcleo executável com `DINT` + `CASE` e isolar `TYPE` + `CASE` em sonda ([ST-015](ST-015/st/probe_enum.st)) até à Fase 4.3 |
| `LIMIT(REAL#0.0, ...)` e `REAL_TO_DINT` | `LIMIT` rejeita `REAL#0.0` inline como `LREAL` (`ERR_TYPE_MISMATCH`); `BoardVm` trunca `REAL_TO_DINT` em direção a zero enquanto o RuSTy arredonda *half-away-from-zero* | Declarar limites `VAR CONSTANT : REAL`, isolar `.5`/`1.` em ([ST-003](ST-003/st/probe_float_dialects.st)) e usar `RoundHalfUp` no núcleo |
| `ARRAY[0..9] OF BYTE := [...]` | O RuSTy aceita limites não-zero e inicialização literal `[...]`; o DendriForge exige `ARRAY[0..N-1]` e devolve `ERR_TOML_SYNTAX` em `[...]` | Declarar `ARRAY[0..9]` / `ARRAY[0..7]`, preencher no arranque por ciclo e isolar `ARRAY[1..10] := [...]` em ([ST-006](ST-006/st/probe_array_bounds_init.st)) |
| `ROL` e `ROR` | O RuSTy aceita via `bit_shift_functions.st`; o DendriForge devolve `ERR_UNRESOLVED_FUNCTION` | Compor rotações de 8 bits por `SHL`/`SHR`/`BIT_AND`/`BIT_OR` e isolar `ROL`/`ROR` em ([ST-008](ST-008/st/probe_rol_ror.st)) |
| `CASE ... OF` e bit-a-bit no `LD -> ST` | O scanner `scan_expr_slice` do Ladder colide a palavra de paragem `OF` com prefixos terminados em `of` (como `Prof`); o emissor `LD -> ST` gera `BIT_OR`/`BIT_AND`/`BIT_NOT`/`SHL` infixados | Evitar sufixos `of` em identificadores antes de `CASE` no LD; validar `LD -> ST` bit-a-bit via `dendri` e `BoardVm` e compilar `ST` no RuSTy |
| `std.iec.math` / `std.iec.string` e `WSTRING` | `LIMIT` e funções de cadeia exigem `USING std.iec.*` no `dendri-validate`, mas o RuSTy rejeita `USING` (`E007`); `WSTRING` continua rejeitado pelo parser com `ERR_UNKNOWN_TYPE` | Suprimir `USING` e fornecer auxiliares compatíveis na cópia temporária compilada pelo RuSTy; manter núcleo UTF-8 em `STRING` e isolar `WSTRING` em ([ST-009](ST-009/st/probe_wstring.st)) |
| FB de utilizador e `=>` em SFC / LD | A `BoardVm` amostra entradas na instância de `FUNCTION_BLOCK` sem executar o corpo do FB; o parser SFC rejeita ligações `=>` em ações `N:` (`ERR_TOML_SYNTAX`); no `LD -> ST` a caixa `FB` projeta `EN`/`ENO` | Atualizar saídas via função com guarda em `ST-010`, declarar `EN`/`ENO` no FB do LD, e isolar `=>` em `N:` em ([ST-010](ST-010/st/probe_sfc_output_binding.txt)) |
| `DATE`/`D#`, `TOD#` e `DT#` em agendamento | O RuSTy 1.0.8 aceita `DATE`, `TOD` e `DT`; a validação ASL do DendriForge rejeita literais `D#`/`TOD#`/`DT#` com `ERR_UNKNOWN_TYPE` | Executar o calendário sazonal em `DINT` civil (`Year`/`Month`/`Day`/`Hour`/`Minute`) com cálculo de ano bissexto e isolar `DATE`/`TOD#`/`DT#` em ([ST-013](ST-013/st/probe_date_tod_dt.st)) |
| SFC textual IEC vs `SFC_CHART` | A sintaxe textual IEC (`INITIAL_STEP`/`STEP`/`ACTION` dentro de `PROGRAM`) falha no parser SFC do DendriForge (`ERR_TOML_SYNTAX`) e no RuSTy; declarações `VAR_TEMP` dentro de `SFC_CHART` também não são visíveis nas ações da `BoardVm` | Usar `SFC_CHART OB_MAIN` com atribuições diretas a `VAR_GLOBAL` nas ações `N:` em toda a matriz (`ST-013`, `ST-014`, `ST-016`–`ST-021`) e isolar enum/SFC textual em ([ST-014](ST-014/st/probe_iec_textual_sfc.txt)) e ([sonda de enum](ST-014/st/probe_enum_stage.st)) |
| `NAMESPACE`/`USING` (`ST-018`) | O parser e o emissor ST preservam `NAMESPACE`/`END_NAMESPACE` e `USING` com ida e volta (`roundtrip OK`, `foreign=0`), enquanto o núcleo multi-vista corre com `VAR_GLOBAL CONSTANT` + `FUNCTION`/`NETWORK` sem depender de `USING` no RuSTy | Manter o núcleo executável com constantes globais e isolar `NAMESPACE`/`USING` em ([ST-018](ST-018/st/probe_namespace_using.st)) |
| `INTERFACE`, `IMPLEMENTS`, `OVERRIDE` e `FINAL` (`ST-019`) | O parser rejeita `FINAL` (fronteira registada em `ST-019`), enquanto a combinação `INTERFACE` + `VAR_IN_OUT` divergira no RuSTy (`E126`) apesar de ter ida e volta sem `Foreign` | Manter o núcleo da fila circular FIFO executável em `VAR_GLOBAL`/`FUNCTION`/`NETWORK` e isolar `INTERFACE`/`OVERRIDE`/`FINAL` em ([ST-019](ST-019/st/probe_oop_interface_override.st)) |
| `EXTENDS`, `SUPER^.`, `THIS^.` e `VAR_IN_OUT` (`ST-020`) | Herança simples em `FUNCTION_BLOCK`, chamadas `SUPER^.`/`THIS^.` e parâmetros `VAR_IN_OUT` têm ida e volta sem `Foreign` no DendriForge; `CLASS` e `REF_TO` continuam como sondas de fronteira | Usar `VAR_IN_OUT` em `AdvanceSlidingWindow` no núcleo executável (`ST-020`) e isolar `EXTENDS` + `SUPER^.`/`THIS^.` em ([ST-020](ST-020/st/probe_oop_extends.st)) |
| Visibilidade `PUBLIC`/`PRIVATE`/`PROTECTED` (`ST-021`) e `STRING` | Métodos de `FUNCTION_BLOCK` com `PUBLIC`/`PRIVATE`/`PROTECTED` têm ida e volta sem `Foreign`; no `.ladder`, cadeias com `\r\n` requerem escape `\r\n` em vez de `$R$N` e `SEL` exige `USING`/auxiliar explícito | Usar `STR_LEN`/`STR_CHAR_AT`/`STR_ORD`/`STR_CONCAT` no núcleo (`std.iec.string`) com `CopyDint` em Ladder e isolar qualificadores em ([ST-021](ST-021/st/probe_visibility_methods.st)) |
| Tabelas `CONSTANT` `SINT` (`ST-022`) | A inicialização `ARRAY[0..3] OF SINT := [SINT#-128, ...]` falha com `ERR_TOML_SYNTAX` no DendriForge, enquanto o RuSTy 1.0.8 aceita a tabela constante | Executar a rede `8 -> 6 ReLU -> 4` em `ARRAY OF DINT` inicializado na primeira execução com arredondamento simétrico `RequantizeRound` e isolar a tabela `SINT` em ([ST-022](ST-022/st/probe_sint_tables.st)) |
| Escapes `$R`/`$L`/`$00` e octetos binários (`ST-023`) | Literais `STRING` com `$R`/`$L`/`$00` têm ida e volta sem `Foreign` no DendriForge ([ST-023](ST-023/st/probe_string_escapes.st)), mas cargas binárias com `0x00` e bytes não UTF-8 exigem armazenamento por octeto | Processar receção e resposta em `ARRAY OF BYTE` (`LineBuf`, `TxBuf` + `TxLen`) preservando `00`, `FF` e `80` bit a bit entre vistas e mantendo a sonda em ([ST-023](ST-023/st/probe_string_escapes.st)) |
| `LTIME` e potenciação inteira (`ST-024`) | O RuSTy 1.0.8 aceita `LTIME#25000us`, mas o DendriForge rejeita `LTIME` com `ERR_UNKNOWN_TYPE`; além disso, `**` é preservado como `Foreign` e `EXPT` diverge no RuSTy | Executar a temporização em `DINT` (ms/µs) com auxiliar inteiro e isolar `LTIME` + `EXPT`/`**` em ([ST-024](ST-024/st/probe_ltime_expt.st)) |
| `REF_TO`, `REF()`, `NULL` e `^` (`ST-025`) | O RuSTy 1.0.8 aceita `REF_TO`/`REF()`/`NULL`, enquanto o DendriForge rejeita `REF()`/`NULL` com `ERR_UNRESOLVED_FUNCTION` no núcleo portátil | Passar o quadro de observação por `VAR_IN_OUT` entre vistas mantendo o núcleo executável e isolar `REF_TO`/`REF()`/`NULL`/`^` em ([ST-025](ST-025/st/probe_ref_null.st)) |
| `VAR_GLOBAL` / `VAR_EXTERNAL` (`ST-026`) | O RuSTy 1.0.8 aceita `VAR_EXTERNAL` em `PROGRAM`, enquanto a forma de `VAR_EXTERNAL` diverge no frontend do DendriForge (`ERR_TOML_SYNTAX`) | Manter o estado partilhado da dosagem e do sensor SHT3x em `VAR_GLOBAL` no núcleo multi-vista e isolar `VAR_EXTERNAL` em ([ST-026](ST-026/st/probe_var_external.st)) |
| `CONFIGURATION`, `RESOURCE`, `TASK` e `AT` (`ST-027`) | Tanto o DendriForge (`ERR_TOML_SYNTAX`) como o RuSTy 1.0.8 (`E007`) rejeitam a forma `CONFIGURATION`/`RESOURCE`/`TASK` da sonda, embora `AT %IX0.0`/`%QX0.0` seja aceite no mapa de I/O | Selecionar perfis (Uno/ESP32/Pico) por lógica comum em `OB_MAIN` com limites verificados e isolar `CONFIGURATION` + `AT` em ([ST-027](ST-027/st/probe_configuration_at.st)) |

## Cobertura prevista no currículo industrial

A Edição 4 introduz cadeias UTF-8 e funções próprias. A validação dessas
funções inclui operações com texto multibyte, contagem e posições na
cadeia e os bytes enviados ao terminal de etiquetas. O anexo B da norma
orienta a comparação com a Edição 3. Os elementos SFC textuais têm
sondas próprias no espelho do ST-014.
[IEC 61131-3:2025](https://webstore.iec.ch/en/publication/68533) ·
[Grelha dos 27 cenários](README.md#plano-dos-27-cenários-industriais)

| Família a completar | Casos e verificações previstas |
|---|---|
| Texto largo, UTF-8 e octetos | ST-009 separa operações sobre cadeias de operações sobre bytes e verifica truncagem em caracteres multibyte. ST-023 verifica escapes e carga binária com NUL |
| Declaração e duração de variáveis | ST-005 verifica retenção e reinício. ST-010 cobre `VAR_TEMP` e `=>`. ST-026 cobre associação `VAR_GLOBAL`/`VAR_EXTERNAL` |
| Fluxo e tempo | ST-013 cobre `EXIT`/`CONTINUE` e calendário. ST-017 cobre `RETURN`. ST-024 distingue duração longa de operações numéricas de potência |
| Organização e orientação a objetos | ST-018 cobre `NAMESPACE`/`USING`. ST-019, ST-020 e ST-021 cobrem interfaces, herança, classes, métodos e visibilidade |
| Referências | ST-020 e ST-025 exercitam `REF_TO`, `REF()`, `NULL` e `^`, com testes de associação e desreferenciação |
| Comentários, operadores e biblioteca | ST-001 identifica o dialeto de cada comentário. ST-007 e ST-008 exercitam `XOR` e `ROL`/`ROR`. ST-024 separa o operador `**` da resolução e execução de `EXPT` |
| Configuração e I/O direto | ST-027 cobre `CONFIGURATION`, `RESOURCE`, `TASK` e ligações `AT` por perfil |

A grelha identifica alvos curriculares. Para medir cobertura da norma,
cada produção, forma lexical e mecanismo a validar precisa de uma
referência à edição, de um ficheiro de ensaio e de resultados registados
por etapa. Na 4.2, classificar a primeira divergência por lexer, parser,
validação ASL, emissão ou execução. O resultado deve distinguir
aceitação executável, preservação `Foreign` e rejeição com diagnóstico.

## Resultados das sondas de portabilidade

Os ficheiros em `exceptions/` foram ensaiados com
`target/debug/dendri roundtrip --lang st <ficheiro>` e
`plc --check <ficheiro>` no RuSTy 1.0.8. A tabela descreve cada ficheiro
tal como foi ensaiado. A execução funcional dos cenários tem critérios
próprios no plano do banco.

| Sonda | Caso | DendriForge | RuSTy 1.0.8 |
|---|---|---|---|
| [continue.st](exceptions/continue.st) | ST-013 | Ida e volta sem Foreign | Aceita |
| [class.st](exceptions/class.st) | ST-020 | Parser rejeita `CLASS` como identificador fora de uma declaração conhecida | Aceita |
| [oop-interface.st](exceptions/oop-interface.st) | ST-019/ST-020 | Ida e volta sem Foreign | E126 ao passar o FB diretamente para um parâmetro `VAR_IN_OUT` do tipo interface |
| [reference.st](exceptions/reference.st) | ST-020/ST-025 | Preserva o alias `REF_TO` como Foreign | Aceita a declaração do alias |
| [exponentiation.st](exceptions/exponentiation.st) | ST-024 | Preserva a atribuição com `**` como Foreign | E048, `EXPT` por resolver neste ensaio |
| [property.st](exceptions/property.st) | ST-010 | Parser rejeita a forma `PROPERTY` da sonda | E007 na declaração ensaiada |
| [configuration.st](exceptions/configuration.st) | ST-027 | Parser rejeita a declaração `CONFIGURATION` da sonda | E007 na forma ensaiada |

## Projeção visual do modelo

A tradução do modelo para Ladder terminou com um STRUCTURED_POU que
preserva o corpo textual, sem uma rede NETWORK. A tradução para SFC
devolveu um PROGRAM em ST, sem um SFC_CHART. Os testes nativos de LD
e SFC continuam a passar para redes e cartas estruturais existentes.
Para o novo banco, cada espelho deve ser reconhecido pela sua estrutura e
validado pelo seu traço, mesmo quando o comando de tradução termina com
sucesso ao preservar o corpo original.
[Plano dos espelhos](README.md#como-comparar-os-seis-espelhos)
