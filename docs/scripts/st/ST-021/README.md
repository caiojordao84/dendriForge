# ST-021 — Servidor HTTP de telemetria de linha

## Objetivo

Implementar um servidor HTTP/1.1 embarcado para telemetria e comando remoto de uma unidade industrial de bombagem (`GET /api/telemetry`, `POST /api/pump`, `POST /api/setpoint`, `POST /api/reset`), com montagem de tramas TCP fragmentadas entre varrimentos, cálculo exato de `Content-Length`, intertravamento de bloqueio térmico/externo (`SafetyLockout`) e invariantes rigorosos de estado perante erros (`400`/`404`/`405`/`409`), mantendo paridade entre **ST**, **FBD**, **CFC**, **LD** (+ **PLCopen TC6 `<LD>` XML**), **SFC** e **GRAFCET** e continuidade direta com **CPP-021** e **MPY-021**.

## Rotas HTTP/1.1 e Contrato de Segurança

| Método | Caminho | Comportamento e Códigos Esperados |
| --- | --- | --- |
| `GET` | `/api/telemetry` | `200 OK`: JSON compacto com `temperature_c`, `pressure_bar`, `setpoint_c`, `pump_enabled`, `safety_lockout`, `uptime_ms` e `request_count`. |
| `POST` | `/api/pump` | Aceita `on`/`state=on` ou `off`/`state=off`. Devolve `200 OK`; `409 Conflict` se `SafetyLockout` estiver ativo; `400 Bad Request` caso contrário. |
| `POST` | `/api/setpoint` | Aceita valor decimal em `[15.0, 60.0]` (`150..600` décimos). Devolve `200 OK` ou `400 Bad Request` preservando o valor anterior intacto. |
| `POST` | `/api/reset` | Sem corpo: limpa `SafetyLockout` se `TempTenths < 850` e `NOT ExtFault` (`200 OK`); devolve `409 Conflict` se a falha continuar ativa. |
| *(Outro)* | *(Existente, método inválido)* | `405 Method Not Allowed` com cabeçalho `Allow: GET` ou `Allow: POST`. |
| *(Qualquer)* | *(Desconhecido)* | `404 Not Found` com `{"error":"not_found"}`. |

- **TCP fragmentado:** `TcpRxBuf` acumula fragmentos até localizar `\r\n\r\n` e satisfazer o `Content-Length` anunciado antes de despachar o pedido.
- **Cabeçalhos obrigatórios:** `Content-Type: application/json`, `Content-Length: <N>` exato em bytes e `Cache-Control: no-store`.
- **Invariante de estado:** pedidos rejeitados (`400`/`404`/`405`/`409`) incrementam `RequestCount` para auditoria mas nunca corrompem `SetpointTenths` nem `PumpEnabled`.

## Sonda de Visibilidade e Ficheiros

- [st/http-telemetry.decl.st.inc](st/http-telemetry.decl.st.inc) e [st/http-telemetry.body.st.inc](st/http-telemetry.body.st.inc) -> [st/http-telemetry.st](st/http-telemetry.st) (`USING std.iec.string`)
- [st/probe_visibility_methods.st](st/probe_visibility_methods.st): sonda isolada com qualificadores `PUBLIC`, `PRIVATE` e `PROTECTED` em métodos de `FUNCTION_BLOCK`
- [ld/http-telemetry.ladder](ld/http-telemetry.ladder) e [ld/http-telemetry.xml](ld/http-telemetry.xml) (10 rungs em `NETWORK OB_MAIN`, validado contra `tc6_xml_v201.xsd`)
- [fbd/http-telemetry.xml](fbd/http-telemetry.xml), [cfc/http-telemetry.drawio](cfc/http-telemetry.drawio), [sfc/http-telemetry.sfc](sfc/http-telemetry.sfc), [grafcet/http-telemetry.drawio](grafcet/http-telemetry.drawio)
- [trace.csv](trace.csv) e oráculo [oracles/run_021.py](../oracles/run_021.py)

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_021.py
```
