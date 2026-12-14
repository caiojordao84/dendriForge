# MPY-021 · Servidor HTTP embarcado de telemetria do *Desk Companion*

| Ficheiro | Perfil |
|---|---|
| [http_server_core.py](http_server_core.py) | MCU-agnostic. Fábrica de *closure* `create_app()` sem variáveis `global`, tabela de *callbacks* `routes[path][method]`, expressões `lambda`, serializador JSON compacto e cálculo exato de `Content-Length` em UTF-8 |
| [mpy-021-http-telemetry-server.py](mpy-021-http-telemetry-server.py) | Adaptador TCP para ESP32 e Pico W, com socket não bloqueante na porta `8080` e pontos de entrada `setup()` e `loop()` |

## Rotas, cabeçalhos HTTP e integridade de estado

- **Separação caminho/método:** o roteador resolve primeiro `routes.get(path)` (`404 Not Found`) e depois `method_map.get(method)` (`405 Method Not Allowed` com cabeçalho `Allow` ordenado).
- **Contratos de estado:** `GET /health` (`200 OK` via `lambda`), `GET /status` (`200 OK` com `state`, `warning_count`, `remaining_ms`, `locked`, `last_event`), `POST /checkin` (`200` em `IDLE`/`WARN`, `409 Conflict` em `DEEP_SLEEP`) e `POST /unlock` (`400 Bad Request` para JSON/palavra-passe inválida, `409 Conflict` fora de `DEEP_SLEEP`, `200 OK` ao desbloquear para `IDLE`).
- **Cabeçalhos CRLF e `Content-Length`:** todas as respostas usam `\r\n`, definem `Content-Type: application/json` e `Connection: close`, e calculam `Content-Length` diretamente a partir de `len(body_bytes)`. Pedidos malformados devolvem `400` sem exceções nem mutação de estado.
- O adaptador acumula pedidos TCP fragmentados até 1024 bytes e retoma
  escritas parciais entre chamadas a `loop()`. Fecha a ligação ao fim de
  2 s se o pedido ou a resposta continuar incompleto.

## Verificação

O [oráculo de host](../oracles/mpy-021.py) confirma zero instruções `global`, presença de *closure* aninhada e lambdas em AST, valida enquadramento CRLF e `Content-Length` byte a byte, exercita todos os códigos `200`/`400`/`404`/`405`/`409`, garante isolamento entre instâncias e integridade de estado sob entradas inválidas, testa o adaptador de *socket* com escritas parciais e *rollover* de 30 bits e confirma zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

O perfil arrancou numa porta de loopback no MicroPython 1.29.0 Unix.
A importação ASL devolveu `ERR_UNSUPPORTED_CAPABILITY` para literais `bytes`.
