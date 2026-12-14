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
