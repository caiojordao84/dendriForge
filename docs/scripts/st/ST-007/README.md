# ST-007 · Semáforo de cais de carga para empilhadores

Dois empilhadores podem pedir passagem em sentidos opostos num corredor
de acesso ao cais. Cada sentido tem um botão e um semáforo de duas cores.
Em repouso, ambos ficam vermelhos. O PLC memoriza os pedidos, escolhe um
sentido de cada vez e aguarda a libertação do corredor antes de abrir o
próximo verde. O ensaio usa entradas lógicas e relógio virtual, sem placa.

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [Declarações VAR](st/dock.decl.st.inc) · [Implementação](st/dock.body.st.inc) · [Fonte composta](st/dock.st) |
| LD | [Rede Ladder](ld/dock.ladder) com 20 linhas de contactos, bobinas, comparações e chamadas condicionais |
| FBD | [PLCopen XML 2.01](fbd/dock.xml) com 41 blocos, portas `EN` e `ENO` e ordem de execução explícita |
| SFC | [Carta SFC](sfc/dock.sfc) com quatro etapas, incluindo o arranque, e duas guardas exclusivas de abertura |
| CFC | [Diagrama editável em draw.io](cfc/dock.drawio) com blocos numerados e realimentação tracejada para o próximo varrimento |
| GRAFCET | [Especificação editável em draw.io](grafcet/dock.drawio) com divergência seletiva, ações e recetividades até à situação estável |

A função `CheckClear` também tem [declarações](st/check-clear.decl.st.inc)
e [corpo](st/check-clear.body.st.inc) separados. Em draw.io, **Editar dados**
permite alterar as operações, as portas e as ações executadas pelo oráculo.

## Contrato de varrimento

| Símbolo | Tipo | Significado |
|---|---|---|
| `Now` | `TIME` | Instante monotónico não negativo. O relógio pode começar acima de zero |
| `ReqIn`, `ReqOut` | `BOOL` | Botões de entrada e saída, ativos a nível alto |
| `Occupied` | `BOOL` | Ocupação simulada do corredor. Inibe uma nova abertura e preserva os pedidos |
| `InGreen`, `OutGreen` | `BOOL` | Verdes de entrada e saída, mutuamente exclusivos |
| `InRed`, `OutRed` | `BOOL` | Complemento do verde do respetivo sentido |
| `WaitIn`, `WaitOut` | `BOOL` | Pedidos ainda por servir após a atualização das luzes |
| `PreferOut` | `BOOL` | Se verdadeiro, a saída vence o próximo empate |
| `GuardCalls` | `INT` | Número de consultas à ocupação neste varrimento, zero ou uma |
| `PhaseStart` | `TIME` | Instante de entrada na fase atual |

1. **Captura.** Cada flanco ascendente memoriza um pedido, mesmo no primeiro
   varrimento. Largar o botão mantém o pedido. Vários pulsos do mesmo lado
   ocupam uma única posição. Um botão mantido gera um único pedido.
2. **Vermelho total.** O primeiro varrimento e cada fim de verde iniciam
   **250 ms** de vermelho nos dois sentidos. Sem pedidos, o vermelho mantém-se.
   Quando o intervalo termina e há procura, o PLC consulta a ocupação uma vez
   por varrimento até poder abrir.
3. **Escolha.** `WantIn XOR WantOut` identifica um pedido único. Com dois
   pedidos, o primeiro empate após arranque favorece a entrada. Cada verde
   dá prioridade futura ao sentido oposto. Só o pedido servido é consumido.
4. **Verde.** O intervalo mínimo é **1 s**. Havendo um pedido contrário,
   o verde termina no primeiro varrimento a partir desse limite. Sem esse
   pedido, dura **3 s**. Um novo flanco do próprio lado fica servido se a luz
   continuar verde. Se coincidir com o fecho, fica pendente.
5. **Observação.** O `CASE` escolhe uma única fase por varrimento e o operador
   `:=` atualiza a imagem de saídas. Um varrimento atrasado inicia o próximo
   intervalo em `Now`, preservando o vermelho total. No GRAFCET, repor
   `PhaseStart` na entrada da etapa impede uma segunda troca no mesmo instante.

Os tempos são parâmetros do ensaio. A consulta de ocupação controla apenas
a admissão. A simulação observa as lâmpadas no fim do varrimento e não
avalia a cablagem ou o comportamento físico de empilhadores.

## Guardas e continuidade com os bancos anteriores

O caso conserva a retenção por flanco, o verde mínimo e o vermelho total
de [CPP-007](../../cpp/CPP-007/README.md) e
[MPY-007](../../micropython/MPY-007/README.md). O cais abre por procura.
Os pedidos correspondem a sentidos de circulação e as luzes são bicolores.

No ST, um `IF` explícito verifica tempo e procura antes de chamar
`CheckClear`. A função incrementa `GuardCalls` mesmo se recusar a abertura.
O efeito fica independente da avaliação de `AND` e `OR`. Em LD, a linha 5
habilita a chamada. Em FBD e CFC, `EN` habilita a inversão de `Occupied`
e `ENO` regista a execução. No SFC e no GRAFCET, o desempate exclui uma
das duas guardas antes da consulta. As ações publicam a contagem e repõem
o contador para a avaliação seguinte.

## Reproduzir

O [traço comum](trace.csv) contém **105 varrimentos em nove cenários**,
com tempos em microssegundos. Inclui pulsos breves, botão mantido,
empates nas duas prioridades, ocupação, flanco no fim do verde, pedidos
na fronteira de 1 s e varrimentos atrasados. Das 33 consultas, seis
encontram o cais ocupado. Cada cenário inicia uma instância nova.

Execute na raiz do repositório. Use `--compose` depois de editar os fragmentos.

```sh
python3 docs/scripts/st/oracles/run_007.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_007_dock
python3 docs/scripts/st/oracles/run.py --case ST-007
```

O [teste Rust](../../../../crates/dendri-sync/tests/st_bank_contracts.rs)
grava e reabre ST, LD e SFC em ASL TOML 0.0.1, valida cada modelo e
compara os nove valores observáveis na VM. Também testa a reimportação
de ST e LD emitidos como ST e repete a carta SFC com as transições em
ordem inversa para detetar dependência da ordem de declaração.

O [oráculo Python](../oracles/run_007.py) verifica primeiro o CSV com um
conjunto de pedidos pendentes e prazos. Compila a fonte original e as
projeções ST, LD e SFC para ST com RuSTy 1.0.8. Executa as ligações dos
ficheiros FBD e CFC e as situações estáveis do GRAFCET. O modelo PLCopen
do Beremiz reabriu os 72 elementos da rede. Para repetir a validação XSD
com `xmllint`, passe `--tc6-schema /caminho/tc6_xml_v201.xsd` e
`--drawio-schema /caminho/mxfile.xsd` ao oráculo.
[Esquema PLCopen do Beremiz](https://github.com/beremiz/beremiz/blob/b857b7f/plcopen/tc6_xml_v201.xsd) ·
[Esquema draw.io](https://www.drawio.com/mxfile.xsd)

### Fronteira registada para a 4.2

O SFC nativo passa na VM e a sua projeção ST passa no RuSTy. Numa
verificação adicional, a reimportação dessa projeção como ST na VM
reproduziu a [perda de estado local do ST-001](../ST-001/README.md#divergência-registada-para-a-42).
No segundo varrimento de `idle_and_full_green`, `PhaseStart` vale
249 999 µs em vez de 0 µs porque a etapa inicial volta a executar.
