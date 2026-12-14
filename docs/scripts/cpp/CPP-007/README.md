# CPP-007 · Semáforo com pedido de peões

Modelo didáctico de duas vias, duas travessias, dois botões e dois buzers.
A travessia 1 cruza a via 1 e pode abrir com a via 2 em verde. A travessia 2
cruza a via 2 e pode abrir com a via 1 em verde.

| Ficheiro | Perfil |
|---|---|
| [cpp-007-traffic-light-pedestrian.cpp](cpp-007-traffic-light-pedestrian.cpp) | MCU-agnostic, com HAL injectado pelo oráculo |
| [cpp-007-arduino-traffic-light-pedestrian.cpp](cpp-007-arduino-traffic-light-pedestrian.cpp) | Arduino Uno, com GPIO, ADC, `tone` e `millis` |

## Contrato de comportamento

- O arranque e cada troca de via incluem **250 ms de vermelho total**. Cada via
  passa por verde e amarelo. O amarelo dura metade do verde configurado,
  mesmo quando um pedido antecipa a transição.
- O pedido fica retido na borda do botão, mesmo que o botão seja largado antes
  da travessia. É consumido à entrada na fase compatível. Um botão mantido
  premido gera um único pedido. Um pedido durante a própria travessia é
  considerado servido.
- Um pedido da via que está em verde pode antecipar a passagem a amarelo
  após **1000 ms**. Quando há uma travessia activa, conserva-se toda a duração
  configurada para esse verde.
- Os potenciómetros são amostrados à entrada da fase que os usa. As saídas
  antigas são desligadas antes de ligar as novas. Uma máscara com vias
  activas incompatíveis ou verdes de travessia conflituantes fixa o modelo
  em vermelho total e silencia os buzers até reinicialização.

| Controlo | Uno | Efeito |
|---|---|---|
| Potenciómetro de duração | A0 | Verde de 1000 a 5000 ms |
| Potenciómetro de amarelo | A1 | Luz contínua em 0 ou 1 a 10 ciclos por fase |
| Potenciómetro de som | A2 | Som contínuo em 0 ou 1 a 10 ciclos por travessia |
| Via 1, verde / amarelo / vermelho | D10 / D11 / D12 | Sinal rodoviário 1 |
| Via 2, verde / amarelo / vermelho | A3 / D13 / A4 | Sinal rodoviário 2, com A3 e A4 como saídas digitais |
| Peões 1, verde / vermelho / botão / buzer | D8 / D9 / D7 / D2 | Botão activo a nível baixo com pull-up, som a 1 kHz |
| Peões 2, verde / vermelho / botão / buzer | D5 / D6 / D4 / D3 | Botão activo a nível baixo com pull-up, som a 1,2 kHz |

## Testes

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-007 docs/scripts/cpp/oracles/cpp-007.cc
/tmp/cpp-007
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O host verifica o ciclo normal, o rollover do relógio, o vermelho total
após um varrimento atrasado, pedidos simultâneos, o botão mantido, os
buzers e o caminho de falha. As asserções observam cada escrita GPIO. O
código exerce `&&`, `||`, `!`, `and`, `or`, `not`, `not_eq` e as
seis comparações. O curto-circuito protege a divisão na modulação.
O ensaio Uno compila as variantes Arduino do banco e compara os instantes
dos verdes, amarelos e buzers do `CPP-007`, incluindo dois pedidos já
largados quando as travessias abrem. [Oráculo de host](../oracles/cpp-007.cc) · [Executor Uno](../oracles/check_uno.py)

A compilação nativa e o teste do firmware emulado são independentes da
importação. O round-trip actual do dendriForge falha nas duas variantes na
declaração `LED_PINS[]`. Uma função mínima com `return a and b;` também
reproduz o limite do parser com operadores alfabéticos. A conversão via ASL
fica pendente. [Matriz lexical C++](../README.md#matriz-de-cobertura-a-fechar)
