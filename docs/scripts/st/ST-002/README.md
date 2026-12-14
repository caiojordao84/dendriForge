# ST-002 · Encoder e telemetria de eixo

O PLC conta em quadratura 1× e disponibiliza uma trama binária de seis
bytes. Adotei a convenção do MPY-002 para o sentido, a saturação e o
protocolo. O CPP-002 serve de referência para os ensaios de flancos,
acumulação e transmissão de uma amostra após a captura.
[CPP-002](../../cpp/CPP-002/README.md) · [MPY-002](../../micropython/MPY-002/README.md)

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [Declarações VAR](st/encoder.decl.st.inc) · [Implementação](st/encoder.body.st.inc) · [Fonte composta](st/encoder.st) |
| LD | [Rede Ladder](ld/encoder.ladder) com contactos de habilitação, ramos de preset e contagem, caixas de cálculo e publicação |
| FBD | [PLCopen XML 2.01](fbd/encoder.xml) com portas e ordem de execução explícitas, incluindo as quatro funções ST usadas pelos blocos |
| SFC | [Carta SFC](sfc/encoder.sfc) com passo inicial, rearmamento e ação na entrada da etapa de nível alto |
| CFC | [Diagrama editável em draw.io](cfc/encoder.drawio) com ordem numerada, ligações explícitas e realimentação tracejada |
| GRAFCET | [Especificação editável em draw.io](grafcet/encoder.drawio) com etapas, recetividades e ações até obter uma situação estável |

As funções [LimitPosition](st/limit-position.decl.st.inc),
[StepPosition](st/step-position.decl.st.inc), [StepStatus](st/step-status.decl.st.inc)
e [FrameOctet](st/frame-octet.decl.st.inc) também têm declarações e corpo
em ficheiros separados. O CFC e o GRAFCET referenciam estas funções puras.
Em draw.io, os conectores e as propriedades das caixas que o oráculo
executa podem ser alterados em **Editar dados**.
[Formato draw.io](https://www.drawio.com/docs/reference/file-format/) ·
[PLCopen XML](https://www.plcopen.org/standards/xml-echange/)

## Contrato de varrimento

| Símbolo | Tipo | Contrato |
|---|---|---|
| `ChannelA`, `ChannelB` | `BOOL` | Níveis de A e B amostrados no início do varrimento |
| `LoadPosition`, `Preset` | `BOOL`, `DINT` | Carregam a posição de referência, limitada a −10 000…+10 000, e limpam as marcas |
| `Publish` | `BOOL` | Solicita uma trama com a amostra atualizada desse varrimento |
| `Position`, `Status` | `DINT`, `UINT` | Posição limitada e marcas do último flanco contado |
| `FrameReady`, `Tx0`…`Tx5` | `BOOL`, `BYTE` | Indicação de trama pronta e seis octetos pela ordem de envio |

- O contador arma-se depois de observar A baixo. No flanco ascendente
  seguinte, B baixo soma 1 e B alto subtrai 1. Alterações em B com A
  estável e flancos descendentes em A preservam posição e marcas.
- Atingir um limite é uma contagem válida. Tentar ultrapassá-lo conserva
  a posição e marca a saturação desse flanco. O primeiro flanco em
  sentido inverso volta a mover o eixo e atualiza as marcas.
- O preset tem precedência sobre um flanco simultâneo. O nível de A
  continua a ser observado nesse varrimento, pelo que manter A alto
  depois do preset conserva a posição carregada. A publicação observa
  sempre o resultado após a contagem ou o preset.
- Com `Publish` falso, `FrameReady` fica falso e os seis bytes conservam
  a última trama. Se o pedido durar vários varrimentos, cada um
  disponibiliza uma nova amostra. A tarefa da aplicação fornece a
  cadência e o transporte. Em bancada, o perfil de I/O deve fornecer
  níveis que o PLC consiga observar em varrimentos sucessivos.

## Trama

| Bytes | Campo |
|---|---|
| 0–1 | Sincronismo `AA 55` |
| 2–3 | Posição de 16 bits com sinal em complemento de dois, byte mais significativo primeiro |
| 4 | Marcas do último flanco. Bit 0 saturação superior, bit 1 saturação inferior, bit 2 incremento |
| 5 | XOR dos cinco bytes anteriores |

Por exemplo, a posição −2 com marcas a zero gera `AA 55 FF FE 00 FE`.
As declarações exercitam os tipos `INT`, `UINT` e `DINT` e literais
`2#`, `8#` e `16#`. A codificação usa `MOD` para reduzir ao
intervalo do octeto, `SHL` para posicionar a marca de incremento e
`SHR` para extrair o byte alto.

## Verificação

O [traço comum](trace.csv) tem 53 varrimentos em cinco cenários.
Inclui arranque com A alto, mudanças de B fora do flanco, os dois
sentidos, ultrapassagem e recuperação em ambos os limites, presets
extremos de `DINT`, retenção da trama e fronteiras entre bytes.

```sh
python3 docs/scripts/st/oracles/run_002.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test cross_language_contracts st_002_encoder
python3 docs/scripts/st/oracles/run_002.py
```

O teste Rust grava e reabre ST, LD e SFC em ASL TOML 0.0.1, verifica a
estrutura, valida o projeto e corre a VM. O [oráculo Python](../oracles/run_002.py)
compila o ST original com RuSTy 1.0.8, executa o FBD com as funções
embutidas no XML e verifica o CFC e as situações estáveis do GRAFCET.
No RuSTy, a pequena função do oráculo liga a grafia DendriForge
`BIT_XOR` ao XOR de `BYTE`. As conversões usam a biblioteca padrão do
RuSTy. Indique `--stdlib` e, se necessário, `--stdlib-lib` para outra
instalação Linux. O FBD reabriu no modelo Beremiz, e os três ficheiros
XML passaram nos esquemas correspondentes com as opções
`--tc6-schema` e `--drawio-schema`.
[Biblioteca padrão do RuSTy](https://plc-lang.github.io/rusty/libraries.html) ·
[Esquema TC6 usado pelo Beremiz](https://github.com/beremiz/beremiz/blob/b857b7f/plcopen/tc6_xml_v201.xsd) ·
[Esquema draw.io](https://www.drawio.com/mxfile.xsd)

### Fronteiras registadas para a 4.2

As projeções LD e SFC para ST foram reimportadas sem `Foreign` no
DendriForge. O RuSTy 1.0.8 devolveu E007 para a emissão infixa de
`SHL`, `SHR` e `BIT_XOR`, mesmo com o dialeto `rusty`. A execução
do LD e SFC no traço usa as respetivas formas estruturais na VM.

Na carta SFC, as escolhas condicionais ficam em funções tipadas.
Nos ensaios, colocar `IF FrameReady THEN` diretamente numa ação
`N:` fez a VM escrever a trama mesmo com `FrameReady = FALSE`.
As atribuições da carta chamam funções para que o caso estrutural
respeite a mesma semântica de retenção.
