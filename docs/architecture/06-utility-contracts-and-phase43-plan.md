# 06 — Contratos por Utilidade (`asl-utility@1`), Auditoria Sem Maquiagem e Plano Completo da Fase 4.3 (ADR-031)

> **Status:** Especificação Normativa de Arquitetura & Plano de Execução (`Wave 3` / `Fase 4.3 → 4.4`)  
> **Referência cruzada:** Estende [`01-asl-ir-and-project-schema.md`](./01-asl-ir-and-project-schema.md), [`02-simulation-and-electrical-engine.md`](./02-simulation-and-electrical-engine.md), [`04-frontends-visual-and-sync.md`](./04-frontends-visual-and-sync.md) e [`05-ide-and-roadmap.md`](./05-ide-and-roadmap.md).  
> **Oráculo de diagnóstico atual:** [`docs/scripts/resultados-4.2.md`](../scripts/resultados-4.2.md)

---

## 1. Diagnóstico Frio Pós-Wave 2 e ADR-031 (Princípio do Contrato por Utilidade)

### 1.1 Estado Real Auditado (Sem Inflação Numérica)

Os números observados após a **Wave 2** em [`docs/scripts/resultados-4.2.md`](../scripts/resultados-4.2.md) revelam um contraste nítido entre o avanço legítimo nas entradas estruturadas (`ST`/`LD`/`SFC`/`Rust HAL`) e a **ilusão numérica** produzida pelo uso indiscriminado de `Foreign(F0)` em MicroPython e contornos locais em C++:

| Eixo | Resultado Pós-Wave 2 | Diagnóstico Frio Real |
|---|---:|---|
| `ST / LD / SFC → C++` | **`27/27`, `27/27`, `27/27`** | Real em ASL para `ST-001..027`, porém `ST-004` e `ST-011` dependem de inferência reversa heurística de `TIME` em `uint32_t`. |
| `ST / LD / SFC → MicroPython` | **`27/27`, `27/27`, `27/27`** | Reimportação de saída gerada passa sem `Foreign`. |
| `ST / LD / SFC → Rust HAL` | **`23/27`, `22/27`, `23/27`** | Faltam `ST-003` (`ERR_INVALID_CAST`), `ST-004` (`ERR_TYPE_MISMATCH` em entrada `FB`), `ST-005` (`ERR_UNKNOWN_FIELD_ACCESS`) e fallback de `!` sem Pass-1. |
| `MicroPython (MPY-001..027)` | **`64/64` Parse / Validate / Self RT**, **`27/27` `import-dir`** | **Maquiado por `F0`:** **`524` nós `Foreign(F0)`**, **`40/64` ficheiros com zero POUs nativos** e **`0/64`** na tradução cruzada de saída (`MPY → C++ / ST / Rust = FOREIGN_BLOCKED`). |
| `C++ (CPP-001..027)` | **`4/64` Parse**, **`0/64` Validate**, **`0/5` `import-dir`** | Bloqueios reais expostos (`#define` de objeto, parâmetros array mutáveis `ERR_CONST_WRITE`, tipos `std::*` / aliases, `gpio_read`) mais 2 encapsulamentos `F0` (`range-for`, construtores globais). |
| Sondas negativas (`C++` / `MPY`) | **`8/8`**, **`12/12`** | Rejeição preservada; **zero hangs (`0` timeouts)**. |
| `dendri ledger-check` (Gate 12) | **FALHA (`2` violações)** | `#[ignore]` proibido em [`crates/dendri-sync/tests/st_bank_contracts.rs`](../../crates/dendri-sync/tests/st_bank_contracts.rs#L185) (`L185` e `L517`). |

### 1.2 Inventário Exato de Padrões Maquiados / Contornos no Código Atual

Todo ponto abaixo deve ser desmontado e substituído por representação semântica ou contrato auditável:

1. **MicroPython — Descarte em massa para `Foreign(F0)` ([`crates/dendri-lang-micropython/src/dynamic.rs`](../../crates/dendri-lang-micropython/src/dynamic.rs#L74-L366)):**
   * `preserve_dynamic_binding` + `needs_python_runtime` rebaixa funções, classes inteiras e blocos para `TypeDecl::Foreign` (`F0`) ao detectar retorno de tupla (`return a, b`), *unpacking* / troca (`a, b = b, a`), parâmetro sem anotação usado com `.campo` ou `x[i]`, `bytes`/`bytearray`, slices `buf[a:b]`, `None` / `T | None`, `@dataclass` com default de enum (`Fault.NONE`), *comprehensions*, `lambda` ou `async`.
   * Pior agravante: `self.dynamic_names.contains(n)` ([`dynamic.rs:359`](../../crates/dendri-lang-micropython/src/dynamic.rs#L359)) propaga `F0` **em cascata** para todos os chamadores de uma função marcada.
2. **C++ — `range-for` e construtores externos rebaixados a `F0` ([`crates/dendri-lang-cpp/src/parser.rs`](../../crates/dendri-lang-cpp/src/parser.rs#L1290-L1294)):**
   * `parse_for_stmt` ([`parser.rs:2198-2218`](../../crates/dendri-lang-cpp/src/parser.rs#L2198-L2218)) captura `for (const auto& row : frame)` como `CppStmtKind::Foreign` (`F0`), mesmo quando `frame` tem dimensão estática conhecida.
   * `parse_global_or_fn` ([`parser.rs:1290-1294`](../../crates/dendri-lang-cpp/src/parser.rs#L1290-L1294)) captura declarações como `WiFiServer g_server(cfg::HTTP_PORT);` como `ForeignDecl(F0)` opaco.
3. **C++ — Inferência reversa heurística de `TIME` em [`crates/dendri-lang-cpp/src/sema.rs`](../../crates/dendri-lang-cpp/src/sema.rs#L6365-L6450):**
   * `compute_time_promotions` promove variáveis/parâmetros `uint32_t` e `int64_t` a `ScalarType::Time` por ponto fixo sobre usos de `TON`/`TOF`/`TP` e `sfc_step_*_t`. Funciona para os espelhos gerados (`ST-004`, `ST-011`), mas falha se código escrito à mão misturar um `uint32_t` de contagem com `.PT`/`.ET`, porque o emitter C++ perde a distinção `TIME` vs `UDINT`.
4. **Rust HAL — Fallback cego do operador `!` em [`crates/dendri-lang-rust/src/parser.rs`](../../crates/dendri-lang-rust/src/parser.rs#L3215-L3225):**
   * Sem uma passada prévia (`Pass 1`) de assinaturas de funções, structs e métodos, `try_infer_expr_type` devolve `None` em chamadas declaradas adiante no arquivo e assume `UnaryOp::Not` por omissão — mascarando falta de resolução de tipos antes do abaixamento dos corpos.

---

### 1.3 ADR-031: Princípio do Contrato por Utilidade (Zero `F0` Silencioso)

**Decisão:** `Foreign(F0)` deixa de ser destino aceito para qualquer construto cuja **utilidade operacional** possa ser expressa na norma **IEC 61131-3 (Ed. 3 / Ed. 4) / IEC 61131-5 / PLCopen**. Toda tradução opera sob **três níveis estritos de fidelidade auditável**:

| Nível | Classificação na Auditoria | Mecanismo na ASL | Exportação Cruzada | Execução em `BoardVm` |
|---|---|---|---|---|
| **Nível 1** | **`PASS_NATIVE`** | Primitivos diretos da ASL (`asl-core@1`, `asl-oop@1`, `asl-utility@1`) sem restrição adicional (`contracts == []`, `foreigns == 0`). | **Permitida (4/4 alvos)** | **Determinística 1:1** |
| **Nível 2** | **`PASS_CONTRACT`** | Abaixamento completo para ASL nativa acompanhado de contrato explícito e versionado em `[[boards.contracts]]` (`WARN_UTILITY_CONTRACT_ACTIVE`). Zero `Foreign(F0)`. | **Permitida (4/4 alvos)**, preservando o contrato no `.toml` e permitindo bloqueio via `--deny-contract` em modo estrito | **Determinística** sob os limites do contrato (validados estaticamente e em runtime) |
| **Nível 3** | **`PASS_WITH_F0`** | Último recurso explícito para código sem utilidade portátil modelável (ex.: assembly inline arbitrário). **Penalizado em todas as métricas da auditoria.** | **Bloqueada (`ERR_FOREIGN_EXPORT_BLOCKED`)** salvo `--allow-foreign` | Requer `[[boards.assumptions]]` ou falha no gate |

**Regras Normativas Inegociáveis da ADR-031:**
1. **Proibição de descarte por preguiça:** Nenhum frontend pode converter um construto em `Foreign(F0)` enquanto existir equivalente semântico por utilidade em `asl-core@1`, `asl-oop@1` ou `asl-utility@1`.
2. **Proibição de cascata opaca:** Se uma declaração contiver um statement verdadeiramente `F0`, apenas aquele `Stmt::Foreign` mínimo (ou `Expr::Foreign`) pode ser isolado — nunca a função inteira, nunca a classe inteira e nunca os chamadores (`dynamic_names` deve ser removido).
3. **Semântica IEC preservada na origem dinâmica:** O código em Python/C++/Rust continua idiomático no seu arquivo-fonte (`round-trip` idempotente via metadados de apresentação), enquanto o contrato torna explícito e auditável qual limite estático (capacidade, período fixo, tabela fechada) garante determinismo industrial de PLC/MCU.

---

## 2. Contrato Anti-Maquiagem da Auditoria (Wave 3A — Consertar o Termômetro)

Antes de alterar parsers ou emitir novos tipos, o painel de medição em [`crates/dendri-sync/examples/phase42_audit.rs`](../../crates/dendri-sync/examples/phase42_audit.rs) e [`docs/scripts/phase42_audit.py`](../scripts/phase42_audit.py) MUST expor a verdade nua.

### 2.1 Novas Colunas e Classificação Obrigatória no Relatório TSV / Markdown

Para cada arquivo auditado, `phase42_audit.rs` MUST emitir (em vez de colapsar `status = PASS` cegamente):

| Campo | Definição Exata |
|---|---|
| `native_pous` | Contagem de `Pou` nativos no `BoardProgram` (`OB`/`FC`/`FB`/`Method`, somando raiz e `modules`), excluindo `TypeDecl::Foreign`. |
| `foreign_nodes` | Soma de `TypeDecl::Foreign`, `StmtKind::Foreign` e `ExprKind::Foreign` em toda a árvore ASL do arquivo. |
| `foreign_bytes_pct` | `(sum(foreign_node.text.len()) * 100.0) / non_whitespace_source_bytes`. |
| `contracts_count` | Total de entradas em `contracts` emitidas para o board (`[[boards.contracts]]`). |
| `classification` | Enum fechado: **`PASS_NATIVE`** \| **`PASS_CONTRACT`** \| **`PASS_WITH_F0`** \| **`FAIL`**. |

### 2.2 Regras Duras de Classificação e Gate

1. `PASS_NATIVE` exige **simultaneamente**: `stage == "complete"`, `toml_status == "PASS"`, `self_rt_status == "PASS"`, `foreign_nodes == 0`, `contracts_count == 0` e `native_pous > 0` (salvo módulos puros de constantes/tipos onde `data.len() + types.len() > 0` sem `TypeDecl::Foreign`).
2. `PASS_CONTRACT` exige os mesmos critérios de `PASS_NATIVE`, porém com `contracts_count > 0` e **`foreign_nodes == 0`**.
3. Qualquer arquivo válido com `foreign_nodes > 0` recebe **`PASS_WITH_F0`** — nunca `PASS_NATIVE`.
4. **Regra para núcleos portáteis (`*_core.py` e variantes `mcu-agnostic`):** têm **obrigação de `foreign_nodes == 0`** (`PASS_NATIVE` ou `PASS_CONTRACT`). Um núcleo portátil que ainda contenha `F0` falha o critério de saída da Fase 4.3.
5. **Paridade comportamental na `BoardVm` para tradução cruzada (`oracle_rt`):** na matriz `4×4`, além de `parse → validate → emit_back`, `phase42_audit.rs` passa a verificar equivalência funcional contra os oráculos CSV de [`docs/scripts/`](../scripts/) sempre que o cenário possuir oráculo executável.

---

## 3. Especificação Completa de `asl-utility@1` e Contratos IEC por Utilidade

O conjunto de extensões abaixo é habilitado explicitamente por **`requires = ["asl-core@1", "asl-utility@1"]`** (compatível retroativamente com projetos `asl-core@1` / `asl-oop@1` já gravados com `asl_version = "0.0.1"`).

### 3.1 Buffers Binários e Fatias Zero-Copy (`ScalarType::Bytes` + `ByteSlice` + `std.iec.bytes`)

* **Resolve os casos:** `CPP-002`, `CPP-016`, `CPP-018`, `CPP-021`, `CPP-023`, `CPP-026`, `MPY-002`, `MPY-008`, `MPY-016`, `MPY-018`, `MPY-021`, `MPY-022`.
* **Equivalente IEC 61131-3 (Ed. 3/Ed. 4):** `ARRAY[*] OF BYTE` passado via `VAR_IN_OUT` com limites consultados via `LOWER_BOUND`/`UPPER_BOUND` (§6.6.1.4), combinado com representação de comprimento dinâmico limitado análoga a `STRING[N]`.
* **Extensões na ASL (`crates/dendri-ast`):**
  * Novo variante em [`ScalarType`](../../crates/dendri-ast/src/types.rs#L12):
    ```rust
    Bytes {
        #[serde(default = "default_bytes_max_len")]
        max_len: u32, // default 256; intervalo válido 1..=65535
    }
    ```
  * Novo variante composto em [`TypeRef`](../../crates/dendri-ast/src/types.rs#L104):
    ```rust
    ByteSlice // vista imutável/mutável sobre janela (base, offset, len) sem cópia em heap
    ```
  * Novo literal binário na AST (`Literal::Bytes(Vec<u8>)`) para representar tramas binárias com bytes não-UTF-8 (`"\xAA\x00\xFF\x80\x00\x55"` em `CPP-023` e `b"\xAA\x55"` em MicroPython) **sem violar `ERR_STRING_CHARSET`** (que permanece restrito a texto enviado a displays per ADR-027 [`01-asl-ir-and-project-schema.md#L457`](./01-asl-ir-and-project-schema.md#L457)).
* **Biblioteca Padrão (`std.iec.bytes` em [`crates/dendri-stdlib/src/catalog.rs`](../../crates/dendri-stdlib/src/catalog.rs)):**
  * `BYTES_LEN(b: BYTES) -> UDINT`
  * `BYTES_SLICE(b: BYTES, start: UDINT, end: UDINT) -> BYTE_SLICE` (clamp seguro em `[0, len]`, retorna vista vazia se `start >= end`)
  * `BYTES_GET(b: BYTES | BYTE_SLICE, idx: UDINT) -> USINT`
  * `BYTES_SET(b: IN_OUT BYTES | BYTE_SLICE, idx: UDINT, val: USINT) -> VOID`
  * `BYTES_APPEND(b: IN_OUT BYTES, v: USINT) -> VOID`
  * `BYTES_PACK_U16_BE/LE`, `BYTES_PACK_I16_BE/LE`, `BYTES_UNPACK_U16_BE/LE`, `BYTES_UNPACK_I16_BE/LE` (cobre `struct.pack('>HhBB', ...)` / `unpack` sem `F0` em `MPY-002`, `MPY-016`, `MPY-018`)
  * `BYTES_CRC16_MODBUS(buf: BYTES | BYTE_SLICE, len: UDINT) -> UINT` ou implementação pura sobre `BYTES_GET` dentro de `FC`.
* **Validação e Erros:**
  * `max_len == 0` ou `max_len > 65535` → `ERR_ARRAY_BOUNDS_CONST`.
  * Índice constante fora de `[0, max_len)` → `ERR_ARRAY_BOUNDS_CONST`.
  * Escrita em `BYTE_SLICE` imutável (ou `CONST BYTES`) → `ERR_CONST_WRITE`.
* **Mapeamento Bidirecional nos 4 Alvos:**
  * **ST:** `ARRAY[0..MAX_N-1] OF BYTE` + campo de comprimento (ou `STRING[N]` / `VAR_IN_OUT` em chamadas com `ARRAY[*] OF BYTE` + `LOWER_BOUND`/`UPPER_BOUND`).
  * **MicroPython:** `bytearray(N)` / `bytes` / `memoryview(buf)[start:end]` / `buf[start:end]` e `struct.pack`/`unpack`.
  * **C++:** `uint8_t buf[N]` + `size_t len` (ou struct `{ uint8_t data[N]; size_t len; }` / `(const uint8_t* ptr, size_t len)`).
  * **Rust HAL:** `[u8; N]` + `usize` ou fatia `&[u8]` / `&mut [u8]`.

---

### 3.2 Opcional Determinístico (`TypeRef::Option` — Sem Ponteiro Nulo nem Alocação)

* **Resolve os casos:** `MPY-014`, `MPY-016`, `MPY-018`, `MPY-019`, `MPY-020`, `MPY-021`, `CPP-018`, `CPP-019`, `CPP-021`.
* **Equivalente IEC 61131-3:** Registro discriminado `{ valid : BOOL; val : T; }` (*tagged union* determinística sem `NULL` desprotegido; alinhado ao padrão PLCopen de retorno com flag de validade).
* **Extensões na ASL (`crates/dendri-ast`):**
  * `TypeRef::Option { inner: Box<TypeRef> }` (rejeita aninhamento `Option<Option<T>>` no validador para manter layout simples).
  * Expressões/statements canônicos: `Some(expr)`, `None::<T>`, `IsSome(opt)`, `UnwrapOr(opt, fallback)` e statement `IfSome { scrutinee, binding, then_body, else_body }`.
* **Validação (`crates/dendri-validate`):**
  * Uso de valor opcional diretamente sem `IfSome` / `IsSome` / `UnwrapOr` gera `ERR_TYPE_MISMATCH`.
  * `None` sem contexto de tipo (`expected`) gera `ERR_UNKNOWN_TYPE` (fixture negativa obrigatória).
* **Mapeamento Bidirecional nos 4 Alvos:**
  * **MicroPython:** `T | None` / `Optional[T]`, `return None`, `if x is not None:` (`IfSome`).
  * **Rust HAL:** `Option<T>`, `Some(v)`, `None`, `if let Some(v) = x { ... } else { ... }`, `.unwrap_or(d)`.
  * **C++:** `bool has_val` + `T val` em `struct Opt_T { bool valid; T value; };` (zero alocação, zero C++20 necessário em AVR).
  * **ST:** `TYPE OPT_T : STRUCT valid : BOOL; val : T; END_STRUCT; END_TYPE` + `IF opt.valid THEN v := opt.val; ... END_IF;`.

---

### 3.3 Arrays Multidimensionais (`ARRAY[M] OF ARRAY[N] OF T`) e Valores Default em `StructField`

* **Resolve os casos:** `CPP-008`, `CPP-014`, `CPP-022`, `MPY-008`, `MPY-014`, `MPY-022`, `@dataclass` com default de enum em `MPY-015`..`027`.
* **Equivalente IEC 61131-3:** `ARRAY[0..M-1, 0..N-1] OF T` (ou `ARRAY[0..M-1] OF ARRAY[0..N-1] OF T` já compatível com `TypeRef::Array { elem: Box<TypeRef>, len }` recursivo!) e `STRUCT field : T := default_lit; END_STRUCT;`.
* **Extensões Necessárias:**
  * Permitir `Array` de `Array` em todos os frontends, em `dendri-validate` (indexação encadeada `arr[i][j]` e validação de literais 2D) e na `BoardVm`.
  * Em [`StructField`](../../crates/dendri-ast/src/types.rs), adicionar campo opcional `#[serde(default, skip_serializing_if = "Option::is_none")] pub default: Option<Expr>` (aceitando apenas expressões constantes: literais escalares, negativos ou variantes `Enum::Variant`).
* **Mapeamento Bidirecional:**
  * **MicroPython:** `list[list[int]]` constante/fixa e `@dataclass class Foo: fault: Fault = Fault.NONE`.
  * **C++:** `int8_t W1[6][8]` e `using Frame = std::array<std::array<char, 5>, 5>;` / `struct Foo { Fault fault = Fault::NONE; };`.
  * **ST:** `ARRAY[0..5, 0..7] OF SINT` e campos com `:= Fault#NONE`.
  * **Rust HAL:** `[[i8; 8]; 6]` e `impl Default` com os valores `StructField.default`.

---

### 3.4 Transporte TCP Canônico em `std.iec.comm` (`FbKind::TcpServer` e `FbKind::TcpClient`)

* **Resolve os casos:** `CPP-018` (`Modbus TCP`), `CPP-021` (`WiFiServer` / HTTP embarcado), `MPY-018` (`TcpSocketTransport`), `MPY-021` (`socket.socket` HTTP).
* **Equivalente IEC 61131-5 / PLCopen Communication:** Blocos funcionais padronizados de transporte TCP análogos a `TRCV_C` / `TSEND_C` e idênticos em filosofia aos já existentes `MbClient` / `MbServer` em [`FbKind`](../../crates/dendri-ast/src/types.rs#L81-L99) e [`plc-modbus-tcp.pack.toml`](../../assets/packs/plc-modbus-tcp.pack.toml).
* **Extensões na ASL (`crates/dendri-ast` + `crates/dendri-stdlib` + `crates/dendri-bus`):**
  * Adicionar em `FbKind`:
    * `TcpServer`: entradas `ENABLE: BOOL`, `BIND_IP: STRING`, `PORT: UINT`, `TX_LEN: UDINT`, `TX_DATA: BYTES`, `SEND_REQ: BOOL`, `CLOSE_CONN: BOOL`; saídas `CONNECTED: BOOL`, `NDR: BOOL` (*New Data Ready*), `DONE: BOOL`, `BUSY: BOOL`, `ERR: BOOL`, `STATUS: WORD`, `RX_LEN: UDINT`, `RX_DATA: BYTES`.
    * `TcpClient`: entradas `REQ: BOOL`, `CONNECT: BOOL`, `DISCONNECT: BOOL`, `REMOTE_IP: STRING`, `REMOTE_PORT: UINT`, `TX_LEN: UDINT`, `TX_DATA: BYTES`; saídas `CONNECTED: BOOL`, `NDR: BOOL`, `DONE: BOOL`, `BUSY: BOOL`, `ERR: BOOL`, `STATUS: WORD`, `RX_LEN: UDINT`, `RX_DATA: BYTES`.
  * Integrar ao barramento `Virtual Ethernet` de [`dendri-bus`](../../crates/dendri-bus/) (`02-simulation-and-electrical-engine.md` ADR-011), disparando `ObKind::CommEvent` opcional quando `NDR` sobe.
* **Contrato Explícito Associado (`TcpBoundedSession`):** tamanho máximo de payload por transação (derivado de `BYTES[MAX_N]`, default `512` bytes) e fila finita sem heap.
* **Mapeamento Bidirecional:**
  * **C++:** `WiFiServer` / `WiFiClient` (ESP32) ou interface POSIX/HAL de transporte em `mcu-agnostic`.
  * **MicroPython:** `socket.socket` em modo não bloqueante (`setblocking(False)`).
  * **Rust HAL:** trait de transporte TCP (`embedded-nal`-compatível ou buffer estático).
  * **ST:** `TCP_SERVER` / `TCP_CLIENT` nativos em `std.iec.comm`.

---

### 3.5 Schema de Contratos de Utilidade (`[[boards.contracts]]`)

* **Substituição direta da gambiarra:** Quando uma construção de linguagem de alto nível é traduzida deterministicamente para IEC 61131-3 impondo uma fronteira estática (capacidade de buffer, periodicidade fixa, rotas fechadas em compilação), o compilador registra uma entrada em `[[boards.contracts]]` no `.toml` do projeto (irmão de `[[boards.assumptions]]` em [`crates/dendri-ast/src/project.rs`](../../crates/dendri-ast/src/project.rs#L256-L268)).
* **Schema Rust / TOML (`crates/dendri-ast` + `crates/dendri-project`):**
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum UtilityContractKind {
      BoundedString,          // std::string / Python str dinâmico -> STRING[N]
      BoundedBytes,           // bytearray / dynamic vector -> BYTES[N]
      CooperativeToCyclicTask,// loop async com await sleep_ms(P) -> OB_CYCLIC_INT(P)
      CoroutineToSfc,         // corrotina com múltiplos awaits -> SFC determinístico
      StaticDispatchTable,    // dict de handlers / callbacks -> CASE / INTERFACE
      MonomorphizedGeneric,   // template<T,N> / Generic[T] -> instâncias concretas
      HalProfileBinding,      // #ifdef BOARD / sys.platform -> HAL portátil + perfil alvo
      RegisterToHalF2,        // registrador direto (ex: TCCR1A) -> HAL F2 equivalente
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  #[serde(deny_unknown_fields)]
  pub struct UtilityContract {
      pub node: NodeId,
      pub kind: UtilityContractKind,
      pub iec_equivalent: String,     // ex: "OB_CYCLIC_INT(100000)" ou "STRING[256]"
      pub static_bound: String,       // ex: "max_len=256, truncation=saturating"
      pub source_language: AuthoringLanguage,
      pub note: String,
      #[serde(skip)]
      pub span: Span,
  }
  ```
* **Diagnóstico e Governança:**
  * Novo código em [`crates/dendri-span/src/error_code.rs`](../../crates/dendri-span/src/error_code.rs): **`WARN_UTILITY_CONTRACT_ACTIVE`** (emitido no relatório de `dendri validate --report`).
  * Diferente de `[[boards.assumptions]]` (que compensa um nó não simulável `F0` e bloqueia exportação), `[[boards.contracts]]` é **100% simulável na `BoardVm`** e **100% traduzível nas 4 linguagens**. O flag `--deny-contract` permite ao usuário optar por rejeição estrita caso queira código sem nenhum limite contratual implícito.

---

### 3.6 `std::string` → `STRING[N]` (`BoundedString` Contract)

* **Resolve:** `CPP-021` (`cpp-021-embedded-webserver.cpp` e módulos `core/`) e strings manipuladas de comprimento dinâmico.
* **Equivalente IEC 61131-3:** `STRING[N]` + `std.iec.string` (`LEN`, `LEFT`, `RIGHT`, `MID`, `CONCAT`, `FIND`, `REPLACE`, já existentes em [`crates/dendri-stdlib/src/catalog.rs#L782`](../../crates/dendri-stdlib/src/catalog.rs#L782)).
* **Regra de Abaixamento:** `std::string` mapeia para `ScalarType::String { max_len }` (`max_len = 256` por omissão ou constante próxima inferida) registrando contrato `BoundedString`. Métodos mapeados 1:1: `.size()`/`.length()` → `LEN`, `.find()` → `FIND`, `.substr(pos, n)` → `MID(s, n, pos + 1)` *(observando base-1 do `MID` IEC vs base-0 de C++/Python!)*, `+` / `+=` → `CONCAT`, `==` / `!=` → comparação de `STRING`.
* **Invariante crítica:** O ajuste de índice **base-0 (C++/MPY/Rust) ↔ base-1 (IEC `FIND`/`MID`)** é tratado exclusivamente no abaixamento e na emissão, verificado por teste de equivalência na `BoardVm`.

---

### 3.7 `uasyncio` / Corrotinas → `ObKind::CyclicInt` + SFC (`CooperativeToCyclicTask` / `CoroutineToSfc`)

* **Resolve:** `MPY-026` (nó assíncrono com `uasyncio`) e loops cooperativos baseados em `await`.
* **Equivalente IEC 61131-3:**
  * **Padrão A (Tarefa Periódica):** `async def task(): while True: <corpo>; await asyncio.sleep_ms(P)` → baixa diretamente para `PouKind::Ob { ob: ObKind::CyclicInt { period_us: P * 1000 } }` (já existente em [`ObKind`](../../crates/dendri-ast/src/project.rs#L114-L116)) com contrato `CooperativeToCyclicTask`.
  * **Padrão B (Máquina de Passos / Sequência com Esperas):** `async def seq(): <S0>; await asyncio.sleep_ms(T1); <S1>; await cond_event(); <S2>` → baixa para `PouKind::Chart` (**SFC** nativo, com passos `S0..Sk`, temporização `Step.T >= T#...` e transições entre passos!) com contrato `CoroutineToSfc`.
* **Regra contra maquiagem:** Se uma função `async def` criar tarefas dinamicamente em *run-time* fora de `main()` ou chamar a si mesma recursivamente via `await`, **não vira `F0` silencioso** — emite diagnóstico claro `ERR_UNSUPPORTED_CAPABILITY` indicando que o conjunto de tarefas assíncronas deve ser estaticamente enumerável.

---

### 3.8 Monomorfização Estática de Genéricos (`template<T, N>`, `Generic[T]`) (`MonomorphizedGeneric`)

* **Resolve:** `CPP-020` (`template<typename SampleT, size_t WindowN> class SensorNode`), `CPP-022` (helpers template de dimensões fixas) e `MPY-020` (`class RingBuffer(Generic[T])`).
* **Equivalente IEC 61131-3 (Ed. 3 §6.6.6):** Instanciação fechada em tempo de compilação para tipos/comprimentos concretos (`SensorNode__INT_8`, `SensorNode__REAL_16`).
* **Mecanismo exato (zero mudança na VM):**
  1. Os parsers C++ e MicroPython parseiam definições parametrizadas para uma tabela intermediária de templates no frontend (`TemplateDef`), sem emitir `F0`.
  2. Em Pass 2 (`sema`), para cada instanciação concreta observada no programa ou no conjunto de módulos do `import-dir`, o frontend gera uma `TypeDecl::Struct` / `PouKind::Fb` / `PouKind::Fc` concreta com *mangling* determinístico (`<Base>__<Arg1>_<Arg2>`), aplicando substituição de tipos e constantes (`N`, `sizeof`, `alignof`, `static_assert`).
  3. Registra `MonomorphizedGeneric` em `[[boards.contracts]]` e guarda o mapeamento inverso em `presentation` para re-emissão limpa na linguagem de origem.
  4. **Invariantes de segurança:** limite duro `MAX_MONO_DEPTH = 4` e `MAX_MONO_INSTANCES = 64` (ultrapassar emite `ERR_RECURSION_DEPTH`, evitando explosão exponencial); template totalmente não instanciado em biblioteca recebe verificação sintática e contrato sem gerar lixo morto na VM.

---

### 3.9 Tabelas Estáticas de Despacho, `dict` Fixo e `lambda` / Callbacks (`StaticDispatchTable`)

* **Resolve:** `CPP-021`, `MPY-021` (roteamento HTTP `{"/health": ..., "/status": ...}`), `CPP-014`..`027` callbacks de estado e lambdas locais.
* **Equivalente IEC 61131-3:** Estrutura `CASE` / busca linear em `ARRAY` constante + `INTERFACE` + `FB` (`asl-oop@1`, já fechado em `DEF-004`).
* **Mecanismo de Abaixamento:**
  * **`lambda` sem captura** (`lambda req: ...` / `[](float x) { ... }`): abaixado para `PouKind::Fc` privada sintética (`__fn_lambda_01`).
  * **`lambda` com captura local:** abaixado para `PouKind::Fb` privada implementando uma `TypeDecl::Interface` de callback (`call(...)`), com os valores capturados como campos do `FB`.
  * **`dict` literal constante de despacho** (ex.: `ROUTES = {("GET", "/health"): fn_a, ...}`): abaixado para busca estática (`if/elsif` ou `CASE`) sobre os pares chave→chamada registrados em `[[boards.contracts]]` como `StaticDispatchTable`.
  * **Mutação dinâmica** do dicionário de rotas (`routes[k] = runtime_fn` ou callback anônimo recebido de origem externa) emite `ERR_UNSUPPORTED_CAPABILITY` explícito em vez de virar `F0`.

---

### 3.10 Portabilidade Multi-Placa (`#ifdef`, `sys.platform`) e Registradores Diretos `F2` (`HalProfileBinding`, `RegisterToHalF2`)

* **Resolve:** `CPP-027`, `MPY-027` (`Uno` vs `ESP32` vs `Pico`), `CPP-004` / `MPY-004` (`TCCR1A` / timers hardware).
* **Equivalente IEC:** Seleção de alvo pelo `BoardContext` + chamadas HAL canônicas em `std.arduino.*` / `std.mpy.*` / `std.rust.*` (`PIN_CONFIG`, `PWM_CONFIG`, `PWM_WRITE`, `ADC_CONFIG`, `ADC_READ_CODE`).
* **Mecanismo Exato:**
  1. **Pré-processador condicional dirigido por `BoardContext`:** no frontend C++, `#if` / `#ifdef` / `#elif` / `#else` / `#endif` avaliam macros canônicas do perfil ativo (`ARDUINO_ARCH_AVR`, `ESP32`, `ARDUINO_RASPBERRY_PI_PICO`, `CTRL_TARGET_PICO`, etc., mais `#define` anteriores no arquivo); o ramo ativo entra na ASL nativa sob contrato `HalProfileBinding`, permitindo que ao traduzir para **outro alvo**, os emitters substituam a escala de ADC/PWM e pinos pela `BoardProfile` de destino (`1023` ↔ `4095` ↔ `65535`). Em MicroPython, `if sys.platform == ...` / constantes de perfil fazem o mesmo.
  2. **Reconhecimento `F2` de registradores diretos conhecidos:** padrões fechados de hardware (ex.: configuração de Timer1 CTC AVR em `TCCR1A`/`TCCR1B`/`OCR1A`/`TIMSK1` + `ISR(TIMER1_COMPA_vect)`) são reconhecidos como `ObKind::CyclicInt { period_us }` ou `PWM_CONFIG`, com anotação `RegisterToHalF2` em `[[boards.contracts]]` e fidelidade **`F2`** (totalmente simulável na `BoardVm` e traduzível para outro MCU/PLC!).
  3. Acesso arbitrário a registradores não mapeados continua proibido como `PASS_NATIVE` — se o usuário não adicionar modelo `F2`, cai em `F0` penalizado (Tier 3).

---

### 3.11 Tipo `TIME` Explícito no Contrato LBC C++ (Substituição da Heurística)

* **Resolve definitivamente:** fragilidade de `compute_time_promotions` em `crates/dendri-lang-cpp/src/sema.rs` para `ST-004`, `ST-011` e código C++ autoral com temporizadores IEC.
* **Alteração no Contrato [`docs/lbc/cpp.md`](../lbc/cpp.md), `types.rs` e `emitter.rs`:**
  * Definir o alias canônico portátil no preâmbulo C++ gerado (compatível 100% com `g++` e `arduino-cli` porque resolve para `uint32_t` ou `int64_t`):
    ```cpp
    using dendri_time_us_t = uint32_t; // TIME em microssegundos no contrato dendriForge
    ```
  * Todo dado ASL com `ScalarType::Time` emite `dendri_time_us_t` em C++ (e `int64_t` apenas onde o contrato de SFC assinado exigir `TIME` negativo, via `dendri_stime_us_t`).
  * `types.rs` mapeia `dendri_time_us_t` diretamente para `ScalarType::Time`.
  * `compute_time_promotions` permanece **apenas** como modo legado de compatibilidade para sketches externos que escrevem `uint32_t pt = ...` diretamente para `TON`, nunca como substituto do tipo canônico.

---

## 4. Backlog Fechado de Bugs Puros nos Frontends (Pré-requisito Sem Mudança de IR)

Lista exaustiva dos bugs que devem ser eliminados nos frontends antes ou durante a integração de `asl-utility@1`:

### 4.1 `crates/dendri-lang-rust` (Fechar `ST/LD/SFC → Rust = 27/27`)
1. **Pass-1 prévio em [`parser.rs`](../../crates/dendri-lang-rust/src/parser.rs):** coletar todas as assinaturas `fn`, `struct`, `enum` e `impl` antes de abaixar corpos, eliminando a necessidade de fallback cego em `!` (`UnaryOp::Not` vs `BitNot`).
2. **`ST-003` (`ERR_INVALID_CAST`):** alinhar emissões de escala `ANALOG_TO_CODE` / `CODE_TO_ANALOG` / `TO_INT` no [`emitter.rs`](../../crates/dendri-lang-rust/src/emitter.rs) e no parser Rust para `ST`, `LD` e `SFC`.
3. **`ST-004` (`ERR_TYPE_MISMATCH` em entrada `FB`):** emitir e reparsear literais/variáveis `TIME` em `.execute(...)` de `TON`/`TOF`/`TP` como `TIME` (equivalente `u32`/`Duration` canônico no contrato Rust, sem confundir com `DINT`).
4. **`ST-005` (`ERR_UNKNOWN_FIELD_ACCESS`):** corrigir campo de saída e invocação de `R_TRIG`/`F_TRIG`/`SR`/`CTU` gerados a partir de Ladder (`ld/*.ladder` → Rust).

### 4.2 `crates/dendri-lang-micropython` (Desmonte de `dynamic.rs`)
1. **Remover `self.dynamic_names` (efeito cascata):** parar de contaminar funções chamadoras quando uma callee tiver `F0`.
2. **Abaixamento nativo obrigatório em `*_core.py`:**
   * Atribuição múltipla e troca (`a, b = b, a` → temporários `StorageScope::Temp`).
   * Retorno de tupla (`return ok, val` → `Struct` sintético de retorno ou parâmetros `Out`).
   * Inferência de tipos de parâmetros sem anotação em **2 passadas** (a partir dos call-sites e das operações internas no corpo).
   * Loop `for x in seq_estatica:` → `StmtKind::For` indexado.
   * `in` em tuplas/listas/conjuntos literais pequenos → cadeia `==` / `or` canônica (`x == A or x == B`).
3. **Isolamento por statement (`Stmt::Foreign`):** caso um arquivo de entrada *board* realmente tenha 1 linha não modelável antes do Wave 3B, rebaixar **somente aquela linha** e preservar todos os demais POUs/structs nativos.

### 4.3 `crates/dendri-lang-cpp` (Resolver os 22 diagnósticos da seção 5 de `resultados-4.2.md`)
1. **Parâmetros array mutáveis (`CPP-002` — `ERR_CONST_WRITE`):** `uint8_t out_frame[N]` não-`const` vira `ParamDirection::InOut`, não parâmetro `In` read-only.
2. **Pré-processador real de macros de objeto e condicionais (`CPP-001`, `004`, `006`, `015`, `027`):** expandir `#define NOME VALOR` (inclusive multi-linha com `\`) e avaliar `#if` / `#ifdef` / `#ifndef` contra `BoardContext` + tabela de macros antes do parser sintático.
3. **Resolução de `using T = ...;` e `typedef` (`CPP-014` `Frame`, `CPP-022` `FeatureVector`):** registrar aliases de tipo (incluindo `std::array<T, N>`) na tabela de tipos do `sema.rs`.
4. **Tipo `long double` (`CPP-003`):** mapear para `ScalarType::Lreal` (com nota de precisão `f64` em AVR se aplicável).
5. **Constantes built-in da placa (`LED_BUILTIN`, `A0..A7`, `GPIO*`) (`CPP-003`, `013`, `015`, `024`):** carregar mapa completo de aliases de pino diretamente de cada `BoardProfile` (`assets/boards/*/profile.toml`).
6. **`range-for` nativo (`CPP-014`, `015`, `017`, `019`):** quando o alvo tiver tamanho conhecido (array ou `std::array`), abaixar para `StmtKind::For` indexado nativo em vez de `Foreign(F0)`.
7. **UDL (`operator"" _ms`, `operator"" _bytes` — `CPP-020`, `CPP-023`):** resolver UDL definida no arquivo em tempo de compilação (`sema.rs`) avaliando a função `constexpr` ou aplicando o sufixo literal.
8. **Ligação `static` por unidade de tradução (`import-dir`) e sobrecarga (`CPP-017`, `018`, `025`, `026`):** resolver resolução de símbolos por módulo no `import-dir` (`.hpp`/`.cpp`) e *name mangling* determinístico para sobrecargas de função com aridades/tipos distintos.
9. **Alinhar `ERR_STRING_CHARSET` em `lexer.rs` (`CPP-023`):** strings binárias `\xAA\x00\xFF` não destinadas a display LCD devem baixar para `Literal::Bytes` (ou buffer `BYTES`), mantendo `ERR_STRING_CHARSET` estritamente em literais de display (`01-asl-ir-and-project-schema.md#L457` + fixture negativa dedicada).

### 4.4 Limpeza do Gate 12 (`crates/dendri-sync/tests/st_bank_contracts.rs`)
* Remover os 2 atributos `#[ignore]` nas linhas `185` e `517` de [`st_bank_contracts.rs`](../../crates/dendri-sync/tests/st_bank_contracts.rs#L185), corrigindo ou substituindo por teste ativo equivalente para que `dendri ledger-check` retorne **0 violações**.

---

## 5. Plano de Execução por Ondas Atômicas (`Wave 3A` → `Wave 3F`)

Seguindo estritamente a DAG acíclica de crates (`dendri-span → dendri-ast → dendri-expr → dendri-stdlib → dendri-project → dendri-validate → dendri-vm → dendri-bus/dendri-sim-kernel → dendri-lang-* → dendri-sync → dendri-cli/dendri-editor`):

```mermaid
flowchart LR
  W3A["Wave 3A: Termômetro + Gate 12 + Rust 27/27"] --> W3B["Wave 3B: asl-utility@1 Core (span..sim-kernel)"]
  W3B --> W3C["Wave 3C: MPY Zero-F0 + Contratos (001..027)"]
  W3B --> W3D["Wave 3D: C++ Completo + Contratos (001..027)"]
  W3C --> W3E["Wave 3E: Matriz 4x4 + Oráculos VM + Diff Gate"]
  W3D --> W3E
  W3E --> W3F["Wave 3F: LBCs + feature-matrix.md + Closeout 4.4"]
```

| Onda | Escopo Exato (Crates / Ficheiros) | Entregável Objetivo |
|---|---|---|
| **Wave 3A** | `crates/dendri-sync/examples/phase42_audit.rs`, `docs/scripts/phase42_audit.py`, `crates/dendri-sync/tests/st_bank_contracts.rs`, `crates/dendri-lang-rust/**` | Relatório passa a separar `PASS_NATIVE`, `PASS_CONTRACT`, `PASS_WITH_F0` e `%F0`; `dendri ledger-check` = 0 erros; `ST/LD/SFC → Rust HAL = 27/27`. |
| **Wave 3B** | `dendri-span`, `dendri-ast`, `dendri-expr`, `dendri-stdlib`, `dendri-project`, `dendri-validate`, `dendri-vm`, `dendri-bus`, `dendri-sim-kernel` | Schema `asl-utility@1` implementado (`BYTES[N]`, `ByteSlice`, `std.iec.bytes`, `Option<T>`, 2D arrays, `StructField.default`, `TcpServer`/`TcpClient`, `[[boards.contracts]]`, `WARN_UTILITY_CONTRACT_ACTIVE`), mantendo 100% compatibilidade com `0.0.1` e zero códigos de erro mortos (Gate 4). |
| **Wave 3C** | `crates/dendri-lang-micropython/**` | Desmonte completo de `dynamic.rs`; **`33/33` módulos `*_core.py` com `foreign_nodes == 0`**; `MPY-001..027` (`64/64`) rodando em `PASS_NATIVE` ou `PASS_CONTRACT` + tradução de saída para `ST`, `C++` e `Rust HAL`. |
| **Wave 3D** | `crates/dendri-lang-cpp/**` | Pré-processador real, `InOut` para arrays mutáveis, aliases/`std::array`, `std::string → BoundedString`, templates monomorfizados, `dendri_time_us_t`, `HalProfileBinding` e `5/5` `dendri import-dir` em C++. |
| **Wave 3E** | `crates/dendri-lang-{st,ladder,sfc,cpp,micropython,rust}`, `crates/dendri-sync` | Execução automática dos artefatos traduzidos (`C++ ↔ ST ↔ MPY ↔ Rust`) dentro da `BoardVm` comparando **bit-a-bit / CSV** com os oráculos de `CPP-001..027`, `MPY-001..027` e `ST-001..027`, mais `dendri diff-check` (`g++`, `plc`, `arduino-cli`). |
| **Wave 3F** | `docs/lbc/*.md`, `docs/lbc/feature-matrix.md`, `docs/scripts/resultados-4.2.md` | Congelamento de LBCs para `asl-utility@1`, regeneração automática da matriz de features e relatório final de encerramento **Fase 4.4** (`foreign_nodes == 0` nos portáteis). |

---

## 6. Matriz de Riscos, Invariantes e Contramedidas (Sem Buracos)

| Risco / Falha Potencial | Causa Provável | Contramedida Normativa Obrigatória |
|---|---|---|
| **Explosão combinatória de monomorfização** (`template<T, N>` recursivo) | Instanciação em cadeia sem cota | Teto duro `MAX_MONO_DEPTH = 4` e `MAX_MONO_INSTANCES = 64` no frontend; ultrapassar emite `ERR_RECURSION_DEPTH`. |
| **Loop infinito ou ambiguidade na inferência 2-pass de Python** | Parâmetros sem anotação com ciclos de chamada | Algoritmo de ponto fixo limitado (`MAX_INFER_ITERS = 8`); se permanecer ambíguo ao fim das iterações, emitir `ERR_UNKNOWN_TYPE` explícito (nunca chutar `DINT` nem rebaixar para `F0`). |
| **Estouro de pilha no parser recursivo** | Expressões/aninhamentos profundos (`150+` parênteses) | Manter `#[inline(never)]` nos caminhos lentos de erro/F0 (como em `consume_brace_foreign`) e guardar `recursion_depth > 64` → `ERR_RECURSION_DEPTH`. |
| **Corrupção silenciosa em `STRING[N]` / `BYTES[N]`** (`BoundedString` / `BoundedBytes`) | Payload excedendo `N` em runtime na `BoardVm` | Semântica de saturação determinística + contador diagnóstico na VM; nunca sobrescrever memória adjacente e sempre registrar capacidade `N` no contrato `[[boards.contracts]]`. |
| **Perda de comentários ADR-027 (`C1–C5`) durante dessugarização** (`a, b = b, a`, `range-for`, `lambda`, monomorfização) | Criação de nós sintéticos sem transferir `CommentAnchor` | Todo desdobramento herda `span` e reancora comentários no primeiro `NodeId` gerado, garantindo `assert_c1_multiset_invariant` em 100% dos casos. |
| **Quebra de projetos `.toml` `asl-core@1` / `asl-oop@1` antigos** | `#[serde(deny_unknown_fields)]` sem `#[serde(default)]` | Todo campo novo em `BoardEntry`/`DataDecl`/`StructField` usa `#[serde(default, skip_serializing_if = ...)]`; `[[boards.contracts]]` é opcional e vazio em projetos `asl-core@1`. |
| **Violação da Gate 4 (ErrorCode morto sem produtor/fixture negativa)** | Adição de novo `ErrorCode` (`ERR_*` ou `WARN_*`) sem teste negativo | Nenhuma variação entra em `ErrorCode` sem pelo menos 1 produtor real em runtime e 1 entrada na suíte de fixtures negativas. |
| **Divergência base-0 vs base-1 em strings/fatias** (`substr`/`FIND`/`MID`) | IEC usa índice `1..=LEN`; C++/Python/Rust usam `0..len` | Conversão centralizada em helpers puros testados na `BoardVm` com casos de borda (`pos = 0`, `len = 0`, substring ausente). |
| **Contenção de build em execução paralela com Codex** | Dois processos `cargo` no mesmo `target/` | Todo trabalhador paralelo usa `CARGO_TARGET_DIR` isolado (ex.: `/tmp/dendri-codex-*`) e fronteira estrita de diretórios por crate. |
| **Dependência de toolchain externa ausente** | MicroPython CLI não instalado no host (verificado em `resultados-4.2.md` linha 14) | Oráculos MicroPython executam via `BoardVm` + shim Python 3 do repositório (`docs/scripts/micropython/oracles/run.py`) e `g++`/`plc`/`arduino-cli` onde disponíveis. |

---

## 7. Definition of Done Binária e Comandos de Verificação

Nenhuma onda (`Wave 3A..3F`) é considerada concluída sem **todos** os comandos abaixo retornarem código `0`:

1. **Higiene e Lints Workspace (zero avisos, zero `#[ignore]`, zero `__pycache__`):**
   ```bash
   cargo +1.100.0 clippy --offline --locked --workspace --no-deps -- -D warnings
   ./target/debug/dendri ledger-check
   ./target/debug/dendri packs-check
   ./target/debug/dendri standards-check
   find docs/scripts/st -name '__pycache__' -o -name '*.pyc' # saída vazia obrigatória
   ```
2. **Suítes de Teste Rust Completas (zero falhas, zero regressões):**
   ```bash
   cargo +1.100.0 test --offline --locked -p dendri-ast -p dendri-validate -p dendri-vm -p dendri-lang-cpp -p dendri-lang-micropython -p dendri-lang-rust -p dendri-sync
   ```
3. **Auditoria Completa 4×4 e Oráculos Comportamentais:**
   ```bash
   PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/phase42_audit.py
   ```
   **Critérios numéricos de encerramento (Fase 4.4):**
   * **Hangs / Timeouts:** **`0`** em todo o repositório.
   * **Sondas negativas:** **`8/8` C++** e **`12/12` MicroPython** rejeitadas (zero regressão).
   * **Módulos puros (`*_core.py` e `CPP-*` `mcu-agnostic`):** **`0` nós `Foreign(F0)`**; **`100%`** em `PASS_NATIVE` ou `PASS_CONTRACT`.
   * **`ST / LD / SFC → {C++, MicroPython, Rust HAL}`:** **`27/27`** em todas as 9 células de entrada `ST`/`LD`/`SFC`.
   * **Tradução cruzada de saída (`MPY → ST/C++/Rust` e `CPP → ST/MPY/Rust`):** **`≥ 95%`** dos cenários passando `validate` + **paridade de traço CSV na `BoardVm`** contra os oráculos de referência.
   * **`dendri import-dir` + `validate`:** **`32/32` (`27/27` MicroPython + `5/5` C++)** com `errors = 0`.
4. **Gate Diferencial com Toolchains Nativas (`Phase 6b`):**
   ```bash
   ./target/debug/dendri diff-check
   ```
