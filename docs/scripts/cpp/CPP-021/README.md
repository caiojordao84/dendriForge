# CPP-021 · Webserver embarcado de telemetria e comando industrial

Servidor REST HTTP/1.1 embarcado para supervisão de unidade de bombagem e
refrigeração, com *router* baseado em *callbacks* (`std::function`), *lambdas*
com captura local explícita e *trailing return type* `-> HttpResponse`,
separação de cabeçalhos e corpo, validação rigorosa de entrada e prioridade
de segurança por sobretemperatura ou falha externa.

| Ficheiro | Perfil |
|---|---|
| [cpp-021-embedded-webserver.cpp](cpp-021-embedded-webserver.cpp) | MCU-agnostic C++17, com HAL para sensores, bomba, LED de lockout e relógio |
| [cpp-021-esp32-webserver.cpp](cpp-021-esp32-webserver.cpp) | ESP32 (`WiFiServer` na porta `80`, ADC em `GPIO34`/`GPIO35`, `GPIO25`–`GPIO27`) |

## Rotas HTTP e contratos

Todas as respostas devolvem `Content-Type: application/json`,
`Cache-Control: no-store` e `Content-Length` igual ao comprimento exacto de
`body`. O contador `request_count` é incrementado em **todos** os pedidos
recebidos (incluindo rejeições).

| Método | Rota | Pedido / Validação | Resposta |
|---|---|---|---|
| `GET` | `/api/telemetry` | Sem corpo | `200 OK` com JSON (`temperature_c`, `pressure_bar`, `setpoint_c`, `pump_enabled`, `safety_lockout`, `uptime_ms`, `request_count`) |
| `POST` | `/api/pump` | `on`, `off`, `state=on`, `state=off` | `200 OK`, `409 Conflict` se `on` com `safety_lockout`, `400 Bad Request` caso inválido |
| `POST` | `/api/setpoint` | Número finito em `[15.0, 60.0]` | `200 OK` ou `400 Bad Request` mantendo o valor anterior intacto |
| `POST` | `/api/reset` | Corpo vazio | `200 OK` se `temperature_c < 85.0` e sem falha externa (`pump_enabled = false`), ou `409 Conflict` |
| *Qualquer* | Inexistente | — | `404 Not Found` (`{"error":"not_found"}`) |
| *Inválido* | Método errado | — | `405 Method Not Allowed` com `Allow` e `{"error":"method_not_allowed"}` |

## Cobertura C++

*Callbacks* `std::function<HttpResponse(const HttpRequest&)>` em
`HttpRouter`, expressões *lambda* com captura local por referência (`[&state]`)
e por valor (`[min_sp, max_sp]`, `[lockout_temp]`) sem capturar globais,
*trailing return type* explícito `-> HttpResponse`, e estrutura `HttpResponse`
separando estado, lista de cabeçalhos e corpo.

## Pinagem ESP32

| Sinal | Pino ESP32 | Interpretação |
|---|---|---|
| Temperatura (`0.0..100.0 °C`) | `GPIO34` (`ADC1`) | Leitura analógica `0..4095` |
| Pressão (`0.0..10.0 bar`) | `GPIO35` (`ADC1`) | Leitura analógica `0..4095` |
| Falha externa | `GPIO27` | `INPUT_PULLUP` (`LOW` = falha) |
| Comando da bomba | `GPIO25` | Activo em `HIGH` (`pump_enabled && !safety_lockout`) |
| LED de *safety lockout* | `GPIO26` | Activo em `HIGH` |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 -B docs/scripts/cpp/oracles/check_cpp021_esp32.py
```

O [oráculo de host](../oracles/cpp-021.cc) valida os cabeçalhos obrigatórios,
o cálculo exacto de `Content-Length`, entradas inválidas em `/api/setpoint` e
`/api/pump`, prioridade de `safety_lockout` (`>= 85.0 °C` ou falha externa),
`/api/reset`, `404`, `405` com `Allow`, incremento de `request_count` e fluxo
bruto HTTP/1.1. O [verificador ESP32](../oracles/check_cpp021_esp32.py)
compila o firmware para `esp32:esp32:esp32` com `WiFiServer`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
