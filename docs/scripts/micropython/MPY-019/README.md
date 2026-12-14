# MPY-019 · Elevador industrial de carga com intertravamento de porta

Caso de bancada para um elevador de seis pisos. A cabina inicia no Piso 5,
com o travão aplicado. O Piso 0 representa a zona técnica de acesso restrito.

| Ficheiro | Perfil |
|---|---|
| [elevator_core.py](elevator_core.py) | MCU-agnostic. Contrato estrutural `ElevatorControllerProtocol`, classe `IndustrialElevator` derivada de `BaseElevator`, fila FIFO e exceções próprias |
| [mpy-019-elevator-interlock.py](mpy-019-elevator-interlock.py) | Raspberry Pi Pico. Sinais de bancada em GPIO, chamadas pela UART0 e ciclo não bloqueante através de `setup()` e `loop()` |

## Fila, porta e reposição

- A fila guarda números de piso e tem capacidade para oito entradas. As chamadas duplicadas e as chamadas para o piso atual com a cabina parada são ignoradas. O controlador também ignora pedidos para o destino em curso.
- Uma chamada para o Piso 0 exige origem na cabina e duas chaves físicas ativas. Retirar uma chave cancela o pedido pendente. Se a descida já começou, o controlador completa a viagem.
- A tração exige porta fechada, trancada e sem obstrução. Ao chegar ao piso pedido, o adaptador desliga a tração e aplica o travão antes de comandar a abertura. A porta fica aberta durante `1000 ms` após confirmar a abertura total. Uma obstrução durante o fecho manda reabrir no mesmo varrimento.
- A perda de indicação de porta fechada ou trancada fora do ciclo autorizado de porta retém o alarme de abertura forçada. A paragem de emergência retém uma falha. A perda de alimentação desativa a tração e os comandos da porta, aplica o travão e retém o indicador de falha de energia.
- Uma falha ou perda de alimentação descarta o destino e a fila do controlador. A reposição exige uma nova pressão de `Reset` com alimentação normal, emergência fechada, cabina alinhada e porta fechada, trancada e desobstruída.
- O núcleo lança `InvalidFloorError`, `AccessDeniedError` e `QueueFullError` na validação de chamadas e `DoorInterlockError` na proteção da tração. O adaptador expõe rejeições do painel através de `get_last_call_error()`. Uma rejeição de chamada deixa o ciclo em execução.

## Perfil de bancada Pico

As entradas GPIO usam `Pin.PULL_UP` e consideram `LOW` como ativo. Para os
contactos normalmente fechados de emergência e alimentação, `LOW` indica
estado normal. As saídas lógicas são ativas em `HIGH`, incluindo o travão
aplicado.

| Sinal | Pinos |
|---|---|
| UART0, `9600 8N1` | `GP0` TX e `GP1` RX |
| Emergência, alimentação, Reset, alinhamento | `GP2` a `GP5` |
| Porta fechada, trancada, aberta, obstruída | `GP6` a `GP9` |
| Chaves da cabina 1 e 2 | `GP10` e `GP11` |
| Código binário do piso, do bit menos significativo ao mais significativo | `GP12` a `GP14` |
| Subir, descer, travar | `GP15` a `GP17` |
| Abrir, fechar, trancar a porta | `GP18` a `GP20` |
| Alarme de porta, falha de alimentação, falha geral | `GP21`, `GP22`, `GP26` |

O painel envia dois bytes por pedido. O cabeçalho `0xC0` indica patamar e
`0xC4` indica cabina. O segundo byte contém o piso como inteiro de 8 bits
com sinal. Por exemplo, `C0 03` chama o Piso 3 a partir do patamar. As chaves
são lidas em GPIO. Um cabeçalho sem segundo byte caduca após `50 ms`.

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-019.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
```

O oráculo testa o armazenamento e a ordem de saída das oito entradas da
fila diretamente. No elevador, a desduplicação limita a fila a um pedido
por piso. Os cenários de bancada incluem a revogação de uma chave antes da
partida, subida e descida em ordem FIFO, travagem antes da abertura,
reabertura por obstrução através do rollover, alarmes retidos e reposição
por flanco. O código compilou com `mpy-cross` 1.29.0 e os cenários
executaram no port Unix 1.29.0 com I/O simulado. [Oráculo do MPY-019](../oracles/mpy-019.py) · [Procedimento do banco](../README.md#execução-dos-casos)

Na importação modular, o primeiro diagnóstico foi `ERR_TOML_SYNTAX`.
O parser esperava `:` e encontrou `Ident("is")`. A ida e volta via ASL
fica pendente.
