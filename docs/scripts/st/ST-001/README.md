# ST-001 · Baliza de alarme Andon

A baliza pisca enquanto o pedido de alarme estiver ativo. A saída lógica
`LampOn` indica se a luz está acesa. A saída `LampLevel` adapta esse estado
à polaridade da ligação. O núcleo usa entradas lógicas e um relógio
fornecido pela tarefa PLC, o que permite testar o mesmo caso sem placa.

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/andon.decl.st.inc) · [Implementação](st/andon.body.st.inc) · [Fonte composta](st/andon.st) |
| LD | [Rede Ladder](ld/andon.ladder) com seis linhas numeradas, contactos, bobinas e caixa de transferência de `TIME` |
| FBD | [PLCopen XML 2.01](fbd/andon.xml) com blocos ligados por portas e ordem de execução explícita |
| SFC | [Carta SFC](sfc/andon.sfc) com etapas `Idle`, `Dark` e `Lit`, ações cíclicas e carimbo de tempo na entrada |
| CFC | [Diagrama editável em draw.io](cfc/andon.drawio) com ordem de execução numerada e realimentação tracejada para o varrimento seguinte |
| GRAFCET | [Especificação editável em draw.io](grafcet/andon.drawio) com etapa inicial, ações, recetividades e transições até à situação estável |

O ST, LD e SFC usam os frontends do DendriForge. O FBD é reaberto pelo
modelo PLCopen do Beremiz. Os ficheiros CFC e GRAFCET guardam a geometria,
os conectores e as propriedades que o oráculo executa. Em draw.io, use
**Editar dados** para alterar uma operação, recetividade ou porta.
[CODESYS CFC, ordem explícita de execução](https://content.helpme-codesys.com/en/CODESYS%20CFC/_cds_dlg_properties_cfc_execution_order.html) ·
[IEC 60848:2013](https://webstore.iec.ch/en/publication/3684) ·
[Formato draw.io](https://www.drawio.com/docs/reference/file-format/) ·
[Modelo PLCopen do Beremiz](https://beremiz.org/doc)

## Contrato de varrimento

| Símbolo | Tipo | Contrato |
|---|---|---|
| `AlarmRequest` | `BOOL` | Habilita o ciclo enquanto verdadeiro |
| `ActiveHigh` | `BOOL` | Verdadeiro para uma saída ativa em nível alto |
| `Now` | `TIME` | Instante monotónico e não negativo, amostrado uma vez por varrimento |
| `OnTime`, `OffTime` | `TIME` | Duração mínima dos estados aceso e apagado |
| `LampOn` | `BOOL` | Estado lógico da lâmpada após o varrimento |
| `LampLevel` | `BOOL` | Nível elétrico pretendido após o varrimento |

- A primeira ativação inicia uma fase apagada completa. A baliza muda
  de estado no primeiro varrimento em que o tempo decorrido atinge a
  duração configurada.
- Um varrimento atrasado produz no máximo uma comutação. A duração da
  próxima fase conta a partir dessa comutação efetiva. Esta é a política
  do CPP-001. O MPY-001 preserva a referência temporal anterior, pelo que
  os testes equivalentes entre bancos usam os instantes nominais.
- Retirar o pedido ou configurar uma duração menor ou igual a zero
  apaga a baliza no mesmo varrimento. A próxima ativação reinicia a fase
  apagada. Uma alteração de polaridade afeta logo o nível de saída.
- `PhaseStart` e `WasRunning` são globais no ST e LD para conservar o
  estado entre chamadas de `OB_MAIN` na VM. No SFC, o estado de evolução
  pertence à carta. O teste inicia uma instância nova por cenário.
  Em bancada, o integrador fornece `Now` e liga `LampLevel` no perfil
  de I/O. Reinicie o controlador em conjunto com a referência do relógio.
  [CPP-001](../../cpp/CPP-001/README.md) · [MPY-001](../../micropython/MPY-001/README.md)

| Perfil no traço | Polaridade | Apagado / aceso | Nível inicial após o primeiro varrimento |
|---|---|---|---|
| Normal | Alta | 500 ms / 500 ms | 0 |
| Invertido CPP | Baixa | 800 ms / 200 ms | 1 |
| Invertido MPY | Baixa | 200 ms / 200 ms | 1 |

A carta SFC faz uma evolução por varrimento. No GRAFCET, a perda de
`Ready` exclui as recetividades de comutação. Ao entrar em `Dark` ou
`Lit`, repor a referência temporal impede uma segunda comutação no
mesmo instante. Comparam-se os valores após a situação estabilizar.

## Reproduzir

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) tem
44 varrimentos em seis cenários. Cobre os três perfis, instantes antes
e no limite da fase, atrasos, desativação no limite, duração inválida,
reativação e alteração de polaridade. Os tempos do CSV estão em
microssegundos.

```sh
cat docs/scripts/st/ST-001/st/andon.decl.st.inc docs/scripts/st/ST-001/st/andon.body.st.inc > docs/scripts/st/ST-001/st/andon.st
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test cross_language_contracts st_001_andon
python3 docs/scripts/st/oracles/run_001.py
```

O teste Rust grava e reabre cada modelo nativo em TOML pela API de
produção de ASL 0.0.1. Confere a estrutura LD/SFC, valida o projeto e
corre o traço na VM. O [oráculo Python](../oracles/run_001.py) executa
a fonte ST e as projeções LD e SFC compiladas com RuSTy 1.0.8, e avalia
diretamente as ligações dos ficheiros FBD, CFC e GRAFCET. Aceita
`--tc6-schema /caminho/tc6_xml_v201.xsd` e
`--drawio-schema /caminho/mxfile.xsd` para repetir a validação por XSD
com `xmllint`. Os comentários ST foram verificados nos modos `iec-ed3`
e `rusty`.
[Esquema TC6 usado pelo Beremiz](https://github.com/beremiz/beremiz/blob/b857b7f/plcopen/tc6_xml_v201.xsd) ·
[Esquema draw.io](https://www.drawio.com/mxfile.xsd)

### Divergência registada para a 4.2

O SFC nativo passa na VM e a sua projeção ST passa no RuSTy. Ao
reimportar essa projeção como ST e executá-la na VM, as variáveis locais
geradas para as etapas são reinicializadas a cada varrimento. A primeira
diferença é aos 525 ms no perfil normal, quando a baliza devia acender.
O teste abaixo reproduz a divergência e está marcado como ignorado na
execução normal da suíte.

```sh
cargo +1.100.0 test --offline --locked -p dendri-sync --test cross_language_contracts st_001_andon_sfc_projected_as_st_preserves_step_state_on_vm -- --ignored
```
