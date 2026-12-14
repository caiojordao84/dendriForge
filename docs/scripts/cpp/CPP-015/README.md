# CPP-015 · Estação pneumática multi-sequência

Dois cilindros pneumáticos de duplo efeito são comandados por eletroválvulas
5/2 biestáveis. O script seleciona uma de quatro sequências e confirma cada
movimento nos fins de curso efetivamente envolvidos no passo.

| Ficheiro | Perfil |
|---|---|
| [cpp-015-pneumatic-station.cpp](cpp-015-pneumatic-station.cpp) | C++ portátil com HAL para GPIO e relógio |
| [cpp-015-arduino-pneumatic-station.cpp](cpp-015-arduino-pneumatic-station.cpp) | Arduino Uno com GPIO do core AVR |

## Sequências

| Modo | Passo 1 | Passo 2 | Passo 3 | Passo 4 |
|---|---|---|---|---|
| 0 | A+ (A1) | B+ (B1) | A− (A0) | B− (B0) |
| 1 | A+ e B+ (A1 e B1) | A− (A0) | B− (B0) | — |
| 2 | A+ (A1) | B+ (B1) | A− e B− (A0 e B0) | — |
| 3 | A+ (A1) | A− (A0) | B+ (B1) | B− (B0) |

Um novo acionamento de Start é aceite em repouso com Stop e Emergência
fechados e ambos os cilindros recuados (A0 e B0 ativos, A1 e B1 inativos).
O seletor é lido nessa altura e fica memorizado até terminar o ciclo. Manter
Start premido após um ciclo ou ao regressar à posição inicial mantém a
estação em repouso até à próxima pressão.

As bobinas do novo passo são comandadas no mesmo ciclo de leitura em que
o estado muda, após desligar as bobinas que deixaram de ser pedidas. Cada
passo tem até 3000 ms para confirmar os fins de curso. Uma confirmação aos
3000 ms ainda é aceite. A transição exige 500 ms consecutivos de confirmação,
contados a partir da primeira leitura em que todos os alvos do passo estão
ativos. Se um alvo deixar de ser confirmado, a espera reinicia dentro do
prazo original. Sem confirmação aos 3000 ms, ou com a primeira confirmação
observada depois desse prazo, o movimento entra em falha.

Stop cancela o ciclo e desliga as bobinas sem registar falha. A abertura
do contacto de Emergência ou leituras contraditórias de um cilindro desligam
as bobinas e retêm a falha. Emergência tem prioridade sobre o conflito.
Um novo acionamento de Reset com Emergência fechada e fins de curso
coerentes limpa a falha. Um novo ciclo continua a exigir posição inicial e
uma nova pressão de Start. Uma válvula biestável pode manter a posição do
carretel depois de o programa desligar a bobina.

## Cobertura C++

`enum` e `enum class` com tipo subjacente `uint8_t`, `switch` com
`case` e `default`, temporização sem bloqueio por subtração em `uint32_t`,
operações de máscara e intertravamento booleano.

## Mapeamento de pinos

As entradas usam pull-up. Um contacto fechado ao GND é lido como `LOW`.
Nos botões normalmente abertos (NA), isso significa premido. Nos botões
normalmente fechados (NF), significa repouso. As saídas são ativas em
`HIGH`.

| Sinal | HAL portátil | Arduino Uno | Interpretação |
|---|---|---|---|
| Sensores A0, A1, B0, B1 | 0–3 | D2–D5 | `LOW` indica fim de curso ativo |
| Seletor, bits 0 a 3 | 4–7 | D6–D9 | `LOW` liga cada bit. Os valores de 4 a 15 geram falha ao arrancar |
| Emergência | 8 | D12 | NF. `HIGH` indica contacto aberto |
| Start | 9 | D10 | NA. `LOW` indica botão premido |
| Stop | 10 | D11 | NF. `HIGH` indica contacto aberto |
| Reset | 11 | A0 | NA. `LOW` indica botão premido |
| Bobinas A+, A−, B+, B− | 12–15 | A1–A4 | Saídas intertravadas por cilindro |
| Indicador de ciclo | 16 | A5 | Ligado durante a execução |
| Indicador de falha | 17 | D13 | Emergência, conflito ou modo inválido |
| Indicador de timeout | 18 | D13 | O Uno partilha o LED D13 para todas as falhas |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-015.cc) cobre os quatro modos, os
movimentos simultâneos, o seletor memorizado, Start fora da posição inicial,
intertravamento a cada escrita, perda de um fim de curso, limites de
temporização, *wraparound*, Stop, Emergência e Reset. O
[oráculo do Uno](../oracles/check_uno.py) compila o firmware para
`arduino:avr:uno` e verifica em simavr a sequência alternada, as transições
das bobinas, a polaridade das entradas, Stop, Emergência, Reset e timeout.

A importação das duas variantes para ASL está pendente. O parser C++
do dendriForge rejeita as listas de inicialização em `return {…}` e nas
tabelas de pinos.
