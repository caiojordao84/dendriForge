# Piloto ST-003 · Calibração de transmissor e variador com Ollama

O objetivo foi medir a geração assistida de um núcleo ST por um modelo
local. Este piloto fica fora dos casos concluídos da fase 4.1c. Os cinco
espelhos gráficos e a execução em hardware ficam fora da avaliação.

[Programa para o DendriForge](st/calibration.st) · [Declarações](st/calibration.decl.st.inc) ·
[Corpo](st/calibration.body.st.inc) · [Projeto ASL 0.0.1](calibration.toml) ·
[Respostas do modelo e tempos](attempts.json)

## Resultado da geração

O serviço local Ollama 0.40.22 executou `qwen2.5-coder:7b` (Q4_K_M)
com contexto de 6 144 tokens, temperatura 0 e semente 3. As três
chamadas usaram a mesma instância do modelo. Cada divergência na tabela
representa um varrimento com pelo menos uma das cinco saídas incorreta.

| Tentativa | Tempo da chamada | Tokens gerados | Varrimentos divergentes no RuSTy | Diagnóstico |
|---|---:|---:|---:|---|
| 1 | 41,94 s | 275 | 80 012 / 80 016 | Ordem incorreta de `LIMIT`, alarmes após saturação e saídas sem atribuição. O frontend ST também rejeitou operações entre `DINT` e `LREAL` |
| 2 | 12,66 s | 298 | 32 004 / 80 016 | Passou a ida e volta no frontend, mas selecionava a resolução depois de calcular a saída |
| 3 | 15,57 s | 375 | 0 / 80 016 | Selecionou a resolução antes de usar `Span` e passou o ensaio funcional |

As chamadas somaram **70,17 s**. O carregamento inicial consumiu 30,02 s.
A geração de 948 tokens ocupou 38,24 s, ou 24,79 tokens/s. O restante
corresponde ao processamento dos pedidos e à sobrecarga do serviço.
Estes tempos excluem a revisão, a compilação e os testes.

O pedido inicial especificou os sinais, os limites, as escalas e a fórmula
de quantização. Na primeira correção, o orquestrador forneceu as expressões
tipadas, a ordem de argumentos e o cálculo das grandezas físicas. Na segunda,
indicou o primeiro contraexemplo e a posição correta da seleção de perfil.
Com `Raw = 4001`, `Compact = FALSE` e `Enable = TRUE`, o resultado esperado
era 2 e a segunda versão devolvia 0.

A terceira resposta passou no RuSTy antes da revisão editorial. A versão
entregue conserva a lógica e revê indentação e comentários. Acrescenta
`USING std.iec.math;` porque o validador de projetos precisa dessa importação
para resolver `LIMIT` após reabrir o TOML. O frontend ST aceitava a chamada
sem a importação. O RuSTy 1.0.8 rejeita `USING`, pelo que o ensaio nativo
remove apenas essa diretiva e carrega `selectors.st`.

**Recomendação.** Usar o modelo para rascunhos com contratos explícitos.
Manter o cálculo de referência e a decisão de aprovação independentes da
geração. Este resultado mede um caso de calibração sem estado e não permite
estimar a qualidade de código sequencial ou de protocolos.

## Contrato e ensaio

O transmissor fornece `Raw` em µA. A faixa de 4 000 a 20 000 corresponde
a 0…10 bar e 0…50 Hz. `UnderRange` e `OverRange` comparam a leitura original
com os limites estritos. A pressão e a frequência saturam nos extremos.
`Compact` seleciona 4 095 ou 27 648 como código máximo do variador.
`Enable = FALSE` põe a frequência e o código a zero e mantém a medição.
Os dois perfis e o arredondamento de metades para cima retomam o ensaio
de [CPP-003](../../../cpp/CPP-003/README.md) e a comparação de escalas
de [MPY-003](../../../micropython/MPY-003/README.md).

O [oráculo independente](check.c) percorre os valores de 0 a 20 001 e os
dois extremos de `DINT`, alternando as quatro combinações de perfil e
habilitação sem reiniciar o programa. Exige igualdade exata dos alarmes
e do código e erros absolutos inferiores a 10⁻⁶ bar e 10⁻¹⁰ Hz.

O [verificador](verify.py) reproduz o teste nativo do ST entregue e do
ST regenerado via ASL. Na avaliação também se executaram os mesmos
80 016 varrimentos na VM após reabertura do TOML com a API de produção,
sem divergências. O TOML é uma fotografia do piloto, com período de 10 ms.

Execute na raiz do repositório, com o RuSTy e a sua biblioteca instalados.
Os comandos abaixo não fazem novas chamadas ao modelo.

```sh
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
python3 docs/scripts/st/pilots/ST-003/verify.py
target/debug/dendri validate --report docs/scripts/st/pilots/ST-003/calibration.toml
```
