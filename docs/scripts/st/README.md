# Fase 4.1c · Banco Structured Text e espelhos gráficos

A 4.1c começa pelo léxico de ST e por 27 cenários de automação industrial
em PLC. Cada ID preserva a correspondência com os bancos C++ e MicroPython.
Os seus oráculos fornecem referências para temporização, transições,
tratamento de falhas e representação de dados. Cada caso ST identifica
os pontos que pode comparar com os casos de origem e define um traço
próprio para o processo industrial.
[Banco C++](../cpp/README.md) · [Banco MicroPython](../micropython/README.md)

Cada cenário funcional tem seis vistas previstas, ST, LD, FBD, SFC, CFC e
GRAFCET. A referência normativa é a IEC 61131-3:2025 para ST, LD, FBD e os
elementos SFC. A linha de base do frontend é o contrato ST que o DendriForge
implementa hoje, incluindo o dialeto de comentários da edição 3. CFC segue
o modelo de diagrama livre do ambiente escolhido. GRAFCET descreve a
especificação sequencial segundo a IEC 60848:2013.
[IEC 61131-3:2025](https://webstore.iec.ch/en/publication/68533) ·
[Contrato ST](../../lbc/st.md) ·
[CODESYS CFC](https://content.helpme-codesys.com/en/CODESYS%20CFC/_cfc_start_page.html) ·
[IEC 60848:2013](https://webstore.iec.ch/en/publication/3684)

A [auditoria lexical](validacao-lexical.md) regista os resultados do lexer,
do frontend e do RuSTy. As sondas lexicais são controlos da ferramenta.
A exigência de ST e cinco espelhos aplica-se aos 27 cenários funcionais.

## Área de declarações VAR

Cada POU tem uma área de declarações e outra de implementação. A primeira
contém o cabeçalho da POU e os blocos de variáveis, com tipos, inicializações,
qualificadores e instâncias de blocos funcionais. A segunda contém as
instruções e o fecho da POU. Juntas formam um ficheiro ST compilável.
As declarações globais e os tipos partilhados ficam no preâmbulo do caso.
Em bancadas com I/O físico, as ligações ficam num perfil ou numa variante
identificada. As entradas e saídas lógicas do núcleo continuam testáveis
sem escolher uma placa no CodeStudio.

O modelo já permite editar as duas áreas e verificar a fonte composta.
Em POUs com parâmetros, use os blocos aplicáveis, como VAR_INPUT,
VAR_OUTPUT e VAR_IN_OUT. Mantenha VAR_TEMP, CONSTANT, RETAIN e PERSISTENT
visíveis na declaração sempre que alterarem o ciclo de vida da variável.
[Modelo de declaração](templates/declarations.st.inc) ·
[Modelo de implementação](templates/body.st.inc) ·
[Verificação executável](oracles/run_lexical.py)

No banco, o ficheiro composto é gerado antes da importação ou compilação.
Uma futura apresentação em dois painéis do CodeStudio edita o mesmo
conteúdo e preserva os blocos, comentários e intervalos de origem. O
requisito de VAR já tem suporte no formato de trabalho do banco.

## Fronteira de estado e sondas

Segundo a IEC 61131-3, variáveis `VAR` de um `PROGRAM` conservam o valor
entre varrimentos cíclicos; apenas `VAR_TEMP` é reinicializado por chamada.
A VM atual do DendriForge reinicializa `VAR` local de `PROGRAM` a cada
varrimento. Por isso, o banco guarda o estado interno persistente, como
`PhaseStart`, `WasRunning` e `Armed`, em `VAR_GLOBAL` até à correção
prevista na Fase 4.3.

Para uma construção que o parser rejeite ou preserve como `Foreign`
(`ARRAY[1..3]`, `WSTRING`, `D#`/`TOD#`, `DT#`, `VAR_EXTERNAL`, `CLASS`,
`REF_TO`, `**`, `CONFIGURATION`), cada cenário mantém um **núcleo executável**
com seis vistas, VM, RuSTy e comparação com `trace.csv`. Uma sonda isolada
em `exceptions/` ou `st/probe_*.st` regista a construção e a etapa exata
da divergência: léxico, parser, ASL, emissão ou execução. A sonda não
substitui o núcleo executável.

O comando `python3 docs/scripts/st/oracles/run.py` verifica ligações
Markdown, a auditoria lexical, os testes comuns e todos os casos. Aceita
`--case ST-NNN`, `--compose` e opções de compiladores e esquemas.
[Runner do banco](oracles/run.py) ·
[Oráculo partilhado](oracles/st_common.py) ·
[Construtor de diagramas](oracles/diagram_builder.py) ·
[Testes comuns](oracles/test_common.py) ·
[Contratos Rust do banco](../../../crates/dendri-sync/tests/st_bank_contracts.rs)

## Ficheiros previstos por cenário

| Caminho em ST-NNN | Conteúdo |
|---|---|
| README.md e trace.csv | Contrato de entradas, estados, saídas e falhas. Traço esperado por varrimento com relógio virtual |
| st/&lt;pou&gt;.decl.st.inc e st/&lt;pou&gt;.body.st.inc | Área de declarações e implementação de cada POU. Fonte .st composta para o compilador |
| ld/ | Redes editáveis de contactos, bobinas e caixas em `<pou>.ladder` (IR estrutural do frontend Ladder) e espelho PLCopen TC6 XML `<LD>` em `<pou>.xml` (IEC 61131-10) |
| fbd/ | Redes de blocos com portas tipadas e ordem observável. PLCopen XML como formato de intercâmbio candidato |
| sfc/ | Carta de implementação com etapas, ações, transições e política de evolução por varrimento |
| cfc/ | Diagrama livre editável, com geometria, ligações, realimentação e ordem de execução explícitas |
| grafcet/ | Especificação sequencial com etapas, recetividades, ações e traço das situações estáveis |

O README de cada caso identifica os artefactos editáveis e as ferramentas
usadas. Os espelhos em PLCopen XML (`ld/*.xml` e `fbd/*.xml`) são validados contra
o esquema `tc6_xml_v201.xsd` pelo [gerador LD XML](oracles/ld_xml.py), preparando
o terreno para o futuro importador/lexer XML diretamente sobre a ASL (`PouBody::Network`),
enquanto a UI (`LadderPlc`) continua a editar diretamente a ASL. Em `ld/*.ladder`,
contactos de entrada e segurança, intertravamentos, memórias, temporizadores,
contadores, comparações e bobinas de saída ficam em rungs de `NETWORK OB_MAIN`,
reservando `STRUCTURED_POU` para funções algorítmicas puras (CRC, *parsing*,
matemática ou tabelas).
Para CFC, conserve o ficheiro editável do ambiente escolhido e a ordem de
execução da rede, pois esta pode depender da topologia ou de configuração
explícita. [IEC 61131-10:2019](https://webstore.iec.ch/en/publication/33034) ·
[Ordem de execução em CFC](https://content.helpme-codesys.com/en/CODESYS%20CFC/_cds_dlg_properties_cfc_execution_order.html)

Ao persistir um projeto DendriForge, use o escritor de ASL e a versão ASL
0.0.1. Na fase 4.2, reabra o TOML com o leitor de produção e valide antes
de pedir as saídas geradas. Para ST, use CodeStudio ou a API de importação
ST do projeto. O comando import-dir hoje documenta apenas C++, MicroPython
e Rust. [Persistência do projeto](../../../crates/dendri-project/src/lib.rs) ·
[CLI](../../../crates/dendri-cli/src/main.rs)

## Como comparar os seis espelhos

- Fixar os nomes e tipos das entradas e saídas, o estado inicial, o período
  de varrimento, o relógio virtual, o tratamento de reinício e os estímulos
  de falha. Comparar primeiro ao nível das unidades lógicas. Ensaiar as
  escalas analógicas, polaridades, PWM e ligações físicas nos perfis de I/O.
- Conservar um só traço esperado por variante para os pontos observáveis partilhados.
  Registar, quando o caso exige, as escritas em ordem, bytes, transições,
  instantes, estado retido, tempo limite e recuperação. Para protocolos e
  periféricos, alimentar todas as vistas com os mesmos dados simulados.
- Em LD, FBD e CFC, explicitar a ordem de escrita quando dois elementos
  disputam a mesma saída. Em FBD/CFC, conferir instâncias, tipos dos pinos,
  EN/ENO quando aplicável e pontos de realimentação. Uma rotina de I²C,
  UART, Modbus ou TinyML pode ficar numa caixa auxiliar se o contrato e o
  oráculo dessa caixa estiverem identificados. O diagrama tem de mostrar
  a lógica principal sob teste.
- Em SFC, declarar se o caso observa uma evolução por varrimento ou
  evolução até à estabilidade. Em GRAFCET, validar condições iniciais,
  recetividades, disparos simultâneos, reativação e situações transitórias
  até estabilizar. Comparar saídas no ponto de observação acordado.
  [IEC 60848:2013, regras de evolução](https://www.standards.iteh.ai/catalog/standards/iec/0bdc2d92-20ae-4d95-8e47-d4fc45bf32b8/iec-60848-2013)

O DendriForge apresenta LD como rede estrutural e usa hoje o mesmo
SfcChart para SFC e a vista GRAFCET. A projeção atual seleciona por
prioridade quando duas transições disputam a mesma etapa de origem.
Para GRAFCET, codifique exclusividade nas próprias recetividades quando
esta fizer parte da especificação. Se o caso exigir disparos
simultâneos que o motor não reproduza, conserve o traço IEC 60848 como
oráculo e registe a divergência. A criação e validação de FBD e CFC
ficam previstas em formatos editáveis, pois não há frontends nativos
para essas duas vistas no registo atual.
[Registo de linguagens](../../../crates/dendri-frontend-core/src/traits.rs) ·
[Contrato SFC](../../lbc/sfc.md) ·
[Projeção de transições](../../../crates/dendri-lang-sfc/src/projection.rs)

Para dar um espelho como verificado, reabra o artefacto editável e
compare o traço com o mesmo oráculo do ST. Uma tradução que preserve
apenas o ST num bloco de texto fica registada como preservação, sem
contar como rede LD ou carta SFC. O modelo de VAR foi ensaiado e gerou
precisamente esse tipo de saída nas duas traduções.
[Resultado das sondas](validacao-lexical.md#projeção-visual-do-modelo)

## Plano dos 27 cenários industriais

Cada linha define o comportamento a comparar em ST e nos cinco espelhos.
As construções incluem alvos já exercitados e sondas de portabilidade.
O estado observado para cada construção fica na auditoria, com a etapa
em que surgem diferenças. [Auditoria lexical](validacao-lexical.md)

| Caso | Cenário industrial | Léxico e mecanismos de ST | Oráculo comum |
|---|---|---|---|
| [ST-001](ST-001/README.md) | Baliza de alarme / torre Andon | `PROGRAM`, `VAR`, `BOOL`, `TIME`, `T#` e comentários `(* *)`, `//` e `/* */` por dialeto | Nível inicial, polaridade e alternância nos limites do período |
| [ST-002](ST-002/README.md) | Encoder e telemetria de eixo | Bases `2#`/`8#`/`16#`, `INT`/`UINT`/`DINT` tipados, `MOD`, `SHL`/`SHR` | Flancos, sentido, saturação e ordem dos bytes |
| [ST-003](ST-003/README.md) | Calibração analógica de transmissor e variador | `REAL`/`LREAL`, expoentes, conversões explícitas, escala e `LIMIT` | Extremos da entrada, saturação e resolução da saída por perfil |
| [ST-004](ST-004/README.md) | Arranque estrela-triângulo | Instâncias `TON`/`TOF`/`TP`, `IN :=`, `PT :=`, campos `.Q`/`.ET` | Comutação com tempo morto, exclusão entre contactores, pulso de aviso, ventilação temporizada e cancelamento |
| [ST-005](ST-005/README.md) | Arranque e paragem com alarme retido e contagem | `R_TRIG`/`F_TRIG`, `SR`/`RS`, `CTU`, incremento explícito e `VAR RETAIN` | Uma contagem por pressão estável, prioridades de set/reset e efeito do reinício |
| [ST-006](ST-006/README.md) | Marcador Andon de sete segmentos | `ARRAY`, intervalos como `0..9`, máscaras tipadas e acesso indexado | Sequência de dígitos, máscaras e varrimento sem dois dígitos ativos |
| [ST-007](ST-007/README.md) | Semáforo de cais de carga para empilhadores | `BOOL`, `AND`/`OR`/`XOR`/`NOT`, `:=`, `CASE` e guardas exclusivas | Pedido memorizado, tempo mínimo e exclusão entre verdes |
| [ST-008](ST-008/README.md) | Painel matricial de baía de carga | `ARRAY`, conversão `WORD`/`BYTE`, `SHL`/`SHR`, `ROL`/`ROR` e máscaras | Ordem dos bytes SPI, endereços de linha e tempo de refrescamento |
| [ST-009](ST-009/README.md) | Terminal de operador e impressora de etiquetas | `STRING`, `WSTRING`, cadeias UTF-8 e funções da edição 4, escapes `$R`/`$N`, `FUNCTION` e argumentos nomeados | Destino, formatação, truncagem em fronteira válida e bytes exatos do pacote de impressão |
| [ST-010](ST-010/README.md) | Gestor de receitas em memória paginada | `STRUCT`, `FUNCTION_BLOCK`, `ARRAY OF BYTE`, `VAR_TEMP` e ligações de saída `=>` | Identidade e ordem das páginas alteradas, comandos e bytes escritos, recuperação após falha de escrita |
| [ST-011](ST-011/README.md) | Termóstato de câmara frigorífica | `CONSTANT`, comparações `<`/`<=`/`>=`/`<>`, banda morta e `TON` | Histerese, intervalo mínimo antes do rearranque e resposta a falha simulada da PT100 |
| [ST-012](ST-012/README.md) | Tapete rolante com contagem de lotes | `IF`/`ELSIF`/`ELSE`, `CASE`, `CTU`/`CTUD` e detetor de flanco | Uma peça por flanco, lote cheio, paragem e reposição |
| [ST-013](ST-013/README.md) | Agendador industrial de múltiplas zonas | `FOR`/`TO`/`BY`, `WHILE`, `REPEAT`, `EXIT`/`CONTINUE` e sondas `DATE`/`TOD`/`DT` | Janela sazonal, passagem de dia, cancelamento e prioridade de bloqueios |
| [ST-014](ST-014/README.md) | Linha de enchimento e acabamento de garrafas | Enumeração em `TYPE`, tabela de etapas, quadros de estado da HMI e máquina de estados | Encher, colocar tampa, etiquetar e ejetar. Confirmar avanço, reação a falha, alarme e tempo limite por etapa |
| [ST-015](ST-015/README.md) | Estação pneumática multissequência | Enumeração em `TYPE`, `CASE`, temporização e retenção | Receitas `A+ A− B+ B−`, `A+ B+ A− B−` e variantes. Ordem das bobinas, intertravamento e paragem |
| [ST-016](ST-016/README.md) | Variador de velocidade por Modbus RTU | `WORD`/`BYTE`, registos, CRC-16 e temporização | Tramas válidas, silêncio com CRC inválido, exceções, escrita parcial e watchdog |
| [ST-017](ST-017/README.md) | Controlo de nível em silo portuário ou reservatório | `FUNCTION`, `RETURN`, histerese e deteção de estados contraditórios | Encher ou purgar conforme a variante, reter em banda e reagir a sensor inválido |
| [ST-018](ST-018/README.md) | Célula PLC com unidade remota por Modbus TCP | `NAMESPACE`/`END_NAMESPACE`, `USING`, FB de comunicação e temporização de retentativa | MBAP e ID de transação, descarte de resposta antiga, perda da ligação e ressincronização |
| [ST-019](ST-019/README.md) | Elevador industrial de carga de seis pisos | FIFO em `ARRAY`, `INTERFACE`, `IMPLEMENTS`, `METHOD`, sondas `OVERRIDE`/`FINAL` e falhas retidas | Ordem de pisos, dupla chave no piso 0, obstrução, porta forçada, emergência e reposição |
| [ST-020](ST-020/README.md) | Nó de sensores de central hidráulica | `CLASS` e `FUNCTION_BLOCK`, `EXTENDS`, `SUPER`, `THIS`, `VAR_IN_OUT`, `REF_TO`, buffer circular e divisão inteira | Janela parcial e completa, escalas inteiras e alarmes equivalentes entre canais |
| [ST-021](ST-021/README.md) | Servidor HTTP de telemetria de linha | `STRING`, análise de texto, `PUBLIC`/`PRIVATE`/`PROTECTED` e portas de transporte explícitas | Códigos 200/400/404/405/409, comprimento do corpo, TCP fragmentado e invariantes do estado |
| [ST-022](ST-022/README.md) | Inferência TinyML para manutenção preditiva | Tabelas `CONSTANT`, índices e aritmética inteira com sinal em `SINT`/`DINT` | Logits bit a bit, saturação, arredondamento simétrico e desempate |
| [ST-023](ST-023/README.md) | Leitor de códigos de barras e consola RS-232 | `STRING`, escapes `$R`/`$L`/`$00` e `ARRAY OF BYTE` para dados binários | CR/LF, edição, limite da linha e receção de octetos NUL |
| [ST-024](ST-024/README.md) | Anticolisão ultrassónica de AGV ou ponte rolante | `TIME`/`LTIME`, cálculo inteiro, `EXPT`/`**` e interface de PWM | Distância, eco ausente ou fora de gama, rampa, paragem simulada e recuperação por variante |
| [ST-025](ST-025/README.md) | Célula de inspeção por visão artificial | FB de comunicação, buffers de bytes, `REF()`, `NULL`, desreferenciação `^`, CRC e média móvel exponencial | Cinco quadros de referência, observações ordenadas, rejeição de quadros inválidos e paragem simulada por perda de observação ou ligação |
| [ST-026](ST-026/README.md) | Estação de dosagem química assíncrona | `VAR_GLOBAL`, `VAR_EXTERNAL`, escalonamento, FB de sensor, `TIME` e watchdog | Espera de conversão, CRC, amostra inválida, comando de válvula e supervisão |
| [ST-027](ST-027/README.md) | Acionamento de motor ou válvula com múltiplos perfis | `CONFIGURATION`, `RESOURCE`, `TASK`, endereçamento `AT %I…`/`AT %Q…`, escalas e tipagem fixa | Comando lógico comum, escala e PWM por perfil, inversão apenas com PWM a zero |

### Continuidade com os bancos anteriores

- **ST-007** regista no [traço](ST-007/trace.csv) as chamadas da guarda de
  ocupação, incluindo as recusas. Um `IF` explícito protege a chamada a
  `CheckClear` e reproduz o curto-circuito dos oráculos de origem.
  [CPP-007](../cpp/CPP-007/README.md) · [MPY-007](../micropython/MPY-007/README.md)
- **ST-009 e ST-010** deslocam o transporte para interfaces simuladas de
  impressão e de armazenamento de receitas. Mantêm a comparação de
  texto, alinhamento, truncagem, endereços, comandos e dados escritos.
  [CPP-009](../cpp/CPP-009/README.md) · [CPP-010](../cpp/CPP-010/README.md) ·
  [MPY-009](../micropython/MPY-009/README.md) · [MPY-010](../micropython/MPY-010/README.md)
- **ST-014** associa os antigos quadros de animação aos estados da HMI.
  A sequência de garrafas terá também uma sonda de SFC textual para
  `INITIAL_STEP`, `STEP`, `TRANSITION` e `ACTION`. O teste do frontend
  DendriForge usa a sua notação `SFC_CHART`.
  [CPP-014](../cpp/CPP-014/README.md) · [MPY-014](../micropython/MPY-014/README.md) ·
  [Contrato SFC](../../lbc/sfc.md)
- **ST-015** começa pela receita comum `A+ B+ A− B−`. As outras receitas
  são selecionadas pelo nome e pela ordem das bobinas, pois os índices
  identificam movimentos diferentes nos dois bancos. Uma variante com
  movimentos simultâneos exercita as guardas e a evolução do GRAFCET.
  [CPP-015](../cpp/CPP-015/README.md) · [MPY-015](../micropython/MPY-015/README.md)
- **ST-017** separa os estímulos do reservatório e do silo. Cada variante
  exercita a retenção na banda, a exclusão entre enchimento e purga e a
  reação a sensores contraditórios segundo o seu próprio contrato.
  [CPP-017](../cpp/CPP-017/README.md) · [MPY-017](../micropython/MPY-017/README.md)
- **ST-024 e ST-025** mantêm, respetivamente, o cálculo a partir do eco
  e a separação entre o produtor de observações e o controlador. Na
  inspeção, o dispositivo de visão produz deteções e o PLC consome-as,
  verificando ordem, integridade e idade. O banco injeta perdas e atrasos
  nos dois casos e compara a reação por varrimento.
  [CPP-024](../cpp/CPP-024/README.md) · [CPP-025](../cpp/CPP-025/README.md) ·
  [MPY-024](../micropython/MPY-024/README.md) · [MPY-025](../micropython/MPY-025/README.md)
- **ST-026** usa o traço do MPY para a conversão assíncrona e a supervisão
  durante a espera. Os dois oráculos servem para os pontos comuns de
  histerese, CRC, válvula e limite contínuo de abertura.
  [CPP-026](../cpp/CPP-026/README.md) · [MPY-026](../micropython/MPY-026/README.md)

## Ordem de trabalho

1. Usar o modelo VAR e as sondas lexicais como controlo inicial.
2. Usar [ST-001](ST-001/README.md) como referência de lógica cíclica e
   construir ST-004, ST-007 e ST-015 com os cinco espelhos. Os três casos
   acrescentam FB com memória, escolhas mutuamente exclusivas e evolução
   sequencial com falha.
3. Continuar os casos de I/O, processos e comunicações, com os transportes
   simulados nos oráculos e as diferenças entre CPP e MPY explicitadas
   por caso. Incluir em paralelo os candidatos de léxico com lacunas
   registadas.
4. Na 4.2, gravar e reabrir ASL, executar e reimportar cada espelho onde
   houver frontend correspondente. Registar o primeiro ponto de divergência
   e o traço observado. Encaminhar lacunas à 4.3 e reexecutar a matriz na 4.4.
