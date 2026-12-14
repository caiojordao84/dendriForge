# dendriForge v2 — Relatório de Auditoria Técnica

**Data** — 5 de dezembro de 2026 · Europe/Lisbon  
**Revisão auditada** — `v2`, `fce43550e8573d476f95fd36273e2923688649a0`, três commits locais à frente da referência `origin/v2`  
**Marco declarado** — `wave-3-exit`  
**Maturidade verificada** — **Pre-Alpha**

## 1. Resumo Executivo

O dendriForge já permite editar e guardar projetos ASL, compilar projeções em seis linguagens em subconjuntos, simular placas cooperativas e PLC em tempo virtual e executar circuitos MNA com resultados verificáveis para casos analíticos pequenos. A CLI, o desktop e os testes diferenciais são utilizáveis para desenvolvimento técnico. A gravação concorrente, a tradução de operações inteiras com sinal e a ordenação de eventos externos comprometem dados ou resultados em fluxos normais.

| Verificação | Resultado | Consequência |
|---|---|---|
| Compilação, formatação e Clippy | PASS com Rust 1.100.0 | A revisão compila com os lints configurados |
| Suíte completa | 491 passaram, 1 falhou | Gate de testes vermelho em `dendri-wm` nesta execução |
| Diferencial | 21 cenários PR e 4 AVR passaram | Evidência por cenário, limitada aos comparadores executados |
| Codecs e MNA | 5 testes numéricos em release e 6 casos analíticos passaram | O máximo no `bench-spice` foi 0,006591% |
| Repetições com SPICE | 4 starters × 3, saída idêntica por starter | Um starter termina sem programa, circuito, ciclos ou eventos |
| Tradução cruzada | 29 de 30 emissões tiveram sucesso, 27 passaram o round-trip do destino | Foram reproduzidos código SFC inválido e um falso positivo de equivalência |
| Desktop | Ensaio nativo X11/Xvfb a 640×480 e 1280×800 | Aplicações com cobertura interativa ou visual diferenciada na secção 16 |
| Critério de produção | Reprovado | Estabilizar dados, semântica de execução e CI antes de ampliar o produto |

| Severidade | N.º confirmados | N.º suspeitos |
| --- | --:  | --:  |
| CRITICAL | 2 | 0 |
| HIGH | 9 | 0 |
| MEDIUM | 6 | 2 |
| LOW | 1 | 0 |
| INFORMATIONAL | 0 | 0 |
| Total | 18 | 2 |

| Área | Achados incidentes |
| --- | --- |
| assets/templates | FEAT-001 |
| dendri-ast | ASL-001 |
| dendri-bus | ARCH-002 |
| dendri-canvas | PERF-002 |
| dendri-circuit | SIM-002, SIM-003, ARCH-002, PERF-001 |
| dendri-cli | SIM-002, ARCH-001, FEAT-001, DOC-001 |
| dendri-diff | COMP-002 |
| dendri-editor | DATA-001, DATA-002, DATA-003, DATA-004, ARCH-001, ARCH-002, FEAT-001, SEC-001, PERF-002 |
| dendri-files | DATA-005 |
| dendri-lang-cpp | COMP-002, DOC-001 |
| dendri-lang-micropython | COMP-001 |
| dendri-lang-sfc | COMP-002 |
| dendri-lang-st | COMP-002 |
| dendri-physics | ARCH-002 |
| dendri-project | DATA-001, DATA-005 |
| dendri-sim-kernel | SIM-001, SIM-002, ARCH-001 |
| dendri-sync | DATA-002 |
| dendri-validate | SIM-003, ASL-001 |
| dendri-vm | COMP-001 |
| dendri-wm | UI-001, PERF-002 |
| docs | DOC-001 |
| workspace CI e fuzz | CI-001 |

| Subsistema | Achados |
| --- | --- |
| Dados, UI e fluxo desktop | DATA-001, DATA-002, DATA-003, DATA-004, DATA-005, UI-001 |
| Linguagens e integridade ASL | COMP-001, COMP-002, ASL-001 |
| Simulação e hardware | SIM-001, SIM-002, SIM-003, ARCH-001, ARCH-002, FEAT-001 |
| Segurança | SEC-001 |
| Desempenho | PERF-001, PERF-002 |
| Verificação e documentação | CI-001, DOC-001 |

## 2. Objetivos e Âmbito da Auditoria

Confrontar a implementação v2 com a visão do produto, os ADRs, invariantes, LBCs, requisitos da interface, marco e deferrals. O âmbito técnico incluiu as 27 crates, contratos e workflows ativos, ativos, exemplos e alvos de fuzz. A primeira listagem de nomes foi indevidamente feita sem excluir `legacy/`. Enumerou nomes dessa árvore, sem abrir conteúdos. Corrigi a exclusão imediatamente. A árvore ficou fora da análise, das métricas, dos comandos de validação e da evidência técnica.

A auditoria foi de leitura e validação. Os ensaios de gravação e as sondas foram criados em `/tmp`. A primeira execução da suíte gerou um novo ficheiro de regressão do proptest, transferido para a área de evidências temporárias após a execução. O relatório é a única adição persistente. O apêndice regista a verificação de integridade.

## 3. Metodologia e Limitações

| Etapa | Cobertura e critério |
|---|---|
| Descoberta e contratos | Manifestos, lockfile, toolchain, lints, README, ADR-001–030, DoD, LBCs, desenho da interface, milestone e ledger |
| Inventário e análise estática | Inventário de todos os membros e relações Cargo. Módulos críticos e superfícies públicas revistos por caminhos funcionais. Pesquisa de marcadores, panics, supressão de erros, pontos de E/S, concorrência e passagem de confiança |
| Execução | Suíte completa com continuação após falhas, gates locais, exemplos, repetições, transpilação direta e cruzada, oráculos MNA, AVR e ensaio gráfico |
| Confirmação | Resultados reproduzidos ou demonstração estática conclusiva. Inferências e hipóteses identificadas no catálogo |
| Consolidação | Linhas da revisão auditada, requisitos ligados a testes, resultados, risco, aceitação e roadmap |

A revisão estática foi orientada por risco, sem inspeção manual exaustiva de cada linha, ativo SVG ou ocorrência de `unwrap`, `expect` ou supressão de erro. A contagem de testes é distinta de cobertura por linha ou ramo. O ensaio desktop usa um ecrã virtual, sem leitor de ecrã ou controladores físicos. Windows, macOS, entrega de pacotes, encerramento abrupto com perda de energia, uso de hardware real, fidelidade industrial, serviços de IA e pesquisa de advisories em linha ficaram por verificar. A revisão de segurança é defensiva, baseada no código e no inventário local. Ensaios de segurança intrusivos e testes de esgotamento extremo ficaram fora da validação dinâmica.

## 4. Ambiente de Execução

Linux x86_64, Intel Core i5-11600K, 12 CPUs lógicas, 31 GiB de RAM e `/tmp` em tmpfs. `rustc 1.100.0 (0ef1bc386 2026-11-09)`, LLVM 23.1.5 e `cargo 1.100.0 (3acc79c0c 2026-11-05)`, tal como fixados pelo projeto. Cargo offline com cache disponível, seis jobs, sem compilação incremental e com símbolos de debug desativados para os builds dev/test desta auditoria. As medições de MNA e T-NUM foram em release. Foram usados `g++`, RuSTy `plc`, Python 3, `avr-gcc`, `simavr`, Xvfb e `xdotool`. A rota MicroPython utilizou o comparador host com shim. O ambiente gráfico em software produziu informação da Mesa relativa à ausência de DRI3. Nenhuma ferramenta foi instalada nesta auditoria.

As preferências e dados gráficos foram isolados com XDG. O projeto aberto na verificação de conflito foi uma cópia do starter PLC. Os binários Rust e logs foram produzidos numa pasta temporária separada do `target/` de trabalho.

## 5. Inventário do Projeto

O snapshot inicial contabilizou **422 ficheiros** versionados ou visíveis ao Git no âmbito. A tabela de código considera os ficheiros `.rs` das crates ativas, incluindo os dois binários de suporte ao fuzz. Conta linhas físicas não vazias, incluindo comentários. A atribuição a testes usa `tests/` e, em `src/`, o primeiro `#[cfg(test)]` ao nível de módulo até ao fim do ficheiro. É uma aproximação que pode classificar como teste código de produção posterior a um item condicional. As declarações `pub` são ocorrências textuais de declarações Rust na região de produção, com reexports, sem deduplicação nem avaliação da visibilidade efetiva. Não contam comentários, docs, ativos, caches, Git, builds, `fuzz` ou a árvore excluída nas linhas Rust do workspace.

| Grupo | Inventário |
|---|---|
| Cargo | 27 crates com biblioteca, 4 binários, 29 alvos de integração, sem features declaradas pelas crates |
| Entradas | `dendri` e `dendri-editor`. `fuzz_operations` e `fuzz_paths` são utilitários de teste |
| Fonte Rust | 197 ficheiros, 140 423 linhas de produção e 45 859 linhas de testes pela metodologia descrita, 1 649 declarações públicas aproximadas |
| Dependências internas | 114 ligações Cargo normais entre membros. Lista por crate e modalidades no apêndice |
| Dependências externas | 18 nomes diretos incluindo dev. Lockfile com 488 entradas externas, 450 nomes externos e 34 nomes com várias versões. Todas as entradas externas registadas apontam ao registry crates.io |
| Manifestações e configuração | `Cargo.toml`, `Cargo.lock`, 27 manifestos de crates, `rust-toolchain.toml`, `clippy.toml`, ledger, milestone, contratos LBC e UI |
| Ativos | 99 ficheiros, 4 placas, 14 componentes, 11 ficheiros de ícones, 5 de fontes, 4 packs e respetivo lock, 4 starters e respetivo lock, registo de standards |
| Exemplos | 14 ficheiros em 4 projetos modulares, C++, ST, MicroPython e Rust |
| Automação | `.github/workflows/{ci,differential,weekly}.yml`. Workspace fuzz separado, com 12 executáveis |

As dependências diretas incluem `clap`, `directories`, `eframe`, `egui`, `egui_kittest`, `hex`, `libm`, `proptest`, `resvg`, `rfd`, `roxmltree`, `serde`, `sha2`, `tempfile`, `thiserror`, `tiny-skia`, `toml` e `usvg`. As APIs mais expostas em inspeção textual incluem `BoardProgram`, `Project`, `Codec`, `LanguageFrontend`, `BoardContext`, `ProfileCatalog`, `BoardVm`, `SimKernel`, `ElectricalBackend`, `Circuit`, `BoardDoc`, `SyncEngine`, `Shell` e operações de ficheiros. Os termos «estável» ou «compatível» requerem compromisso explícito de API, não estabelecido pelo versionamento workspace `0.1.0`.

## 6. Arquitetura Atual

A visão normativa assenta no ASL como representação executável única e ponte entre domínios. P1 controla deferrals, P2 subordina frontends ao ASL, P3 exige ativos completos, P4 oráculos independentes, P5 toolchains reais e P6 comentários como dados. Os sete invariantes acrescentam TDD com proptest/fuzz/mutação, panics e matching, schemas estritos, exclusão de comentários máquina, uma fonte executável, localização de recursos em runtime e doze gates. A DoD distingue crates, componentes, feature LBC e fase, com requisitos de testes, documentação e ausência de deferrals vencidos. [Princípios e invariantes](architecture/00-overview-and-adrs.md#1-product-vision--guiding-principles) · [DoD e gates](architecture/05-ide-and-roadmap.md#4-twelve-gate-ci-verification-suite)

Os ADR-001–004 definem a fundação, baseline e ondas. ADR-005–008 definem tipos, ficheiro, expressões e execução cooperativa. ADR-009–012 cobrem solver, kernel, buses e física. ADR-013–016 e ADR-030 governam SVGs, catálogo e proveniência. ADR-017–020 e ADR-026–028 especificam frontends, OBs/POUs, estruturas visuais, tags, comentários, módulos e Foreign. ADR-021–024 tratam desktop, sequência de entrega e gates. ADR-025 e ADR-029 fixam numéricos e temporização.

Fluxo efetivo. As setas seguem chamadas e passagem de dados entre subsistemas observados.

```mermaid
flowchart LR
    CLI["CLI dendri"] --> P["dendri-project: TOML e ASL"]
    GUI["dendri-editor: Shell, Session e apps"] --> P
    CLI --> F["Frontends: C++, ST, Ladder, SFC, MicroPython, Rust"]
    GUI --> S["dendri-sync: BoardDoc e merge"]
    S --> F
    F --> A["dendri-ast: BoardProgram"]
    P --> A
    CLI --> V["dendri-validate"]
    S --> V
    V --> A
    CLI --> K["dendri-sim-kernel"]
    GUI --> L["LiveBackend e worker desktop"]
    L --> K
    L --> Q["UART, física e displays"]
    CLI --> X["SpiceCircuitBackend / DigitalWireFabric"]
    L --> X
    X --> K
    K --> VM["dendri-vm: lowering e execução"]
    VM --> A
    D["dendri-diff: oráculos externos"] --> F
    D --> VM
    GUI --> W["WM, canvas, Files e tema"]
```

O DAG Cargo normal é acíclico. A tabela completa de dependências consta do apêndice. `dendri-ast` é central no formato, nos frontends e na VM. A divergência vem da lógica de fronteira. O desktop conserva `Session` e `BoardDoc` com revisões próprias, tem `LiveBackend` adicional e pode instalar ASL carregado sem o mesmo gate da CLI. Os emitters visuais mantêm projeções independentes. As dependências estáticas são extensíveis, mas uma nova placa exige alterações coordenadas na seleção de perfis, frontend, VM e backend. Um novo solver tem um ponto de extensão claro, com contrato de eventos e falhas atualmente insuficiente. [CLI](../crates/dendri-cli/src/main.rs#L561) · [Worker desktop](../crates/dendri-editor/src/app/live.rs#L1057) · [Interface do backend](../crates/dendri-sim-kernel/src/backend.rs#L13)

## 7. Matriz de Rastreabilidade de Requisitos

| Requisito | Implementação | Teste ou evidência | Estado real |
|---|---|---|---|
| ASL canónico e AST tipado, ADR-005–007 | `dendri-ast`, `dendri-project`, Pratt, `dendri-validate` | `negative_corpus`, round-trips TOML, rejeição de schema e campo desconhecido | Parcial. Cobertura de versão e entradas varia, ASL-001 e ARCH-001 |
| Estrutura Ladder e SFC, ADR-019/026 | `PouBody::{Network, Chart}` e lowering VM | Round-trip nativo, Rule 5, contactos/rails e oráculos de projeção | Estruturas nativas verificadas por fixtures. Exportação parcial, COMP-002 |
| Paridade poliglota, P2 e LBCs | `LanguageFrontend`, emitters e projeções de destino | 36 combinações incluindo diagonais, 21 diferenciais PR, 4 AVR | Parcial. COMP-001/002 refutam a garantia geral |
| `M = 10⁹` e redução racional, ADR-025 | `Codec`, `ChannelBand`, `ReducedRationalPlan` | T-NUM-1..5 em release, ADC/PWM no Pico | Verificado para o conjunto executado |
| Comentários C1–C5, ADR-027 | `dendri-frontend-core` e `dendri-sync` | Corpus adverso, comparador de multiconjuntos, testes por linguagem | Escopo testado verificado. Drift de emissão e persistência de rascunhos são distintos |
| OOP e módulos, ADR-005/028, DEF-004 | FBs, interfaces, herança simples e módulos no ASL e quatro frontends textuais | `cross_language_contracts`, `oop_runtime`, importação dos quatro exemplos | Verificado nos cenários cobertos e parcial como garantia generalizada |
| F0/F1/F2 e packs, ADR-028/DEF-008 | `foreign.rs`, `ValidateOptions`, `packs-check` | F0 preservado/bloqueado conforme caminho, 4 packs e 16 símbolos | F0/F1 parciais em execução. Paridade de drivers F2 fora dos casos cobertos |
| Relógio, OBs e I/O, ADR-008/010/018/029 | `SimKernel`, VM, relógio por ciclos e heap | Traces, oráculo PLC, pulse probe e microsegundos | Parcial. SIM-001 demonstra dependência da granularidade |
| Solver, ADR-009/029 e DEF-001/002 | `dendri-circuit`, PWM, análise por ilhas | Seis benchmarks, testes Tier 1–3, oráculo AVR | Verificado nos casos analíticos. SIM-002/003 comprometem resultados partilhados |
| Buses e física, ADR-011/012 e DEF-007 | `dendri-bus`, `dendri-physics`, `LiveBackend` | Testes de modelos e de comunicação, desktop PLC | Integração parcial e composta no desktop. ARCH-002 |
| Ativos, ADR-013–016/030, DEF-009 | `AssetCatalog`, SVG e reviews | 18 perfis, hashes e standards locais | Gate funcional. Fidelidade e extensibilidade dos modelos parciais |
| Shell, A11Y, apps, ADR-021/022 | `dendri-wm`, `dendri-editor`, AccessKit | Xvfb, kittest, contrastes e invariantes | Parcial. UI-001, DATA-004 e avaliação assistiva em aberto |
| Integridade Files, F4/F5 e DEF-010 | gravação, conflito, backup, bundle, trash | suíte Files, análise dos pontos de commit, ensaio de conflito | Parcial. DATA-001/002/005 |
| HMI e Copilot, ADR-022 | Builder, bindings, propostas e gate | testes kittest, origem/restrição de ativos e leitura do caminho de aplicação | Parcial. DATA-003/004 e SEC-001 |
| CI e acabamento, P1/P4/P5, ADR-023 | workflows, ledger e gate diferencial | gates locais, suíte WM e auditoria da agenda semanal | Parcial. CI-001, COMP-002 |
| Robótica `asl-motion`, DEF-005 | extensão planeada para `post-wave-3` | ledger tem uma entrada aberta | INTENTIONALLY DEFERRED |

## 8. Estado Real de Implementação

| Fluxo | Classificação | Caminho e prova |
|---|---|---|
| CLI `validate` e diagnóstico de TOML | VERIFIED FUNCTIONAL | leitura → desserialização → catálogo → `validate_project` → código de saída. Casos no apêndice |
| CLI `standards/provenance/asset/packs/ledger-check` | VERIFIED FUNCTIONAL | entrada → validador específico → relatório. Cinco PASS |
| Importação modular por CLI | VERIFIED FUNCTIONAL | `import-dir` → frontend → validação → guarda → `validate` e `sim`. Quatro exemplos |
| Exportação e round-trip de seis linguagens | PARTIALLY IMPLEMENTED | parse → bundle → emitter → parse. projeções e operações com sinal têm falhas |
| Execução cooperativa, PLC, timers, contadores e ISR | PARTIALLY IMPLEMENTED | AST → lowering VM → heap → trace. Há testes com resultados e um caso de interrupção perdido |
| SPICE e ADC/PWM | PARTIALLY IMPLEMENTED | netlist → MNA → fronteira → VM. Os oráculos passam e falha do solver fica invisível no kernel |
| UART, I²C, SPI, Modbus, física e displays | PARTIALLY IMPLEMENTED | crates autónomas e testes. O encadeamento bus/VM/UI depende da rota |
| Restore de snapshot completo da simulação | MISSING | `SimSnapshot` serve para observação. A fila, os estados internos e reposição têm ciclo separado |
| Arranque e shell Floating/Dwindle | PARTIALLY IMPLEMENTED | `run_native` → prefs e Shell → app/window. Observação nativa e falha do proptest |
| Simulation, canvas, scopes e lógica | PARTIALLY IMPLEMENTED | sessão → worker → snapshots e telemetria → vista. Probes renderizados, bitstream e interações completas por verificar |
| CodeStudio | PARTIALLY IMPLEMENTED | editor → parse → merge → validação → Session → projeção. `attach` perde rascunhos |
| Console | VERIFIED FUNCTIONAL | trace → buffers de serial e diagnósticos → janela. Teste de paridade e janela nativa |
| LadderPLC e GRAFCET | PARTIALLY IMPLEMENTED | edição visual → comandos estruturais → sessão e VM. Testes de estado e conformance. Edição gráfica completa por verificar |
| Files e gravação | PARTIALLY IMPLEMENTED | UI → `dendri-files` e Session → disco. Testes de backup/restore e conflito. O caminho Save carece de controlo de concorrência |
| Settings | IMPLEMENTED — RUNTIME UNVERIFIED para persistência integral | preferências tipadas e guarda. ensaios automatizados de round-trip, shell e temas |
| HMI local | PARTIALLY IMPLEMENTED | Builder → bindings → snapshot/atuação → widgets. Persistência integrada ausente, DATA-004 |
| SCADA/IoT externo | DOCUMENTED ONLY neste âmbito | a implementação rastreada usa o backend local e transporte simulado |
| Copilot LocalOffline | STUB / PLACEHOLDER na geração | `synthesize_local_proposal` insere o prompt num comentário de um modelo fixo. A validação e aplicação existem |
| Copilot BYOK remoto | IMPLEMENTED — RUNTIME UNVERIFIED | contexto → `curl` → leitura de texto → extração → validação → Apply. Sem chamadas a fornecedores no ensaio |
| Starter Uno Button LED | IMPLEMENTED BUT BROKEN | template hash-locked → projeto sem POU nem circuito → `sim OK`, zero eventos |
| Robótica | INTENTIONALLY DEFERRED | DEF-005 |

## 9. Análise Individual das Crates

| Crate | Responsabilidade | Rust src + int. | LOC prod. / teste | Testes OK / erro | Pub aprox. | Evidência e risco |
| --- | --- | --- | --- | --- | --- | --- |
| [dendri-assets](../crates/dendri-assets/Cargo.toml) | Catálogo, TOML, SVG, revisão e refdes. `AssetCatalog` | 6 + 1 | 2 610 / 694 | 10 / 0 | 77 | Contrato Core Kit e asset-check. Integração elétrica por ID em ARCH-002. |
| [dendri-ast](../crates/dendri-ast/Cargo.toml) | ASL, modelos Project e Codec, OOP e estruturas visuais | 9 + 0 | 1 702 / 280 | 9 / 0 | 137 | Cinco testes numéricos release. Campo de versão sem gate em ASL-001. |
| [dendri-bus](../crates/dendri-bus/Cargo.toml) | UART, I2C, SPI, Modbus e topologia | 6 + 0 | 1 817 / 375 | 5 / 0 | 105 | Modelos e testes unitários. Integração diferente por backend, ARCH-002. |
| [dendri-canvas](../crates/dendri-canvas/Cargo.toml) | Geometria, routing, cena, registry e renderização | 6 + 1 | 1 894 / 289 | 12 / 0 | 81 | Tracer bullet. Comparações por pares no routing, PERF-002. |
| [dendri-circuit](../crates/dendri-circuit/Cargo.toml) | Dispositivos, PWM e solver MNA | 7 + 6 | 4 567 / 2 736 | 30 / 0 | 137 | 6 oráculos CLI e Tiers 1–3. SIM-002/003 e PERF-001. |
| [dendri-cli](../crates/dendri-cli/Cargo.toml) | Entradas de verificação, emissão, importação e simulação | 7 + 2 | 2 856 / 765 | 21 / 0 | 48 | Gates e exemplos funcionaram. COMP-002, SIM-002 e FEAT-001 nos caminhos CLI. |
| [dendri-diff](../crates/dendri-diff/Cargo.toml) | Guardas e comparadores com ferramentas externas | 9 + 1 | 4 462 / 243 | 3 / 0 | 101 | 21 PR e 4 AVR. A projeção ensaiada difere da CLI, COMP-002. |
| [dendri-editor](../crates/dendri-editor/Cargo.toml) | Shell nativa e nove apps, Session, worker e preferências | 20 + 1 | 22 481 / 4 573 | 97 / 0 | 7 | Ensaiado em Xvfb e kittest. Ocupa o centro de DATA-001–004, ARCH-001 e SEC-001. |
| [dendri-expr](../crates/dendri-expr/Cargo.toml) | Lexer, Pratt e printer de expressões canónicas | 4 + 0 | 1 281 / 256 | 6 / 0 | 15 | Propriedades de round-trip e diagnóstico de expressão vazia. |
| [dendri-files](../crates/dendri-files/Cargo.toml) | Confinamento, ficheiros, bundles, trash, templates e backup | 2 + 0 | 1 522 / 278 | 14 / 0 | 40 | Testes focados de ficheiros. DATA-001 e DATA-005. |
| [dendri-frontend-core](../crates/dendri-frontend-core/Cargo.toml) | Contrato de frontend, projeção, Foreign, comments e numéricos | 8 + 0 | 5 485 / 1 924 | 38 / 0 | 245 | Conformance medida por estrutura e corpus. Ponto comum para COMP-001/002. |
| [dendri-lang-cpp](../crates/dendri-lang-cpp/Cargo.toml) | Arduino C++, lexer/parser/sema, pin maps, emitters e tabs | 10 + 1 | 15 973 / 2 854 | 25 / 0 | 12 | Round-trip, host e AVR. Projeção SFC inválida em COMP-002. |
| [dendri-lang-ladder](../crates/dendri-lang-ladder/Cargo.toml) | Rede IEC, parser, lifting e projeção da lógica de rail | 9 + 1 | 7 247 / 3 097 | 17 / 0 | 17 | Round-trip estrutural, derivação e trava Network → SFC. |
| [dendri-lang-micropython](../crates/dendri-lang-micropython/Cargo.toml) | Pin/ADC/PWM, lexer, parser, OOP e módulos | 7 + 1 | 14 017 / 1 764 | 13 / 0 | 10 | Round-trip e host shim. Divisão nativa diverge da VM, COMP-001. |
| [dendri-lang-rust](../crates/dendri-lang-rust/Cargo.toml) | Subset Rust HAL, traits/impls, parser e projetos modulares | 7 + 1 | 7 486 / 1 536 | 13 / 0 | 7 | Round-trip, importação Pico e rustc host. Execução em hardware por verificar. |
| [dendri-lang-sfc](../crates/dendri-lang-sfc/Cargo.toml) | Charts, emissão estrutural e projeção executável | 8 + 1 | 7 236 / 2 156 | 16 / 0 | 10 | Round-trip, Rule 5 e comparador. Exportadores C++ e ST não partilham a projeção completa. |
| [dendri-lang-st](../crates/dendri-lang-st/Cargo.toml) | IEC ST, lexer/parser/sema e projeções | 5 + 1 | 12 137 / 3 675 | 26 / 0 | 10 | Suíte de comentários e RuSTy. Exportação Chart incompleta, COMP-002. |
| [dendri-physics](../crates/dendri-physics/Cargo.toml) | Pneumática, tanque, termal e displays | 5 + 1 | 1 411 / 1 051 | 8 / 0 | 88 | Testes de cenários locais. Integração de bindings varia por entrada. |
| [dendri-project](../crates/dendri-project/Cargo.toml) | Wire schema, conversão tipada e persistência | 3 + 0 | 2 090 / 338 | 4 / 0 | 6 | Ciclos TOML e Save atómico por rename. Transação e revisão são questões distintas. |
| [dendri-sim-kernel](../crates/dendri-sim-kernel/Cargo.toml) | Agenda, timeline, worker e backend abstrato | 5 + 2 | 1 545 / 808 | 9 / 0 | 50 | Multi-board e oráculos de templates. SIM-001/002. |
| [dendri-span](../crates/dendri-span/Cargo.toml) | Span, SourceMap, ErrorCode e diagnósticos | 4 + 0 | 699 / 162 | 11 / 0 | 51 | Testes de spans e corpus. Source maps depois de projeções e imports têm cobertura parcial. |
| [dendri-stdlib](../crates/dendri-stdlib/Cargo.toml) | Catálogo de intrinsics e standards | 3 + 0 | 1 008 / 129 | 7 / 0 | 31 | 14 standards validados. Registar uma assinatura é distinto de a executar em todos os backends. |
| [dendri-sync](../crates/dendri-sync/Cargo.toml) | BoardDoc, comandos, merge, revisions, dirty buffers | 5 + 4 | 3 727 / 11 826 | 39 / 0 | 93 | 14 contratos cruzados e golden. O ciclo de vida na UI pode perder BoardDoc, DATA-002. |
| [dendri-theme](../crates/dendri-theme/Cargo.toml) | Tokens, contraste e adaptação ao sistema | 1 + 0 | 543 / 160 | 4 / 0 | 83 | Resultados de testes de contraste. Verificação assistiva e DPI em aberto. |
| [dendri-validate](../crates/dendri-validate/Cargo.toml) | Validação estática ASL, catálogo e tipos | 4 + 2 | 5 120 / 1 064 | 14 / 0 | 20 | Corpus negativo e OOP. ARCH-001, ASL-001 e SIM-003. |
| [dendri-vm](../crates/dendri-vm/Cargo.toml) | Lowering, dados, frames, I/O, IEC FBs, SFC | 6 + 2 | 6 530 / 2 285 | 20 / 0 | 84 | Testes de semântica e FBs. Contrato de operadores precisa de paridade nos frontends. |
| [dendri-wm](../crates/dendri-wm/Cargo.toml) | Shell, workspaces, tiling e transações | 2 + 0 | 2 977 / 541 | 20 / 1 | 84 | Uma falha na propriedade I1, UI-001. Transação preservou estrutura após recusa. |

## 10. Qualidade do Código Rust

`cargo clippy --locked --workspace --all-targets -- -D warnings` passou. A política `unsafe_code = "forbid"` e restrições a `unwrap`, `expect`, `panic!`, indexing, wildcards e iteração hash reduzem acidentes, com exceções de teste e supressões locais. A inspeção encontrou `unreachable!()` no ramo ASL do Copilot, excluído pelo match exterior, e usos de `let _` tanto para consumir tokens como para descartar falhas reais de E/S e da interface. Clippy verde não testa retornos ignorados, budgets, semântica ou concorrência. [Lints](../Cargo.toml#L50) · [Exemplo de ramo invariável](../crates/dendri-editor/src/app/copilot.rs#L423)

Os elementos mais difíceis de manter são `dendri-lang-micropython/src/parser.rs` (9 708 linhas de produção pela heurística), `dendri-lang-cpp/src/sema.rs` (7 034), `dendri-lang-st/src/parser.rs` (4 658), a VM (3 475) e `app/chrome.rs` (2 691). Os frontends partilham infraestruturas de cursor, comentários e numerics, mas a semântica de lowering e inferência tem múltiplas implementações. A shell desktop possui estado de nove aplicações e coordena commits, renderização e workers. A transação da WM clona o estado e verifica invariantes. Undo no desktop clona projetos com um limite de profundidade. Os snapshots partilhados e os canais amortecem a renderização, com trabalho de projeção e E/S ainda no ciclo de UI. [Transação WM](../crates/dendri-wm/src/lib.rs#L1121) · [Aplicação de projetos](../crates/dendri-editor/src/session.rs#L449)

Aritmética de wrapping/trap na VM, cálculos de ciclos em largura elevada e mapas ordenados são adequados aos contratos testados. A divisão por zero no caso ensaiado foi diagnosticada no runtime após validação estática. Conversões aproximadas, defaults de hardware, volumes de entrada, integridade de paths e falhas de disco exigem verificação adicional. A leitura não demonstrou deadlock, stack overflow ou fuga de recursos em execução. O ledger passou e o molde fixo do Copilot e o starter vazio mostram que a política de marcadores não deteta todas as lacunas funcionais.

## 11. Integridade do ASL

Percurso textual. O lexer e o parser da linguagem produzem `BoardProgramBundle` com AST, comentários, assumptions e apresentação. O sync funde por identidade e valida antes de confirmar. O formato em disco é `RawProject` TOML convertido para AST. A VM baixa statements e estruturas visuais e resolve símbolos e hardware. No desktop, a abertura de ficheiros e o carregamento do worker não passam pela validação semântica comum, conforme ARCH-001.

O parser Pratt e o printer têm testes de precedência e round-trip e a representação inclui spans de bytes. O ensaio rejeitou identificador de instância Unicode recorrendo à gramática ASCII do contrato, expressão vazia, campos estranhos, duplicados, pinos inválidos e conflito de pinos. O projeto aceita zero placas, útil para edição e insuficiente como demonstração de simulação. O campo `asl_version` pode declarar uma versão desconhecida e obter `validate OK`. Importação e módulos têm exemplos e testes de inicialização e OOP, com extensibilidade condicionada pelo catálogo e política de capacidades. Comentários de ASL são dados próprios, distintos dos comentários TOML editoriais em redor da representação. [Schema](../crates/dendri-project/src/lib.rs#L42) · [Validação de versões](../crates/dendri-validate/src/lib.rs#L60) · [Gramática de identificadores](../crates/dendri-ast/src/ident.rs#L60)

## 12. Transpilação e Equivalência Semântica

Uma amostra por linguagem foi processada pelo caminho `A → ASL → A` e pelo caminho `A → ASL → B`, seguido do round-trip de B. A comparação estrutural cruza ainda o ASL inicial de A com o ASL reimportado de B, desconsiderando spans e normalizando NodeIds como no projeto. Ignorar imports adicionalmente é diagnóstico e perde informação semântica. Nas projeções estruturais, a quebra de identidade é esperada quando uma rede ou um gráfico é reduzido a statements. A confirmação de paridade requer observação de estados, temporização e saídas.

| Origem \ Destino | C++ | ST | Ladder | SFC | MicroPython | Rust |
|---|---|---|---|---|---|---|
| C++ | R | R | R·P | R·P | R* | R |
| ST | R | R | R·P | R·P | R | R |
| Ladder | R·P | R·P | R | BLOQ | R·P | R·P |
| SFC | F | F | R·P | R | R·P | R·P |
| MicroPython | R* | R | R·P | R·P | R | R |
| Rust | R | R | R·P | R·P | R | R |

**R** significa round-trip do destino aceite na amostra. **P** indica transferência entre formas visual/textual ou estrutura preservada em caixa, dependente do caso. **F** significa emissão aceite e reimportação rejeitada. **BLOQ** é bloqueio explícito por capacidade. **R\*** assinala a divergência aritmética que o round-trip não apanha. A amostra de ST usa PLC e a de C++ usa Uno. As de MicroPython e Rust usam ESP32. Os perfis de origem foram mantidos nos pares. O ensaio visual usa PLC. A matriz não é uma certificação dos LBCs.

O diferencial PR conferiu 21 casos em g++, RuSTy, Python host e Rust host. Gate AVR passou quatro casos em `simavr`. O comparador SFC da suíte diferencial usa `project_chart_to_statements` e respetivas declarações. A CLI usa outros caminhos no emissor C++ e ST. Este desvio explica como os oráculos passaram com SFC exportado inválido. Para divisão inteira, `-3 / 2` e `-3 % 2` produziram `-1, -1` em C++ e `-2, 1` na execução do Python emitido. [Comparador SFC](../crates/dendri-diff/src/scenarios.rs#L1135) · [Emissão Python](../crates/dendri-lang-micropython/src/emitter.rs#L1460)

O comparador estrutural aceitou 17 de 36 pares, incluindo as seis diagonais. Em 16 pares houve reimportação com estrutura diferente e a diferença persistiu removendo apenas os imports. Um par recusou emitir e dois recusaram reimportar. Pares estruturais aceites — `cpp->cpp`, `cpp->st`, `cpp->ladder`, `cpp->sfc`, `st->cpp`, `st->st`, `st->ladder`, `st->sfc`, `ladder->ladder`, `sfc->ladder`, `sfc->sfc`, `micropython->ladder`, `micropython->sfc`, `micropython->micropython`, `rust->ladder`, `rust->sfc`, `rust->rust`. Não se atribuiu falha semântica apenas por diferença de estrutura.

## 13. Motor de Simulação

A ordem do heap é `(time_us, priority, seq)`. Boards têm VMs próprias, estados ordenados e orçamentos de execução, com OB de arranque, scan PLC, ciclos, interrupções e `WAIT_TIME` cooperativo. Os testes cobrem UART, transições, IEC FBs, resolução de drivers no backend digital e compilação de timeline. As quatro execuções de starter repetidas produziram os mesmos resumos no host. A sonda de pulso em [100, 110) µs comparando um avanço com três avanços demonstra uma fronteira de determinismo. O motor consulta a data prometida pelo backend mas pode resolver diretamente no próximo evento de CPU ou no destino pedido, perdendo o pulso. O resultado muda com os pontos de avanço ainda que o projeto e a entrada sejam iguais.

Play, pausa, stop, step e reset ligam a Session ao worker. Stop preserva tempo, Reset recria estado e a pausa foi observada no shell. `SimSnapshot` expõe saídas e diagnóstico, sem fila nem estados necessários a um checkpoint retomável. A simulação CLI usa `SpiceCircuitBackend` ou `DigitalWireFabric`. O desktop acrescenta `LiveBackend`, UART, overrides e modelos físicos, pelo que a paridade depende do comportamento observado. [Ordenação](../crates/dendri-sim-kernel/src/kernel.rs#L41) · [Relógio e eventos](../crates/dendri-sim-kernel/src/kernel.rs#L517) · [Worker desktop](../crates/dendri-editor/src/app/live.rs#L717)

## 14. Precisão Numérica e Simulação Elétrica

T-NUM-1..5 passou em release, incluindo a execução exaustiva do espaço de 24 bits, limites de `D`, overrange, saturação/clamp e 2 V em 0–10 V → 5529. A base ASL usa `1_000_000_000` e aritmética inteira no codec. Os emitters têm redução racional e verificação de fuga do literal, que cobre os casos ensaiados. A conversão inteira de COMP-001 situa-se na semântica de operadores do frontend, fora da fórmula ADC/PWM.

O solver usa MNA por ilhas, modelos companion, iteração Newton-Raphson e condutância mínima. Os seis oráculos cobriram divisor DC, shunt 4–20 mA, díodo, RC, RL e AC resistivo. A maior diferença foi de 0,006591%, no caso RL. Duas fontes ideais incompatíveis partilhando os mesmos terminais produziram `ConvergenceFailure` com tensão de 0 V, enquanto o kernel devolveu sucesso e `last_error=None`. Uma resistência textual com sufixo de unidade foi substituída pelo valor predefinido sem aviso. Uma resistência negativa chegou a ser rejeitada no solver depois de `validate OK`. Estes resultados limitam qualquer compromisso de precisão para projetos arbitrários. [Codecs](../crates/dendri-ast/src/numeric.rs#L11) · [Solver e falhas](../crates/dendri-circuit/src/solver.rs#L924)

## 15. Hardware e Biblioteca de Componentes

O catálogo validou quatro placas, Arduino Uno R3, PLC aberto 1214, ESP32 DevKitC e Pico, e catorze componentes, com vistas físicas/esquemáticas, markers de pinos, proveniência e reviews. `asset-check` validou o contrato interno, `provenance-check` reportou 20 perfis verificados e um terceiro na sua contagem mais ampla e `packs-check` confirmou quatro packs e 16 símbolos. A proveniência dos tipos de letra consta de `THIRD_PARTY_NOTICES`. Esses resultados descrevem os gates do projeto e não equivalem a conformidade IEC, revisão de cada ligação visual junto ao datasheet ou homologação industrial.

A cablagem passou por validações de endpoint, domínio de tensão, pino e conflitos nos testes e no corpus. A execução SPICE modela componentes a partir de `match` de IDs e perfis elétricos de referência. Os restantes podem ficar como junções no headless. As entradas, as gamas analógicas, a frequência PWM e as bandas de PLC exigem validação de placa a placa ao adicionar um perfil. A existência de um símbolo e um pack não fornece automaticamente um modelo elétrico ou de protocolo. [Catálogo](../crates/dendri-assets/src/validator.rs#L77) · [Composição elétrica](../crates/dendri-circuit/src/backend.rs#L251)

## 16. Interface Gráfica e Experiência do Utilizador

Executou-se o binário auditado em X11/Xvfb com assets do projeto e preferências descartáveis. Observaram-se shell, launcher, Simulation, CodeStudio, Console, Files e Copilot e os comandos de navegação, troca de workspace e modo de janela. Os comandos de Play/Pause/Reset produziram avanço, pausa e retorno a zero no projeto PLC. A 640×480, a barra de aplicações e conteúdo de janelas flutuantes ficaram parcialmente cortados em capturas, antes do ensaio com uma configuração válida de workspace e dimensão 1280×800. Esta observação depende da dimensão e da configuração inicial da sonda. No ensaio a 1280×800 foram capturadas tentativas de abrir os nove apps. O inventário por app abaixo distingue o que ficou verificado por teste automatizado.

| Área | Evidência | Cobertura remanescente |
|---|---|---|
| Shell e janelas | Xvfb, `app::tests`, invariantes e falha WM | Drag/snap e resistência a sequências longas em cada plataforma |
| Simulation | Xvfb, vistas do circuito e relógio, testes de atuação e telemetria | Fios, zoom/pan, seleção, oscilloscope e lógica com sinais representativos em ensaio manual |
| CodeStudio e Console | janelas observadas, testes de revisão, buffers e diagnóstico | Operações longas, atalhos junto de caixas de texto e acessibilidade de editores |
| LadderPLC e GRAFCET | conformance, testes `kittest` e overlays | Construção e manipulação integral com rato, teclado e leitor de ecrã |
| Files | Xvfb, aviso de edição externa e ensaio Guardar, testes de criação e bundle | Diálogos nativos Save As em ambientes gráficos de utilizador, recuperação e interrupção durante escrita |
| Settings | preferências, testes de reabertura e provas de contraste | Aparência System/Dark/Light e DPI por SO |
| HMI e Copilot | testes de widgets, propostas e contexto | Operação e persistência de dashboards completos e cobertura BYOK |
| Acessibilidade | testes AccessKit e alvos de interface, rótulos e contraste | Ordem de foco com tecnologia assistiva, escala elevada, navegação e anúncios |

A CLI e o app desktop expõem opções com diferentes níveis de acabamento. O texto `sim OK` no starter vazio e a aceitação de conflitos em Save são exemplos de mensagens que não comunicam uma condição operacional importante. A ausência de medições de frames impede quantificar a fluidez em projetos maiores.

## 17. Gestão de Projetos e Integridade dos Dados

O ficheiro TOML é parseado para AST com erro estruturado. O Save simples escreve um temporário irmão, sincroniza o ficheiro e usa rename. Files valida templates por hash, mantém recents, bundles, favoritos, trash e backups rotativos. A suíte cobriu criação de template, mutações, rename/move, duplicação, trash/restore, round-trip e o aviso de mudança externa. As quatro importações de pasta gravaram e reabriram corretamente nesta auditoria. As garantias de preservação do conteúdo são enfraquecidas quando existe alteração externa, rascunho inválido, proposta desatualizada ou transação multi-ficheiro interrompida. A integração distingue projetos guardados de estado de apresentação e telemetria, mas não garante recuperação de rascunhos e dashboards.

| Operação | Resultado e condição |
|---|---|
| Criar, abrir, guardar, reabrir | Criação a partir de template, abertura, gravação e reabertura testadas por APIs e pela suíte desktop. Save As ligado ao diálogo. A criação em branco a pedido entra na Fase 0 como T21 |
| Rename, duplicar, mover, trash/restore | testes do backend passaram. Atomicidade multi-ficheiro parcial |
| Backup | rotação verificada. O caminho desktop lê os bytes **depois** de guardar e silencia erro de backup |
| Conflito | detetado por tamanho/mtime. DATA-001 mostra a falta de controlo na operação de Save |
| Undo/redo | snapshots das alterações confirmadas. Eventos de foco/época podem repor estado de interfaces não associado ao projeto |
| Inválido ou corrompido | TOML inválido rejeitado. Validação semântica tem caminhos distintos |
| Interrupção e recuperação | garantia parcial por desenho do temporário. Falha de energia, permissões e Windows requerem ensaios controlados |

## 18. Segurança e Dependências

A inspeção defensiva cobriu `confine`, esquema de ficheiros, normalização/sanitização de SVG, processo BYOK e gestão de segredos, invocação de oráculos, validação pré-aplicação, licenças de ativos e versões bloqueadas. Os testes existentes de confinamento incluem symlink e paths recusados. O parser TOML é tipado. O gate BYOK valida código e exclui ativos marcados do contexto testado, mas vê o projeto da revisão em que a proposta foi criada. O transporte põe credenciais no argumento do subprocesso e a política de endpoint necessita de ser uma fronteira explícita. A auditoria evitou credenciais reais e contactos com fornecedores.

O lockfile fixa checksums de registry. `cargo tree` passou, sem versões duplicadas de `usvg`. O lockfile inclui duplicação de `toml`, `thiserror`, `syn`, `tiny-skia`, `rustix` e outras dependências. A duplicação decorre em parte de versões de ferramentas e plataformas e é sinal de custo de manutenção. As licenças declaradas no grafo normal são predominantemente MIT/Apache-2.0 com outras expressões SPDX. A licença declarada no workspace é `UNLICENSED`. O notice dos ativos não substitui inventário de licenças e obrigações de binários distribuídos. `cargo audit`, `cargo deny` e snapshot RustSec local não estavam disponíveis. **Estado dos advisories atuais indeterminado.** A passagem de gates de assets verifica proveniência interna e não verifica CVEs do grafo. [Manifesto](../Cargo.toml#L40) · [Notices](../THIRD_PARTY_NOTICES) · [Processo BYOK](../crates/dendri-editor/src/app/copilot.rs#L916)

## 19. Desempenho e Escalabilidade

Medição MNA local em release. Construíram-se cadeias de resistências iguais de 1 kΩ, fonte ideal de 10 V e massa, uma ilha por caso. A topologia foi preparada antes de cronometrar `solve_dc_op`, sem reutilizar estado entre repetições. Sete repetições por escala mediram apenas a fase de solução. O teste também exigiu 5 V no ponto médio, com diferença inferior a 1 mV. Em execução partilhada local, sem fixar afinidade, potência ou outros processos, obtiveram-se:

| Resistências | Mínimo µs | Mediana µs | Máximo µs |
|---:|---:|---:|---:|
| 32 | 11 | 13 | 23 |
| 64 | 31 | 33 | 47 |
| 128 | 117 | 120 | 174 |
| 256 | 470 | 482 | 546 |

O custo medido cresceu cerca de 37× para 8× nós neste circuito. A matriz é densa, tem armazenamento O(n²) e eliminação com pior caso O(n³). A chain esparsa e o overhead a pequenas dimensões explicam por que não se deve inferir um expoente de quatro pontos. O encaminhamento de fios tem comparações entre segmentos e `Vec::remove(0)` desloca amostras de probes quando cheios. O histórico de Undo multiplica a dimensão do projeto por número de snapshots. O tempo de arranque até aparecer a janela Xvfb foi 321 ms num ensaio com cache local. O build `check` inicial levou 27,172 s no diretório de build temporário com cache de dependências. Estes tempos abrangem cenários específicos e não estabelecem consumo RAM, custo de frames, carga industrial ou throughput de longa duração. [Matriz](../crates/dendri-circuit/src/linalg.rs#L35) · [Probes](../crates/dendri-circuit/src/solver.rs#L2252) · [Roteamento](../crates/dendri-canvas/src/route.rs#L34)

## 20. Testes e Cobertura

Houve 492 testes executados, 491 verdes e 1 falhou, com zero ignorados e 27 grupos de doctests sem casos. As famílias incluem unitários, integração, propriedades, corpus negativo, golden, provas de conservação de comentários, diferenciais, harness gráfico e benchmark analítico. Os 12 alvos fuzz compilaram. Não foi medida cobertura por linha, branch ou mutação. A suíte fornece evidência genuína para codecs, equivalência e solver dentro dos seus casos. Os testes de `LOSSLESS_ASL` verificam estrutura normalizada e comentários, e não captaram equivalência observável de operadores com sinal. O gate diferencial compõe cenários específicos e não executa cada projeção real da CLI. O corpus negativo contempla os diagnósticos congelados, mas não substitui uma combinação de casos reais.

A ordem de regressões em falta é conflito e recuperação de dados, divisão/resto com sinal por destinos, pulso elétrico com partições de tempo, MNA sem convergência, SFC exportado pela CLI, rascunhos com troca de placa/undo, proposta obsoleta e permissões do processo BYOK, instalação ASL sem validação e semântica dos starters. A sequência WM falhada deve integrar um teste determinístico a nível de operações de domínio.

## 21. CI/CD e Quality Gates

A verificação principal inclui fmt, Clippy, guarda usvg, testes, T-NUM, standards, proveniência, assets, packs, SPICE e ledger. `differential.yml` corre PR e oráculos AVR separados em agenda, e `weekly.yml` executa mutação e fuzz. As execuções locais espelham gates com lock e toolchain fixados, sem invocar Actions. O fluxo principal CI omite `--locked` em várias etapas. A linha da guarda usvg converte erro de `cargo tree` em contagem zero. A lista semanal corre dez targets e omite `lang_micropython` e `lang_rust` que já existem. Binários externos de CI são obtidos por versão ou por script upstream, sem checksum local explícito do binário RuSTy. A disponibilidade e configuração de branch protection não foram avaliadas. [CI](../.github/workflows/ci.yml#L23) · [Diferencial](../.github/workflows/differential.yml#L16) · [Semanal](../.github/workflows/weekly.yml#L30)

## 22. Inconsistências entre Documentação e Código

- A ponte «lossless» do README é executável de forma parcial. COMP-001/002 reproduzem semântica divergente e emissão inválida em entradas válidas.
- O título, quickstart e política de starters sugerem um circuito Uno funcional. O ficheiro tem uma placa e nenhuma lógica, cablagem ou componente.
- A feature matrix marca OOP C++ como indisponível e menciona classes como Foreign de forma ampla, embora o código e a conformance recente testem classes, herança e métodos. A ajuda de `translate` ainda descreve Wave 1, embora aceite seis linguagens.
- `docs/ui/DESIGN.md` conserva texto «Planning» e «Until the app exists» para Files. O ledger declara DEF-010 fechado. A aplicação existe, com operações concretas e lacunas de integridade.
- «Full AccessKit support», «cycle-accurate» e «certified» do README têm evidência local em subconjuntos. A promessa ampla requer testes de acessibilidade, temporização e documentação de aprovação mais restritos à evidência.
- O README menciona dez alvos fuzz. O manifesto declara doze e o workflow semanal executa dez.

## 23. Funcionalidades Incompletas

O menu File e a barra de Files disponibilizam **New from Template**. A preferência de arranque `BlankProject` usa `Session::install_blank`, que pré-carrega uma placa Arduino Uno. Falta a ação **New** para criar, a qualquer momento, um projeto vazio com `Ctrl+N`. [Menu File](../crates/dendri-editor/src/app/chrome.rs#L625) · [Barra de Files](../crates/dendri-editor/src/app/files.rs#L588) · [Arranque em branco](../crates/dendri-editor/src/session.rs#L427)

Rascunhos recuperáveis, merge em Save concorrente, checkpoint retomável, paridade elétrica dos dois modos de execução, transporte BYOK robusto, persistência de HMI no ciclo do projeto, expansão de catálogo declarativa e paridade de projeções SFC são lacunas atuais. A oferta de IoT/SCADA remoto requer desenho e validação adicionais. O modelo fixo do Copilot local pode ser identificado como assistente por templates. Robótica está intencionalmente adiada no DEF-005. A lista de deferrals fechados mantém-se como registo declarado: DEF-001 PWM, 002 bandas, 003 oráculos, 004 OOP, 006 dialetos ST, 007 ROM LCD, 008 packs, 009 referências esquemáticas, 010 Files. O PASS do ledger atesta estrutura e análise de marcadores, sem reavaliar o comportamento de cada fecho.

## 24. Catálogo de Bugs Confirmados

### DATA-001 — Guardar pode sobrepor uma edição externa já detetada

- **Categoria** DATA · **Severidade** CRITICAL · **Prioridade** P0 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-editor, dendri-project. **Símbolos** run_pending, consider_disk, write_to e record_save_backup. **Requisitos** Files F4/F5, DEF-010 e ADR-006. **Ficheiros e linhas** [`crates/dendri-editor/src/app/mod.rs:1035–1048, 1103–1138`](../crates/dendri-editor/src/app/mod.rs#L1035) · [`crates/dendri-editor/src/app/files.rs:225–264`](../crates/dendri-editor/src/app/files.rs#L225) · [`crates/dendri-editor/src/session.rs:268–276, 715–719`](../crates/dendri-editor/src/session.rs#L268)
- **Descrição e evidência** O aviso de conflito não condiciona a gravação. A escrita substitui o ficheiro e o backup regista o conteúdo após a substituição.
- **Causa-raiz** A marca de revisão em Files é apenas notificativa, enquanto `Session::save` escreve e `note_session` reconhece o novo ficheiro sem verificar a revisão observada.
- **Pré-condições e reprodução** Com um projeto aberto, editar a cópia no disco por outro processo, abrir Files para ver o conflito e escolher File → Save. O ensaio usa nomes de projeto diferentes para distinguir os bytes. A prova de controlo está nos ramos ligados ao menu e aos atalhos.
- **Comportamento esperado e observado** Esperado: exigir escolha explícita ou guardar numa cópia, conservando ambas as revisões. Observado: File → Save repôs `Uno + Open PLC Cell` no disco por cima de `Audit External Edit`. A revisão externa não entrou no backup dessa gravação.
- **Impacto no utilizador e no sistema** Perda de trabalho persistido por outra instância ou editor. Divergência entre revisão apresentada, bytes gravados e arquivo de recuperação.
- **Correção proposta** Condicionar a escrita à revisão conhecida, bloquear conflitos até decisão e copiar a versão que será substituída. Usar a mesma transação para menu, atalho e Save As quando substitui.
- **Regressão sugerida** Dois processos, mudança entre confirmação e commit, ficheiro removido e conflito com o mesmo tamanho. O original externo e a versão local devem permanecer recuperáveis.
- **Esforço** M. **Dependências** Gestão de revisão e caminho Save comum. **Risco de regressão** Alto, afeta todos os pontos de gravação.

### DATA-002 — Rascunhos do CodeStudio são descartados ao reanexar a vista

- **Categoria** DATA · **Severidade** HIGH · **Prioridade** P0 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-editor, dendri-sync. **Símbolos** CodeStudio::attach, sync_code, Session::open_path e undo/redo. **Requisitos** ADR-006, P6, arquitetura 04 §6. **Ficheiros e linhas** [`crates/dendri-editor/src/app/code.rs:190–246, 1055–1069, 1120–1126`](../crates/dendri-editor/src/app/code.rs#L190) · [`crates/dendri-editor/src/session.rs:249–265, 279–286, 493–520`](../crates/dendri-editor/src/session.rs#L249) · [`crates/dendri-editor/src/app/files.rs:1137–1179`](../crates/dendri-editor/src/app/files.rs#L1137)
- **Descrição e evidência** A preservação do buffer inválido está no `BoardDoc` corrente, que é reconstruído a partir do projeto confirmado quando muda a placa, época ou geração. Abrir outro projeto também substitui a sessão sem um guard de mudanças.
- **Causa-raiz** O rascunho é estado de vida curta da vista. O código de reanexação limpa texto e diagnósticos e substitui `self.doc` por um novo documento.
- **Pré-condições e reprodução** Num projeto com duas placas, introduzir texto inválido na placa A, focar B e voltar a A. Alternativamente, reabrir outro projeto com edição local pendente. Os testes existentes cobrem troca de separador dentro do mesmo documento.
- **Comportamento esperado e observado** Esperado: reter o rascunho por projeto, placa e vista, ou pedir decisão antes de o descartar. Observado no fluxo estático: `attach` perde o mapa anterior e a abertura remove o histórico de Session.
- **Impacto no utilizador e no sistema** Perda de texto escrito e diagnósticos. Undo opera sobre snapshots confirmados e não restaura o rascunho.
- **Correção proposta** Guardar drafts por identidade e revisão, restaurar em reanexação e introduzir confirmação nas transições que descartam trabalho local.
- **Regressão sugerida** Editar quatro vistas com erros, trocar placa, abrir outro projeto e regressar, fazer undo/redo e confirmar que o ficheiro executável mantém o último ASL válido.
- **Esforço** M. **Dependências** Modelo de revisão de Session. **Risco de regressão** Médio, o comportamento de reload muda.

### DATA-003 — Aplicar proposta antiga repõe o projeto da revisão em que foi criada

- **Categoria** DATA · **Severidade** HIGH · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-editor. **Símbolos** validate_proposal, CopilotProposal, apply_proposal e sync_copilot. **Requisitos** ADR-022 e proteção de edição sincronizada de 04 §6. **Ficheiros e linhas** [`crates/dendri-editor/src/app/copilot.rs:379–446, 450–467, 705–746, 993–999`](../crates/dendri-editor/src/app/copilot.rs#L379)
- **Descrição e evidência** Uma proposta validada guarda uma cópia integral de `Project`, mesmo quando a intenção é alterar uma placa. O destino corrente é substituído ao aplicar.
- **Causa-raiz** A proposta não guarda uma revisão de base comparável. Apply verifica o resultado antigo do gate e devolve o clone sem merge no estado atual.
- **Pré-condições e reprodução** Criar uma proposta local para a placa A, alterar outra placa ou ligação e aplicar a proposta. O caminho estático é direto e os testes existentes só cobrem aceitação/rejeição na mesma base.
- **Comportamento esperado e observado** Esperado: validar a alteração localizada na revisão corrente ou detetar conflito. Observado: o candidato antigo é instalado, com alterações posteriores fora da sua base retiradas do estado corrente.
- **Impacto no utilizador e no sistema** Edições do utilizador podem desaparecer da vista e do próximo Save. O histórico de Session oferece undo enquanto a sessão se mantiver.
- **Correção proposta** Representar a proposta como patch com base e alvo. Verificar revisão, montar candidato sobre o estado atual, apresentar diferenças e voltar a validar.
- **Regressão sugerida** Gerar proposta, mudar outra placa e depois aplicar. Exigir preservação da segunda alteração ou bloqueio com conflito e preservar histórico em ambos os casos.
- **Esforço** M. **Dependências** Revisão de sessão e SyncEngine. **Risco de regressão** Médio, migração de formato interno de proposta.

### DATA-004 — Um dashboard HMI personalizado não acompanha a sessão do projeto

- **Categoria** DATA · **Severidade** MEDIUM · **Prioridade** P2 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-editor. **Símbolos** HmiApp::sync_project, auto_build_from_project, load_toml_str. **Requisitos** ADR-022 e plano de HMI, persistência de UI. **Ficheiros e linhas** [`crates/dendri-editor/src/app/hmi.rs:287–303, 328–353, 646–656, 1746–1772`](../crates/dendri-editor/src/app/hmi.rs#L287) · [`crates/dendri-editor/src/session.rs:493–520, 715–719`](../crates/dendri-editor/src/session.rs#L493)
- **Descrição e evidência** O Builder tem configuração real e exportação/importação TOML em texto. Mudar a época regenera widgets e perde a configuração personalizada da sessão.
- **Causa-raiz** O dashboard reside em `HmiApp`. Save serializa `Project` e Undo incrementa a época usada para regenerar o dashboard.
- **Pré-condições e reprodução** Criar widgets pelo Builder, guardar o projeto e reabrir, ou fazer Undo numa edição confirmada. O teste de TOML da HMI verifica apenas ciclos explícitos de exportação e carregamento.
- **Comportamento esperado e observado** Esperado: preservar dashboard e bindings através do ciclo do projeto. Observado por fluxo de dados: a fonte guardada não contém o dashboard e a época limpa os widgets.
- **Impacto no utilizador e no sistema** Perda da configuração HMI em uso. IDs e bindings deixam de corresponder à sessão anterior.
- **Correção proposta** Persistir dashboard com versão e bindings no projeto ou sidecar ligado e tratar alteração de projeto separadamente de Undo.
- **Regressão sugerida** Builder → Save → reabrir, Undo em fio, remover binding e abrir versão anterior do projeto. Confirmar preservação e diagnóstico de binding órfão.
- **Esforço** M. **Dependências** Decisão de schema e migração de projeto. **Risco de regressão** Médio, dados de apresentações existentes.

### COMP-001 — Divisão e resto inteiros com sinal mudam ao traduzir para MicroPython

- **Categoria** COMP · **Severidade** CRITICAL · **Prioridade** P0 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-lang-micropython, dendri-vm. **Símbolos** format_expr, associação de operadores e eval de inteiros. **Requisitos** P2, ADR-005/017 e LBC MicroPython. **Ficheiros e linhas** [`crates/dendri-lang-micropython/src/emitter.rs:1460–1474`](../crates/dendri-lang-micropython/src/emitter.rs#L1460) · [`crates/dendri-lang-micropython/src/parser.rs:7578–7581`](../crates/dendri-lang-micropython/src/parser.rs#L7578) · [`crates/dendri-vm/src/value.rs:644–665`](../crates/dendri-vm/src/value.rs#L644)
- **Descrição e evidência** A CLI gerou `//` e `%` a partir de divisão e resto C++ com sinal. Reimportar também perde a distinção de semântica entre `/` e `//`.
- **Causa-raiz** O emitter escolhe o operador por aparência do operando. A VM aplica divisão/resto truncados para inteiros, enquanto Python calcula piso e atribui ao resto o sinal do divisor.
- **Pré-condições e reprodução** Traduzir funções `int32_t divide(int32_t n, int32_t d) { return n / d; }` e análoga para `%`, executar ambas em g++ e Python host com shim desnecessário, passando (-3, 2). Correr `roundtrip --lang micropython` na saída.
- **Comportamento esperado e observado** Esperado: preservar (-1, -1) observado no C++. Resultado: Python devolveu (-2, 1) e `roundtrip` passou.
- **Impacto no utilizador e no sistema** Cálculos de controlo, indexação e conversões podem alterar resultados em valores negativos. A igualdade de ASL normalizado produz falsa confiança.
- **Correção proposta** Representar semânticas distintas ou emitir operações auxiliares exatas para truncagem com sinal, aplicando tipos resolvidos. Bloquear conversão sem equivalência definida.
- **Regressão sugerida** Diferencial cruzado com todos os quadrantes de sinais, zero, mínimo representável dividido por -1 e operadores em variáveis e expressões aninhadas.
- **Esforço** M. **Dependências** Contrato explícito de operações numéricas por linguagem. **Risco de regressão** Alto, altera semântica legítima de programas Python.

### COMP-002 — Exportar SFC para C++ e ST pode devolver código inválido com sucesso

- **Categoria** COMP · **Severidade** HIGH · **Prioridade** P0 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-lang-cpp, dendri-lang-st, dendri-lang-sfc, dendri-diff. **Símbolos** emit_chart_projection, emit_derived_chart, project_chart_to_statements. **Requisitos** ADR-004/019/026 e LBC SFC. **Ficheiros e linhas** [`crates/dendri-lang-cpp/src/emitter.rs:2420–2479`](../crates/dendri-lang-cpp/src/emitter.rs#L2420) · [`crates/dendri-lang-st/src/emitter.rs:1181–1183, 2770–2799`](../crates/dendri-lang-st/src/emitter.rs#L1181) · [`crates/dendri-diff/src/scenarios.rs:1131–1139`](../crates/dendri-diff/src/scenarios.rs#L1131)
- **Descrição e evidência** A CLI declara sucesso, mas os alvos usam atributos de passos sem declarações adequadas. O emitter ST auditado percorre ações e omite a evolução das transições.
- **Causa-raiz** C++ e ST têm projeções próprias. O cenário diferencial SFC passa por outro projetor com estado, prioridade e evolução em duas fases.
- **Pré-condições e reprodução** Criar gráfico com `Idle` inicial, `Lit` com ação N e transição após `Idle.T >= T#10ms`. Fazer `translate --from sfc --to cpp` e análogo ST. Reimportar e compilar a saída C++ com `g++ -x c++ -fsyntax-only`.
- **Comportamento esperado e observado** Esperado: código compilável com transição e temporização equivalentes ou recusa explícita. Observado: g++ rejeitou Idle e Lit não declarados e ST falhou com acesso `.X` sobre BOOL.
- **Impacto no utilizador e no sistema** Exportações inválidas e possível evolução incorreta mesmo após correções superficiais de declarações. O Gate 10 não percorre a mesma rota de emissão.
- **Correção proposta** Partilhar o lowering de SFC executável, materializar declarações por destino e distinguir projeção descritiva de exportação executável.
- **Regressão sugerida** Executar a CLI e o percurso desktop com Rule 5, conflito de prioridades, temporizadores, macro-steps e ações P/D/L. Compilar a saída final e comparar traces.
- **Esforço** L. **Dependências** Lowering integrado e automação da CLI. **Risco de regressão** Alto, afeta visualizações e nomes de símbolos.

### SIM-001 — Interrupções mudam com o particionamento do tempo de simulação

- **Categoria** SIM · **Severidade** HIGH · **Prioridade** P0 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-sim-kernel. **Símbolos** run_until_inner, next_electrical_event_us, propagate_and_dispatch_hw_ints. **Requisitos** ADR-008/010/029, arquitetura 02 §2.1. **Ficheiros e linhas** [`crates/dendri-sim-kernel/src/kernel.rs:517–539, 623–633, 716–721, 777–810`](../crates/dendri-sim-kernel/src/kernel.rs#L517) · [`crates/dendri-sim-kernel/src/backend.rs:33–45`](../crates/dendri-sim-kernel/src/backend.rs#L33)
- **Descrição e evidência** O próximo evento do backend limita slices mas não participa como candidato de primeira classe à seleção do próximo timestamp da fila.
- **Causa-raiz** O kernel consulta eventos em timestamps de CPU ou ao atingir o destino. Um pulso completo pode ocorrer entre duas chamadas de `solve_at`.
- **Pré-condições e reprodução** Usar o starter Uno/PLC com um backend de ensaio que anuncie transições aos 100 e 110 µs e devolva nível alto apenas nesse intervalo. Comparar `run_until(1000)` com avanços a 100, 110 e 1000.
- **Comportamento esperado e observado** Esperado: uma interrupção em cada execução. Observado: `btn_presses=0` com um avanço e `btn_presses=1` com três.
- **Impacto no utilizador e no sistema** Reprodutibilidade depende do tamanho do passo do invocador. IRQs e chegada de buses podem ser adiadas ou perdidas.
- **Correção proposta** Fundir a próxima data elétrica com a fila, impor progresso monótono e tratar empates e cascatas antes da leitura pelos OBs.
- **Regressão sugerida** Comparar snapshot e trace completos para várias partições de tempo, pulso, IRQ e chegada UART no mesmo timestamp, com PLC e MCU em espera.
- **Esforço** L. **Dependências** Contrato de backend e clock. **Risco de regressão** Alto, muda ordenação, ciclos e bordas.

### SIM-002 — Falha de convergência MNA não impede resultados de simulação

- **Categoria** SIM · **Severidade** HIGH · **Prioridade** P0 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-circuit, dendri-sim-kernel, dendri-cli. **Símbolos** solve_all_islands, ElectricalBackend::solve_at e Sim. **Requisitos** ADR-009/029 e arquitetura 02 §3.3. **Ficheiros e linhas** [`crates/dendri-circuit/src/solver.rs:944–961`](../crates/dendri-circuit/src/solver.rs#L944) · [`crates/dendri-circuit/src/backend.rs:564–591`](../crates/dendri-circuit/src/backend.rs#L564) · [`crates/dendri-sim-kernel/src/backend.rs:33–40`](../crates/dendri-sim-kernel/src/backend.rs#L33) · [`crates/dendri-cli/src/main.rs:615–640`](../crates/dendri-cli/src/main.rs#L615)
- **Descrição e evidência** Ilhas não convergentes registam fault, mas publicam o vetor disponível. O trait de propagação retorna unidade e não leva o erro ao código de saída da CLI.
- **Causa-raiz** A validade da solução e a decisão de a divulgar são independentes. Leituras posteriores não recebem estado de convergência por ilha.
- **Pré-condições e reprodução** Usar duas fontes ideais de 1 V e 2 V em paralelo e GND comum num Circuit. Resolver, ligar a `SpiceCircuitBackend` e correr o kernel 500 µs.
- **Comportamento esperado e observado** Esperado: rejeitar ou invalidar explicitamente as tensões da ilha e sinalizar o chamador. Observado: `ConvergenceFailure`, 0 V, `Ok(())`, `last_error=None`.
- **Impacto no utilizador e no sistema** Tensão e estado lógico apresentados como utilizáveis podem assentar numa configuração impossível.
- **Correção proposta** Marcar validade por ilha e propagar erro tipado, distinguindo aviso, diagnóstico local e falha de execução.
- **Regressão sugerida** Circuito singular e solver sem convergência, medir ADC/digital em ilha afetada e em ilha válida e verificar os estados da CLI e desktop.
- **Esforço** L. **Dependências** Interface de fault e do backend. **Risco de regressão** Alto, transição do contrato de leitura e execução.

### SIM-003 — Parâmetros elétricos inválidos podem assumir defaults silenciosos

- **Categoria** SIM · **Severidade** HIGH · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-circuit, dendri-validate. **Símbolos** from_project_headless, parse_f64 e parse_bool. **Requisitos** ADR-009/030 e invariantes de validação. **Ficheiros e linhas** [`crates/dendri-circuit/src/backend.rs:251–274, 320–325`](../crates/dendri-circuit/src/backend.rs#L251) · [`crates/dendri-validate/src/lib.rs:60–108`](../crates/dendri-validate/src/lib.rs#L60)
- **Descrição e evidência** Campos de componentes com texto são aceites e convertidos a valores predefinidos quando o parse falha. Valores que parseiam mas violam limites chegam mais longe.
- **Causa-raiz** `and_then(... .ok()).unwrap_or(default)` trata ausência e sintaxe inválida como o mesmo caso. O catálogo não entrega um schema de parâmetros tipado partilhado pelo solver.
- **Pré-condições e reprodução** Trocar `r_ohm = "220"` por `"220 Ohm"` no starter ESP32 e correr Validate e Sim. Repetir com `"-1"` como controlo.
- **Comportamento esperado e observado** Esperado: diagnóstico do parâmetro malformado e dos limites antes do cálculo. Observado: o texto teve Validate e Sim OK. O valor -1 teve Validate OK e Sim SPICE ERROR.
- **Impacto no utilizador e no sistema** Circuitos modelados com dados diferentes dos introduzidos. O erro só é visível em alguns caminhos.
- **Correção proposta** Validar parâmetros tipados, unidades, finitude e intervalos na camada comum. Usar defaults apenas quando o campo se omite.
- **Regressão sugerida** Parâmetro ausente, inválido, fora dos limites, valor não finito e typo de chave nos caminhos CLI, editor e serialização.
- **Esforço** M. **Dependências** Catálogo e compatibilidade de parâmetros em projetos v2. **Risco de regressão** Médio, projetos antes tolerados podem ser recusados.

### ARCH-001 — A execução desktop carece do mesmo gate semântico da CLI

- **Categoria** ARCH · **Severidade** HIGH · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-editor, dendri-cli, dendri-sim-kernel. **Símbolos** Session::open_path, install e SimKernel::with_backend. **Requisitos** P2, ADR-005/006 e regra de validação pré-execução. **Ficheiros e linhas** [`crates/dendri-editor/src/session.rs:249–265`](../crates/dendri-editor/src/session.rs#L249) · [`crates/dendri-editor/src/app/live.rs:1057–1098`](../crates/dendri-editor/src/app/live.rs#L1057) · [`crates/dendri-sim-kernel/src/kernel.rs:212–223`](../crates/dendri-sim-kernel/src/kernel.rs#L212) · [`crates/dendri-cli/src/main.rs:561–600`](../crates/dendri-cli/src/main.rs#L561)
- **Descrição e evidência** O desktop instala o projeto após parse e constrói o motor sem `validate_project` neste caminho. A CLI bloqueia após erros semânticos.
- **Causa-raiz** O gate está repetido ao nível de cada cliente do kernel. Parse estrito de TOML não valida tags, conflitos e contratos ASL.
- **Pré-condições e reprodução** Abrir um projeto que passa o schema mas falha em `validate_project`, como pin binding incompatível. Comparar a rota CLI com o caminho estático Open → Session → worker → kernel.
- **Comportamento esperado e observado** Esperado: diagnóstico semântico comum antes de ativar o worker. Observado: o desktop não invoca o gate nessa sequência, ficando dependente da rejeição do VM ou do backend.
- **Impacto no utilizador e no sistema** Projetos aceites e erros do utilizador variam entre interfaces. É possível iniciar trabalho sobre dados sem garantia de invariantes completos.
- **Correção proposta** Introduzir fronteira tipada de projeto validado e política comum de catálogo e Foreign para execução. Preservar edição de documentos inválidos com estado explícito.
- **Regressão sugerida** Abrir tipos, endpoints e capability inválidos e verificar que a vista mostra diagnóstico enquanto Play fica bloqueado nas duas entradas.
- **Esforço** M. **Dependências** Validação de projeto e catálogos reais. **Risco de regressão** Médio, alguns projetos podem abrir em modo de reparação.

### ARCH-002 — Backend e suporte efetivo de hardware variam por ponto de entrada

- **Categoria** ARCH · **Severidade** MEDIUM · **Prioridade** P2 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-circuit, dendri-editor, dendri-bus, dendri-physics. **Símbolos** default_electrical_profile, from_project_headless, LiveBackend. **Requisitos** ADR-011/012/016. **Ficheiros e linhas** [`crates/dendri-circuit/src/backend.rs:65–72, 251–267, 367–393`](../crates/dendri-circuit/src/backend.rs#L65) · [`crates/dendri-editor/src/app/live.rs:120–145, 570–613, 622–702`](../crates/dendri-editor/src/app/live.rs#L120) · [`crates/dendri-sim-kernel/src/backend.rs:47–72`](../crates/dendri-sim-kernel/src/backend.rs#L47)
- **Descrição e evidência** O perfil elétrico de referência é escolhido por IDs codificados, há fallback Uno e o desktop compõe UART, overrides e modelos adicionais. O headless deixa perfis desconhecidos ou auxiliares como junções.
- **Causa-raiz** A instalação de modelos e a comunicação fazem parte dos adaptadores por entrada. Definições declarativas de catálogo não são a fonte única de comportamento.
- **Pré-condições e reprodução** Comparar os dois construtores e utilizar o mesmo projeto com componente físico e comunicação. A presença ou ausência da integração é conclusiva na seleção de perfis e nos hooks implementados. A fidelidade caso a caso não foi medida.
- **Comportamento esperado e observado** Esperado: capacidades equivalentes ou diferença explícita antes da execução. Observado: diferenças de adaptação de inputs, telemetria, UART e modelos instalados.
- **Impacto no utilizador e no sistema** Resultados ficam dependentes da entrada. Novas placas e protocolos requerem alterações coordenadas.
- **Correção proposta** Montar backends num pipeline comum a partir de perfis, regressar diferenças intencionais e avisar sobre modelo ausente.
- **Regressão sugerida** Mesmo circuito, estímulos e projeto UART nas duas entradas. Exigir paridade de traces e erro explícito para operação sem modelo.
- **Esforço** L. **Dependências** ARCH-001, SIM-001 e identidade de perfis. **Risco de regressão** Alto, muda defaults e composição de runtime.

### FEAT-001 — O starter Uno Button LED é uma placa vazia

- **Categoria** FEAT · **Severidade** HIGH · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** assets/templates, dendri-editor, dendri-cli. **Símbolos** load_locked_starter e template Uno. **Requisitos** Quickstart, P3 e DoD de starters. **Ficheiros e linhas** [`assets/templates/uno-button-led.toml:1–11`](../assets/templates/uno-button-led.toml#L1) · [`crates/dendri-editor/src/app/mod.rs:200–219`](../crates/dendri-editor/src/app/mod.rs#L200) · [`crates/dendri-sim-kernel/tests/templates_oracle.rs:17–48`](../crates/dendri-sim-kernel/tests/templates_oracle.rs#L17)
- **Descrição e evidência** O starter chamado Uno Button LED tem apenas metadata e placa. É o escolhido pelo desktop no primeiro arranque e pelo quickstart.
- **Causa-raiz** O gate verifica lock e validade estrutural do ficheiro. O oráculo comportamental do kit está no template multicarta, não neste starter.
- **Pré-condições e reprodução** Correr `sim assets/templates/uno-button-led.toml --spice --duration-ms 50` e inspecionar o canvas no primeiro arranque. Três repetições coincidiram.
- **Comportamento esperado e observado** Esperado: botão, LED, rede de ligações e lógica testável. Observado: `sim OK`, zero ciclos da placa, zero eventos e mapas de saída vazios.
- **Impacto no utilizador e no sistema** A primeira demonstração não comprova o produto. A validade do template esconde a perda de função.
- **Correção proposta** Recuperar uma demonstração de botão e LED ou nomear explicitamente um template vazio. Dar a cada starter um oráculo independente.
- **Regressão sugerida** Carregar pelo fluxo normal, atuar o botão, medir tensão/corrente e verificar o estado digital e os tempos na CLI e desktop.
- **Esforço** S. **Dependências** Assets e oráculo independente. **Risco de regressão** Baixo, limitado ao template e ao lock correspondente.

### UI-001 — A WM devolve uma violação Focus numa operação de layout

- **Categoria** UI · **Severidade** MEDIUM · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-wm. **Símbolos** toggle_float_id, fuzz_operation_sequence e i1_tiled_leaves_do_not_overlap. **Requisitos** ADR-021 e invariantes WM I1–I6. **Ficheiros e linhas** [`crates/dendri-wm/src/lib.rs:1595–1629, 3060–3134, 3192–3196, 3637–3644`](../crates/dendri-wm/src/lib.rs#L1595)
- **Descrição e evidência** A suite de propriedades falhou com `[Focus]`. A reprodução isolada confirmou o mesmo retorno, com `shell.audit() == Ok(())` depois da recusa.
- **Causa-raiz** A rota de Dwindle para retirar override pressupõe árvore e âncora. Um workspace utilizável pode estar sem árvore, por exemplo após abrir uma janela com regra flutuante numa área sem tiles.
- **Pré-condições e reprodução** Executar as operações do apêndice ou passar a sequência capturada a `fuzz_operation_sequence`. O estado transacional reverte após o erro.
- **Comportamento esperado e observado** Esperado: primeira janela pode entrar em Dwindle ou recusa de domínio coerente. Observado: um erro de invariante quebra um teste da suite, sem demonstração de sobreposição.
- **Impacto no utilizador e no sistema** A operação fica indisponível e CI é instável quando a propriedade encontra essa sequência.
- **Correção proposta** Tratar a primeira folha em `toggle_float_id` e rever recusas de transição sem tiles.
- **Regressão sugerida** Teste determinístico com workspace vazio Dwindle, janela flutuante, toggle para tile, focus e auditoria após a ação.
- **Esforço** S. **Dependências** Shell e regras de janelas. **Risco de regressão** Médio, transições Floating/Dwindle.

### ASL-001 — A versão ASL declarada pode ser desconhecida e passar na validação

- **Categoria** ASL · **Severidade** MEDIUM · **Prioridade** P2 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-ast, dendri-validate. **Símbolos** ProjectMeta e validate_project. **Requisitos** ADR-005/006/028 e evolução do formato. **Ficheiros e linhas** [`crates/dendri-ast/src/project.rs:411–416`](../crates/dendri-ast/src/project.rs#L411) · [`crates/dendri-validate/src/lib.rs:68–87`](../crates/dendri-validate/src/lib.rs#L68)
- **Descrição e evidência** A aplicação valida `schema_version` e capacidades, mas aceita `asl_version` como texto sem política.
- **Causa-raiz** O modelo persiste a versão separada e nenhum check aplica compatibilidade por versão ASL.
- **Pré-condições e reprodução** Alterar apenas `asl_version` do starter para `99.0.0`. Validar e simular. Usar `schema_version = "99.0"` como controlo.
- **Comportamento esperado e observado** Esperado: rejeitar, migrar ou tornar explícito que a versão ASL é informativa. Observado: versão ASL desconhecida passou. A versão de schema desconhecida foi rejeitada.
- **Impacto no utilizador e no sistema** Um leitor pode interpretar ficheiros de versão futura com semântica atual e apresentá-los como válidos.
- **Correção proposta** Definir política de versões e compatibilidade por capacidades, com diagnóstico e fixture para versões futuras.
- **Regressão sugerida** Validar versões suportadas, ausentes, futuras e capacidades desconhecidas. Exigir estabilidade na serialização de projetos existentes.
- **Esforço** S. **Dependências** Decisão de compatibilidade documental. **Risco de regressão** Baixo a médio, afeta projetos previamente tolerados.

### SEC-001 — Credenciais BYOK são entregues ao subprocesso em argumentos

- **Categoria** SEC · **Severidade** HIGH · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-editor. **Símbolos** build_provider_request, resolve_api_key e execute_byok_curl. **Requisitos** ADR-022, contexto e credenciais na fronteira BYOK. **Ficheiros e linhas** [`crates/dendri-editor/src/app/copilot.rs:488–555, 645–654, 855–856, 916–936`](../crates/dendri-editor/src/app/copilot.rs#L488)
- **Descrição e evidência** As credenciais e o contexto de pedido atravessam a linha de argumentos de `curl`. A execução é síncrona com limite de 20 segundos.
- **Causa-raiz** O transporte usa `Command::arg` para header, corpo e URL. A resposta é tratada como texto para localizar código. A preferência de guardar só em RAM não controla a superfície do processo e seus observadores.
- **Pré-condições e reprodução** A inspeção estática da montagem de argv estabelece a exposição. Uma futura regressão deve usar um secret sintético e um transporte injetado. A auditoria não contactou um provider.
- **Comportamento esperado e observado** Esperado: fronteira de transporte com segredos e contexto fora de argumentos, validação de endpoints, status HTTP, extração JSON e cancelamento. Observado: dados sensíveis fornecidos no arranque do subprocesso. Visibilidade efetiva depende do SO e das permissões do host.
- **Impacto no utilizador e no sistema** Dados de autenticação podem aparecer em telemetria de processos. A espera síncrona pode congelar a janela.
- **Correção proposta** Usar cliente HTTP com autenticação em memória protegida e pedido assíncrono. Redigir logs, validar endpoints e separar loopback autorizado e remotos HTTPS.
- **Regressão sugerida** Teste com cliente mock que verifica ausência de segredos nos argumentos e erros, rejeita configurações incompatíveis e executa timeout/cancelamento sem bloquear a UI.
- **Esforço** M. **Dependências** Gestão de credenciais e endpoints. **Risco de regressão** Médio, inclui alterações ao transporte dos quatro providers.

### CI-001 — CI omite alvos fuzz ativos e pode disfarçar falha do grafo Cargo

- **Categoria** CI · **Severidade** MEDIUM · **Prioridade** P1 · **Confiança** CONFIRMED.
- **Crates ou áreas** workspace CI e fuzz. **Símbolos** single usvg version guard e fuzz-smoke. **Requisitos** P1/P5 e ADR-023, Gates 1 e 11. **Ficheiros e linhas** [`.github/workflows/ci.yml:23–36`](../.github/workflows/ci.yml#L23) · [`.github/workflows/weekly.yml:40–52`](../.github/workflows/weekly.yml#L40) · [`fuzz/Cargo.toml:83–109`](../fuzz/Cargo.toml#L83)
- **Descrição e evidência** Dois alvos de parser ativos não constam da lista semanal. O pipe com `|| true` aceita contagem zero quando `cargo tree` falha antes de produzir saída.
- **Causa-raiz** A cobertura é enumerada manualmente e a validação de unicidade depende de stdout, sem confirmar primeiro o status do produtor.
- **Pré-condições e reprodução** Comparar os doze alvos do manifesto com a agenda e verificar o fluxo do guarda se a resolução Cargo sair com erro.
- **Comportamento esperado e observado** Esperado: qualquer falha em resolver a árvore reprova a verificação e todos os targets previstos correm. Observado: omissões `lang_micropython` e `lang_rust` e falhas do comando podem passar.
- **Impacto no utilizador e no sistema** Lacuna nos parsers mais recentes e falso verde de uma política de dependências.
- **Correção proposta** Enumerar targets ativos da fonte de verdade, usar `--locked` e separar resolução da validação de output com falha imediata.
- **Regressão sugerida** Comparar lista de jobs com manifesto, executar workflow localmente com saída Cargo falhada simulada e verificar status explícito.
- **Esforço** S. **Dependências** Acesso CI e política de runtime. **Risco de regressão** Baixo, workflows mais estritos podem revelar outros bloqueios.

### PERF-001 — A solução MNA tem custo elevado em ilhas densas

- **Categoria** PERF · **Severidade** MEDIUM · **Prioridade** P2 · **Confiança** CONFIRMED.
- **Crates ou áreas** dendri-circuit. **Símbolos** MnaMatrix::new, solve_linear_system e solve_all_islands. **Requisitos** ADR-009, dimensão de simulação por ilha. **Ficheiros e linhas** [`crates/dendri-circuit/src/linalg.rs:35–38, 146–260`](../crates/dendri-circuit/src/linalg.rs#L35) · [`crates/dendri-circuit/src/solver.rs:924–969`](../crates/dendri-circuit/src/solver.rs#L924)
- **Descrição e evidência** O solve DC de uma única ilha da cadeia ensaiada passou de 13 µs a 482 µs de mediana para 32 a 256 resistências.
- **Causa-raiz** Armazenamento denso e eliminação global por ilha, mesmo com uma topologia esparsa. Solvers iterativos multiplicam o custo por ponto temporal.
- **Pré-condições e reprodução** Repetir sete resoluções frias por dimensão, após construir e compilar a topologia, em release e confirmar 5 V no ponto médio.
- **Comportamento esperado e observado** Esperado como meta de engenharia: acompanhar limites por dimensão e restringir crescimento fora do orçamento. Observado: ~37× no caso medido com 8× nós.
- **Impacto no utilizador e no sistema** A latência de circuitos mais complexos pode reduzir a frequência de co-simulação interativa.
- **Correção proposta** Medir perfis com matrizes esparsas, distinguir topologia de valores e avaliar reutilização de fatorização antes de substituir o algoritmo.
- **Regressão sugerida** Benchmark 32–256 e cargas mistas reativas, comparando resultados e parâmetros dos oráculos Tiers 1–3 com a base.
- **Esforço** L. **Dependências** Baseline de precisão e perfil de alocação. **Risco de regressão** Alto para resultados numéricos se alterar o solver.

### DOC-001 — A documentação de compatibilidade e entrega diverge das rotas atuais

- **Categoria** DOC · **Severidade** LOW · **Prioridade** P2 · **Confiança** CONFIRMED.
- **Crates ou áreas** docs, dendri-cli, dendri-lang-cpp. **Símbolos** FeatureMatrixCollector, CLI Translate/Roundtrip, contrato Files. **Requisitos** ADR-002/017/022. **Ficheiros e linhas** [`docs/lbc/feature-matrix.md:35–42`](../docs/lbc/feature-matrix.md#L35) · [`docs/ui/DESIGN.md:151–187`](../docs/ui/DESIGN.md#L151) · [`crates/dendri-cli/src/main.rs:106–140`](../crates/dendri-cli/src/main.rs#L106) · [`crates/dendri-lang-cpp/tests/conformance.rs:2480–2495`](../crates/dendri-lang-cpp/tests/conformance.rs#L2480)
- **Descrição e evidência** As referências ainda misturam Wave 1, marcadores de planeamento e famílias já implementadas. A descrição de OOP C++ é mais restritiva do que os testes e o oposto acontece na promessa de equivalência do README.
- **Causa-raiz** A matriz declarativa e a ajuda descrevem uma seleção histórica de capacidades. Um gate de drift compara o texto com definições que também podem estar desatualizadas.
- **Pré-condições e reprodução** Comparar `translate --help` com as opções de linguagem e a linha OOP da feature matrix com o caso `cpp_asl_oop_v1_classes_inheritance_super_defaults_and_roundtrip`.
- **Comportamento esperado e observado** Esperado: cada capacidade e limitação traçável a teste atual. Observado: o texto Wave 1 lista quatro linguagens e a opção aceita seis, e OOP C++ aparece incompleto na matriz.
- **Impacto no utilizador e no sistema** Confusão sobre o subconjunto utilizável, importação/exportação e estado declarado de Files.
- **Correção proposta** Fazer derivar ajuda e matriz de capacidades exercitadas, acrescentar limites e alinhar o documento UI ao fluxo atual.
- **Regressão sugerida** Snapshot de ajuda, matriz por frontend e testes de exemplos do README que exijam resultado observável.
- **Esforço** S. **Dependências** Consolidar estado de COMP-001/002 e FEAT-001. **Risco de regressão** Baixo.


## 25. Potenciais Bugs e Riscos

### DATA-005 — Interrupção numa operação multi-ficheiro pode deixar um bundle parcial

- **Categoria** DATA · **Severidade** MEDIUM · **Prioridade** P2 · **Confiança** SUSPECTED.
- **Crates ou áreas** dendri-files, dendri-project. **Símbolos** place, save_project_atomic. **Requisitos** DEF-010, F4 e ADR-006. **Ficheiros e linhas** [`crates/dendri-files/src/lib.rs:705–762`](../crates/dendri-files/src/lib.rs#L705) · [`crates/dendri-project/src/lib.rs:85–116`](../crates/dendri-project/src/lib.rs#L85)
- **Descrição e evidência** O move copia membros, grava o manifesto e só depois retira o original. O caminho de erro na criação de diretório regressa antes da limpeza dos membros já criados. A durabilidade após perda de energia depende do sistema de ficheiros.
- **Causa-raiz** Não existe uma transação durável para o conjunto. `sync_all` atua no ficheiro temporário e a operação depende das garantias de commit do rename.
- **Pré-condições e reprodução** Preparar uma cópia com biblioteca e sidecar e injetar falhas de E/S em cada etapa sob um harness de filesystem. A auditoria não realizou a injeção.
- **Comportamento esperado e observado** Esperado: pré-estado íntegro ou novo estado completo, com procedimento de recuperação. Risco observado no código: sidecars parciais ou duas localizações quando falha um passo.
- **Impacto no utilizador e no sistema** Restos, referências desatualizadas e recuperação ambígua. Probabilidade real e impacto na alimentação interrompida a medir.
- **Correção proposta** Usar staging, registar fase de commit, tratar reversão de criação e normalizar poderes do filesystem por plataforma.
- **Regressão sugerida** Negar criação e escrita na segunda operação, interromper em cada etapa de commit, reabrir e verificar os membros e checksums.
- **Esforço** M. **Dependências** Política de Save e staging de bundles. **Risco de regressão** Médio, compatibilidade e semântica cross-filesystem.

### PERF-002 — Trabalho no ciclo da UI pode degradar projetos grandes

- **Categoria** PERF · **Severidade** MEDIUM · **Prioridade** P2 · **Confiança** SUSPECTED.
- **Crates ou áreas** dendri-editor, dendri-canvas, dendri-wm. **Símbolos** App::ui, code_editor, jumps_of e Shell::transact. **Requisitos** ADR-021 e desenho de responsividade UI. **Ficheiros e linhas** [`crates/dendri-editor/src/app/mod.rs:424–448`](../crates/dendri-editor/src/app/mod.rs#L424) · [`crates/dendri-editor/src/app/code.rs:1387–1402`](../crates/dendri-editor/src/app/code.rs#L1387) · [`crates/dendri-canvas/src/route.rs:95–115`](../crates/dendri-canvas/src/route.rs#L95) · [`crates/dendri-wm/src/lib.rs:1121–1135`](../crates/dendri-wm/src/lib.rs#L1121)
- **Descrição e evidência** Mudanças por tecla podem disparar parse/merge/validação e o loop consulta o estado em disco. Há routing com pares de segmentos e clonagem de shell.
- **Causa-raiz** Trabalhos síncronos têm custo dependente do tamanho. Os testes de layout existentes exercitam projetos pequenos, sem orçamento de frames.
- **Pré-condições e reprodução** Medir p50/p95/p99 de frame, volume de alocações e tempo até validar em editor com vários módulos e canvas com centenas de ligações. A auditoria mediu apenas arranque e MNA.
- **Comportamento esperado e observado** Esperado: manter interações dentro de orçamento definido. Risco teórico: latência perceptível e pausas de edição, sem limiar medido.
- **Impacto no utilizador e no sistema** Degradação de ergonomia para projetos grandes. Atribuição relativa a cada subsistema em aberto.
- **Correção proposta** Instrumentar tempos, usar debounce/revisão para resultados e medir antes de cachear ou substituir algoritmos.
- **Regressão sugerida** Bench de digitação, drag e rerouting com n crescente e teste de cancelamento de revisão desatualizada.
- **Esforço** M. **Dependências** Fixtures de escala e instrumentação. **Risco de regressão** Médio, risco de projeções ou avisos desatualizados.


| Risco | Probabilidade no fluxo avaliado | Impacto | Fonte |
|---|---|---|---|
| Sobrescrita de alterações concorrentes e perda de rascunhos | Alta com duas instâncias/editor externo ou foco entre placas | Crítico no ficheiro persistido, elevado nos rascunhos | DATA-001/002/003 |
| Tradução altera lógica de controlo | Confirmada para divisão e resto negativos e exportação SFC | Crítico ou elevado | COMP-001/002 |
| Relógio e medições incoerentes | Confirmada para pulso limitado e configuração contraditória | Elevado | SIM-001/002/003 |
| Segredo ou contexto exposto no host | Condicional à observabilidade do processo | Elevado | SEC-001 |
| Gate verde sem ensaiar os casos relevantes | Alta nos alvos omitidos, conhecida no oráculo SFC separado | Médio a elevado | CI-001, COMP-002 |
| Transação interrompida e recuperação de bundle | Desconhecida em falhas de alimentação/permissões reais | Médio, pode elevar-se com múltiplos membros | DATA-005 |
| Perda de fluidez do desktop em escala | Por medir | Médio | PERF-002 |

## 26. Dívida Técnica

O maior custo é a divergência entre caminhos funcionais com contratos semelhantes. O SFC tem múltiplas projeções, a CLI e o desktop compõem backends diferentes e o projeto tem estados ASL confirmado, drafts, propostas, snapshots e configs de apps sem um protocolo comum de revisão. Os módulos monolíticos de parsing e semântica tornam mais difícil localizar e corrigir incompatibilidades. O custo de estabilização é menor se as mudanças incidirem nas fronteiras que geram contradições. A arquitetura já dispõe de tipos, separação em crates e oráculos que podem ser reaproveitados.

## 27. Oportunidades de Melhoria

- Partilhar semântica de lowering de SFC e fronteiras de validação entre clientes e toolchains.
- Tornar explícita a distinção entre projeto editável, executável validado e estado de apresentação.
- Expor estado de validade elétrica e agenda de eventos com garantias comuns a todos os backends.
- Sustentar documentação e gates de compatibilidade com exemplos comportamentais executados pelo utilizador.
- Associar orçamento de desempenho a workloads realistas e aprovar mudanças contra oráculos numéricos.

## 28. Avaliação de Maturidade Técnica

Escala de 0 a 10 por dimensão. A nota combina completude observável do caminho, qualidade dos contratos e evidência independente. 0–2 indica deficiências críticas, 3–4 deficiências importantes, 5–6 funcionamento com limitações, 7–8 base sólida com melhorias e 9–10 maturidade amplamente demonstrada. A confiança avalia o alcance da evidência e é independente da nota. Não se calcula média ou percentagem de conclusão.

| Dimensão | Nota | Confiança | Justificação |
|---|---:|---|---|
| Arquitetura | 6 | Alta | DAG coerente e ASL central, com fronteiras duplicadas |
| Qualidade Rust | 7 | Alta | Lints, tipos e testes positivos. Custo de manutenção em módulos grandes |
| Integridade ASL | 6 | Alta | AST e schema funcionais, com desvios de revisão e de validação |
| Transpilação | 4 | Alta | Dois defeitos fortes sobre caminhos anunciados |
| Simulação | 4 | Alta | Perda de evento por passos e resultado inválido possível |
| Precisão numérica | 6 | Alta nos casos ensaiados | Codecs e oráculos analíticos passam. Estado do solver pode ser ignorado |
| Modelação de hardware | 5 | Média | catálogo, testes e modelos presentes. Integração e perfis divergentes |
| Completude funcional | 5 | Alta | As principais entradas funcionam em subconjuntos, com bloqueios nos fluxos principais |
| Segurança | 5 | Média | validação, provenance, sandboxes de teste e confinamento existentes. Exposição em argv e advisories desconhecidos |
| Desempenho | 6 | Média | modelos pequenos medidos com latência baixa. MNA cresce rapidamente na amostra |
| Escalabilidade | 4 | Média | solver denso e heurísticas de UI, sem provas de cargas industriais |
| Manutenibilidade | 5 | Alta | boa divisão por crates com múltiplas projeções e módulos muito extensos |
| Integridade de dados | 2 | Alta | sobrescrita reproduzida, buffers e revisões sem proteção comum |
| Testes | 7 | Alta | testes diversificados e reais. Falha WM e lacunas de caminho |
| CI/CD | 6 | Alta local | gates extensos, cobertura semanal incompleta e execução local vermelha |
| UI/UX | 6 | Média | estação nativa observada e automatizada, fluxos de dados e layout parciais |
| Acessibilidade | 5 | Média-baixa | AccessKit e contrastes têm evidência. Experiência assistiva requer ensaio |
| Documentação | 6 | Alta | contratos detalhados e alguns desfasamentos materiais |
| Preparação para produção | 3 | Alta | risco de perda de dados e resultados falsos em workflows principais |

## 29. Avaliação de Preparação para Produção

**Pre-Alpha.** Há produto executável, várias aplicações e um núcleo simulável, suficientes para ensaios internos e desenvolvimento. O uso com dados de trabalho que tenham de ser preservados ou com resultados que orientem decisões de engenharia exige gates de integridade e correção ainda ausentes. Para chegar a Alpha, resolver os P0, retirar promessas dos caminhos sem equivalência e corrigir a falha determinística da WM. Para uma Beta, repetir cenários por plataforma, executar fuzz, medir cobertura funcional e validar recuperação de dados e distribuição. Certificação e fidelidade em hardware requerem uma fase própria e referências independentes.

## 30. Top 20 Prioridades de Engenharia

A ordem considera primeiro consequências irreversíveis para dados e resultados, depois a criação de projetos em branco, a estabilidade do milestone, a qualidade da verificação e a expansão. A lista destaca os 20 trabalhos prioritários do roadmap. T17 e T18 validam riscos ainda por reproduzir.

1. **T01** — Proteger gravação contra alterações concorrentes (DATA-001)
2. **T02** — Preservar rascunhos e impedir descarte implícito (DATA-002)
3. **T03** — Restabelecer divisão/resto portáveis (COMP-001)
4. **T04** — Gerar SFC executável pela CLI e desktop (COMP-002)
5. **T05** — Introduzir eventos elétricos no scheduler (SIM-001)
6. **T06** — Propagar validade elétrica e erros ao utilizador (SIM-002)
7. **T21** — Criar um projeto em branco com New e `Ctrl+N`
8. **T07** — Estabilizar o primeiro tile e propriedades WM (UI-001)
9. **T08** — Aplicar propostas só após validar base atual (DATA-003)
10. **T09** — Fazer falhar corretamente gates e cobrir alvos ativos (CI-001)
11. **T10** — Validar parâmetros físicos antes do solver (SIM-003)
12. **T11** — Partilhar o gate de execução (ARCH-001)
13. **T12** — Retirar segredos de argv e desbloquear o editor (SEC-001)
14. **T13** — Recuperar a demonstração inicial Uno (FEAT-001)
15. **T14** — Vincular o dashboard ao projeto com compatibilidade (DATA-004)
16. **T15** — Unificar composição e declarar capacidade de hardware (ARCH-002)
17. **T16** — Definir budgets e caminhos da MNA por ilha (PERF-001)
18. **T17** — Verificar e reforçar transação de bundles (DATA-005)
19. **T18** — Medir escala do desktop e atacar gargalos observados (PERF-002)
20. **T19** — Publicar limites de compatibilidade e versão de projeto (DOC-001, ASL-001)

## 31. Roadmap de Correções e Melhorias

Esforço relativo para um engenheiro familiarizado com Rust e execução do workspace. **XS** < meio dia, **S** meio dia a dois dias, **M** três a cinco dias, **L** uma a duas semanas, **XL** mais de duas semanas. Exclui compra de hardware, homologação industrial e revisão jurídica. As estimativas com mudança de contrato dependem dos formatos que a equipa decidir manter.

### Fase 0 — Estabilização crítica

**T01 — Proteger gravação contra alterações concorrentes** · DATA-001 · P0 · M

- **Componentes e abordagem** Session, Files e Project. Verificar revisão no commit, guardar as duas versões e condicionar a confirmação.
- **Justificação e benefício** Conservar trabalho local e externo. **Dependências** —.
- **Aceitação** Dupla instância, mudança tardia e erro de escrita preservam ambas as versões. **DoD e regressão** Teste de UI Save passa e o backup recupera a revisão anterior.

**T02 — Preservar rascunhos e impedir descarte implícito** · DATA-002 · P0 · M

- **Componentes e abordagem** Editor e Sync. Chave persistente por projeto, placa e vista, guard nas transições.
- **Justificação e benefício** Recuperar texto ainda inválido. **Dependências** T01.
- **Aceitação** Troca de placa/projeto e Undo mantêm o draft e o último ASL executável. **DoD e regressão** Testes multi-vista passam para texto válido e inválido.

**T03 — Restabelecer divisão/resto portáveis** · COMP-001 · P0 · M

- **Componentes e abordagem** MicroPython, VM e Diff. Modelar truncagem e piso e emitir por tipos resolvidos.
- **Justificação e benefício** Evitar mudanças na lógica de controlo. **Dependências** —.
- **Aceitação** Oráculos C++, VM e Python concordam em todos os sinais e explicitam erros. **DoD e regressão** Matriz diferencial de zero, mínimos e variáveis ligada à CLI.

**T04 — Gerar SFC executável pela CLI e desktop** · COMP-002 · P0 · L

- **Componentes e abordagem** Frontends C++/ST, SFC e Diff. Partilhar lowering de duas fases e declarações de estado.
- **Justificação e benefício** Código exportado compilável e equivalente. **Dependências** —.
- **Aceitação** SFC mínimo e Rule 5 passam em g++ e RuSTy no caminho do utilizador. **DoD e regressão** Fixtures temporais, prioridades e ações passam em export real.

**T05 — Introduzir eventos elétricos no scheduler** · SIM-001 · P0 · L

- **Componentes e abordagem** SimKernel e ElectricalBackend. Selecionar mínimo entre agenda CPU e backend e documentar desempates.
- **Justificação e benefício** Reprodutibilidade do co-sim. **Dependências** —.
- **Aceitação** Um mesmo pulso produz a mesma IRQ com qualquer partição ensaiada. **DoD e regressão** Regressões de IRQ, PLC, PWM e UART verdes.

**T06 — Propagar validade elétrica e erros ao utilizador** · SIM-002 · P0 · L

- **Componentes e abordagem** Circuit, Kernel, CLI e desktop. Transportar o fault por ilha e invalidar leituras dependentes.
- **Justificação e benefício** Evitar resultados numéricos falsos. **Dependências** T05.
- **Aceitação** Circuito incompatível exibe fault e leitura inválida, sem travar ilhas boas. **DoD e regressão** Oráculos, testes de UI e critérios de saída CLI verdes.

**T21 — Criar um projeto em branco com New e `Ctrl+N`** · Requisito da secção 23 · P1 · S

- **Componentes e abordagem** `dendri-editor`, Files, menu File, keymap e `Session`. Ligar o botão **New** em Files, o item **File → New** e `Ctrl+N` à mesma ação de criação. Inicializar um projeto v2 válido em memória, sem caminho de gravação e sem placas, componentes, ligações ou código pré-carregados.
- **Justificação e benefício** Permitir começar um projeto do zero durante a sessão. **Dependências** T02 para proteger as alterações por guardar e os rascunhos ao trocar de projeto.
- **Aceitação** As três entradas abrem o mesmo projeto em branco. A primeira gravação permite escolher onde guardar e o ficheiro reabre vazio. **DoD e regressão** Testar botão, menu e atalho, confirmação e cancelamento com alterações pendentes, e o percurso **New from Template**.

### Fase 1 — Correção e fiabilidade

**T07 — Estabilizar o primeiro tile e propriedades WM** · UI-001 · P1 · S

- **Componentes e abordagem** WM e desktop. Tratar árvore vazia no toggle e capturar sequência de domínio.
- **Justificação e benefício** Retirar a falha aleatória da suíte. **Dependências** —.
- **Aceitação** Reprodução reduzida e shell/tiling em 640×480 e 1280×800 funcionam. **DoD e regressão** Teste determinístico e propriedades passam.

**T08 — Aplicar propostas só após validar base atual** · DATA-003 · P1 · M

- **Componentes e abordagem** Copilot, Session e Sync. Criar patch granular, detetar conflitos e validar no Apply.
- **Justificação e benefício** Preservar alterações entre proposta e aplicação. **Dependências** T01.
- **Aceitação** Mudança independente sobrevive ou proposta é bloqueada. **DoD e regressão** Testes intra e multi-board e Undo passam.

**T09 — Fazer falhar corretamente gates e cobrir alvos ativos** · CI-001 · P1 · S

- **Componentes e abordagem** CI e fuzz. Resolver árvore com lock e validar lista de fuzz a partir do manifesto.
- **Justificação e benefício** Eliminar falsos verdes. **Dependências** —.
- **Aceitação** Erro Cargo falha o gate e todos os 12 targets entram na agenda. **DoD e regressão** Teste de workflow e execução agendada observável.

**T10 — Validar parâmetros físicos antes do solver** · SIM-003 · P1 · M

- **Componentes e abordagem** Assets, Validate e Circuit. Convergir sobre tipos, unidades e limites com defaults só na ausência.
- **Justificação e benefício** Evitar modelos silenciosamente alterados. **Dependências** T06.
- **Aceitação** Mesmos diagnósticos em CLI e desktop para unidade sintática inválida e negativo. **DoD e regressão** Matriz de parâmetros e projetos antigos passa.

**T11 — Partilhar o gate de execução** · ARCH-001 · P1 · M

- **Componentes e abordagem** Editor, CLI, kernel e Validate. Separar carregamento/editabilidade e candidato validado para ligar ao motor.
- **Justificação e benefício** Coerência de validação. **Dependências** T10.
- **Aceitação** Play e CLI bloqueiam o mesmo conjunto de configurações inválidas. **DoD e regressão** Testes de catálogo, Foreign e capacidades por entrada verdes.

**T12 — Retirar segredos de argv e desbloquear o editor** · SEC-001 · P1 · M

- **Componentes e abordagem** Copilot e transporte. Usar cliente em memória, endpoint validado, cancelamento e erros redigidos.
- **Justificação e benefício** Reduzir exposição e bloqueios. **Dependências** —.
- **Aceitação** Mocks demonstram headers e segredos privados e execução sem bloquear frames. **DoD e regressão** Teste local por provider, sem credenciais ou chamadas externas.

### Fase 2 — Conclusão funcional

**T13 — Recuperar a demonstração inicial Uno** · FEAT-001 · P1 · S

- **Componentes e abordagem** Templates, assets e desktop. Adicionar circuito e lógica mínimo com oráculo de atuação por template.
- **Justificação e benefício** Quickstart observável. **Dependências** T05.
- **Aceitação** A atuação muda D13 e resposta do LED dentro do tempo previsto. **DoD e regressão** Teste de starter confere circuito e resultado, não só o hash.

**T14 — Vincular o dashboard ao projeto com compatibilidade** · DATA-004 · P2 · M

- **Componentes e abordagem** HMI, Session e schema. Persistir configuração, separar Undo e epoch e validar bindings.
- **Justificação e benefício** Reabrir dashboards personalizados. **Dependências** T02.
- **Aceitação** Guardar, reabrir e desfazer alteração sem reconstruir o layout. **DoD e regressão** Teste de ficheiro e sidebar com bindings válidos/órfãos.

### Fase 3 — Arquitetura e desempenho

**T15 — Unificar composição e declarar capacidade de hardware** · ARCH-002 · P2 · L

- **Componentes e abordagem** Circuit, editor, buses e physics. Configurar registo de modelos, explicitar modelo ausente e alinhar headless/GUI.
- **Justificação e benefício** Paridade de simulação e adição de placas com menos código. **Dependências** T05, T10, T11.
- **Aceitação** Mesmo projeto tem traces consensuais ou aviso explícito por função. **DoD e regressão** Fixtures UART, ADC, PWM e modelo físico nos dois adaptadores.

**T16 — Definir budgets e caminhos da MNA por ilha** · PERF-001 · P2 · L

- **Componentes e abordagem** Circuit e bench. Comparar esparsidade e reutilização com tolerâncias mantidas.
- **Justificação e benefício** Menor custo em circuitos grandes. **Dependências** T06.
- **Aceitação** Melhorar mediana na cadeia e controlar erros dos Tiers 1–3. **DoD e regressão** Benchmark versionado, parâmetros e regressões físicas mantidos.

**T17 — Verificar e reforçar transação de bundles** · DATA-005 · P2 · M

- **Componentes e abordagem** Files e Project. Injetar falhas, usar staging e instituir recuperação nas etapas com evidência.
- **Justificação e benefício** Reduzir estados parciais em disco. **Dependências** T01.
- **Aceitação** Cada falha controlada preserva versão íntegra e caminho recuperável. **DoD e regressão** Testes de criação de diretório, rename, volume e shutdown.

**T18 — Medir escala do desktop e atacar gargalos observados** · PERF-002 · P2 · M

- **Componentes e abordagem** Editor, canvas e WM. Instrumentar, variar grafo e fontes e coalescer trabalho pesado se confirmado.
- **Justificação e benefício** Interações previsíveis em projetos grandes. **Dependências** —.
- **Aceitação** p50/p95/p99 e escala registados com regressão mensurável. **DoD e regressão** Bench de edição, drag, fullscreen, zoom e reaplicação aprovado.

### Fase 4 — Maturidade do produto

**T19 — Publicar limites de compatibilidade e versão de projeto** · DOC-001, ASL-001 · P2 · M

- **Componentes e abordagem** Docs, CLI, LBCs e Validate. Formalizar versão ASL e atualizar a matriz desde capacidades verificadas.
- **Justificação e benefício** Documentação fiel e migração explícita. **Dependências** T03, T04, T13.
- **Aceitação** Versão futura recusada ou informada conforme contrato, ajuda lista seis línguas. **DoD e regressão** Snapshot e testes de exemplos, migração e docs passam.

### Fase 5 — Desenvolvimento futuro

**T20 — Estruturar próximas capacidades HMI e hardware** · ARCH-002, DATA-004, DOC-001 · P3 · L

- **Componentes e abordagem** HMI, Core e catálogo. Avaliar interfaces plugáveis e cenários externos só após estabilização, com planificação de fases.
- **Justificação e benefício** Expansão sustentada por contratos e oráculos. **Dependências** T14, T15, T19.
- **Aceitação** Um novo modelo usa registo declarativo e um caso de uso HMI tem ciclo completo verificável. **DoD e regressão** Prova de conceito com fixtures locais, documentação e critérios de release.


O caminho crítico divide-se em dados e correção de execução. T01 desbloqueia T02/T08/T17. T05 estabelece o contrato de eventos de que T06/T15 e a paridade do backend beneficiam. Em paralelo, T03 e T04 podem usar assinaturas e oráculos existentes. T07 e T09 podem ser tratados independentes e habilitar a verificação de integração. T10, T13, T16 e T18 podem partir com fixtures dedicadas. T20 depende de evidência de estabilidade suficiente dos fluxos a publicar.

## 32. Próximos Passos

1. Bloquear Save quando o ficheiro mudou e tornar recuperáveis as duas revisões.
2. Corrigir divisão e resto com sinal, compilar o código exportado pela rota normal e tornar a verificação comportamental obrigatória.
3. Corrigir a agenda elétrica, expor falhas MNA e garantir equivalência ao partir a mesma timeline em passos diferentes.
4. Preservar drafts, trabalhar com propostas conscientes da revisão e bloquear Play perante erros semânticos.
5. Tornar a falha WM um caso determinístico, eliminar falsos verdes de CI e fixar um milestone de estabilização com critérios observáveis.

O milestone seguinte deve exigir os P0, a criação de projetos em branco pelo botão **New** e por `Ctrl+N`, exemplos com oráculos independentes, execução local e em CI dos gates correspondentes e validação de dados no desktop. Funcionalidades novas de hardware, IA e SCADA devem depender desses critérios.

## 33. Conclusão

1. **Capacidade atual.** Edição e persistência de ASL, tradutores de subconjuntos, desktop de engenharia, simulação MCU/PLC com backends e catálogo funcional.
2. **Funcionalidades verificadas.** Gates CLI, importação dos quatro exemplos, round-trip das seis amostras nativas, codecs auditados, circuitos analíticos e diferencial dos 25 cenários enumerados.
3. **Implementações parciais.** Tradução cruzada, execução elétrica, Files, edição sincronizada, HMI, composição de buses e acessibilidade.
4. **Demonstrações e placeholders.** A geração offline é um modelo fixo. O starter Uno anuncia uma função ausente. A interligação remota SCADA/IoT não ficou demonstrada.
5. **Defeitos mais perigosos.** Save sobrepõe revisão externa, divisão sinalizada altera cálculo, o kernel pode perder uma interrupção e o solver pode divulgar valores sem convergência.
6. **Fraquezas arquiteturais.** Falta de revisão transacional comum e duplicação de projeções e instalação de backends.
7. **Papel do ASL.** Exerce o papel de núcleo persistido e executado. Validação e projeção variam entre clientes, com quebra da garantia de fonte semântica canónica.
8. **Equivalência.** Há evidência por subconjunto. Os contraexemplos afastam uma garantia geral.
9. **Determinismo.** Três repetições por starter produziram os mesmos resumos. Partir a mesma timeline em passos diferentes alterou a contagem de IRQ.
10. **Precisão.** Os seis casos analíticos sustentam precisão local. Outras topologias, ausências de modelo e falhas do solver condicionam confiança.
11. **Segurança de dados.** Criação, reabertura e persistência usuais funcionam. O conflito reproduzido e a retenção de rascunho impedem depender do fluxo para dados críticos.
12. **Confiança dos testes.** Elevada em comportamentos exercitados por oráculos. A suíte esteve vermelha num alvo e vários gates deixam caminhos por cobrir.
13. **Expansão.** A divisão Cargo suporta crescimento. Catálogos elétricos, contrato do scheduler e projeções ganham precedência sobre novas linguagens/protocolos.
14. **Impedimentos de produção.** Integridade de dados, semântica de exportação, resultados elétricos inválidos, perda de evento, lacunas de CI e revisão multi-plataforma.
15. **Correções antes de funcionalidades.** P0 da persistência, equivalência e motor, depois invariantes de execução e CI.
16. **Próximas capacidades.** Recuperação de drafts, transações por revisão, exportações executáveis verificadas e frontends sobre validação/backend partilhados.
17. **Próximo milestone.** Estabilização com testes pelas entradas normais, provas reproduzíveis e critérios de aceitação do roadmap.
18. **Cinco ações imediatas.** Gate de Save, equivalência inteira e de SFC, agenda elétrica e convergência, rascunhos e validação, WM e gates CI.

## 34. Apêndices e Evidências

### 34.1 Estados do repositório e exclusões

O estado inicial foi `## v2...origin/v2 [ahead 3]` e não havia alterações em ficheiros no âmbito. O snapshot imediatamente anterior à entrega apresentou o mesmo estado e os **422 hashes SHA-256** coincidiram. A verificação pós-gravação foi efetuada separadamente sobre o estado final, cuja única adição esperada é o relatório. Os ficheiros pré-existentes e o commit auditado preservaram-se. O ficheiro de regressão gerado durante a execução original da suite foi movido para `/tmp` depois de se confirmar que foi criado nessa execução.

Para reproduzir o controlo, consultar `git --no-optional-locks status --porcelain=v1 --branch --untracked-files=all -- . ':(exclude,top)legacy' ':(exclude,top)target' ':(exclude,top)fuzz/target'`. A lista de hashes foi derivada de `git ls-files --cached --others --exclude-standard` com as mesmas exclusões, sem seguir symlinks. A pasta de exportação ignorada `build/` não entrou em métricas de código.

### 34.2 Grafo de dependências

Setas do consumidor para fornecedor. O diagrama apresenta as principais dependências normais do grafo real. A tabela abaixo enumera os arcos e as dependências dev, incluindo os auxiliares de conformance.

```mermaid
flowchart TD
    editor --> wm & canvas & files & sync & circuit & bus & physics
    cli --> diff & assets & kernel & circuit & validator & project
    diff --> frontends & vm & core
    editor --> frontends & core & kernel & validator & project
    sync --> core & validator & project
    frontends --> core & expr & ast
    circuit --> kernel & vm & ast
    kernel --> vm & ast
    physics --> circuit & bus
    canvas --> assets & theme
    files --> validator & project & span
    vm --> ast & span
    validator --> ast & stdlib & span
    assets --> validator & ast & theme & stdlib
    project --> expr & ast & span
    core --> ast & stdlib & span
    expr --> ast & span
```

As dependências internas usam o nome sem o prefixo `dendri-`. O sufixo `(dev)` indica dependência de desenvolvimento.

| Membro | Internas normais | Internas dev | Externas diretas |
| --- | --- | --- | --- |
| dendri-assets | ast, stdlib, theme, validate | project | hex, libm, resvg, roxmltree, serde, sha2, tempfile (dev), thiserror, tiny-skia, toml, usvg |
| dendri-ast | span | — | serde, thiserror |
| dendri-bus | ast | — | serde, thiserror |
| dendri-canvas | assets, theme | — | resvg, tiny-skia, toml, usvg |
| dendri-circuit | ast, sim-kernel, vm | project | libm, serde, thiserror |
| dendri-cli | assets, ast, circuit, diff, frontend-core, lang-cpp, lang-ladder, lang-micropython, lang-rust, lang-sfc, lang-st, project, sim-kernel, span, stdlib, validate | — | clap, hex, libm, resvg, serde, sha2, tempfile (dev), thiserror, tiny-skia, toml, usvg |
| dendri-diff | ast, circuit, frontend-core, lang-cpp, lang-ladder, lang-micropython, lang-rust, lang-sfc, lang-st, span, vm | assets, validate | tempfile, thiserror |
| dendri-editor | ast, bus, canvas, circuit, files, frontend-core, lang-cpp, lang-ladder, lang-micropython, lang-rust, lang-sfc, lang-st, physics, project, sim-kernel, span, sync, theme, validate, vm, wm | — | directories, eframe, egui, egui_kittest (dev), hex (dev), resvg, rfd, serde, sha2 (dev), tempfile (dev), tiny-skia, toml, usvg |
| dendri-expr | ast, span | — | proptest (dev), thiserror |
| dendri-files | ast, project, span, validate | — | proptest (dev), serde, sha2, tempfile (dev), toml |
| dendri-frontend-core | ast, span, stdlib | — | hex, proptest (dev), serde, sha2, thiserror, toml |
| dendri-lang-cpp | ast, frontend-core, span, stdlib | validate | proptest (dev) |
| dendri-lang-ladder | ast, expr, frontend-core, span, stdlib | vm | proptest (dev) |
| dendri-lang-micropython | ast, frontend-core, lang-ladder, lang-sfc, span, stdlib | validate, vm | proptest (dev) |
| dendri-lang-rust | ast, frontend-core, lang-ladder, lang-sfc, span, stdlib | validate, vm | proptest (dev) |
| dendri-lang-sfc | ast, frontend-core, span, stdlib | validate, vm | proptest (dev) |
| dendri-lang-st | ast, frontend-core, span, stdlib | validate, vm | proptest (dev) |
| dendri-physics | bus, circuit | ast, project, sim-kernel, vm | libm, serde, thiserror |
| dendri-project | ast, expr, span | — | serde, tempfile (dev), thiserror, toml |
| dendri-sim-kernel | ast, vm | files, project, span, validate | serde, thiserror |
| dendri-span | — | — | proptest (dev), serde |
| dendri-stdlib | — | — | serde, thiserror, toml |
| dendri-sync | ast, frontend-core, project, span, validate | assets, lang-cpp, lang-ladder, lang-micropython, lang-rust, lang-sfc, lang-st, sim-kernel, vm | serde, thiserror |
| dendri-theme | — | — | libm, serde |
| dendri-validate | ast, span, stdlib | project | — |
| dendri-vm | ast, span | project | libm, proptest (dev), serde, thiserror |
| dendri-wm | — | — | proptest (dev) |

### 34.3 Registo de comandos

**PASS** significa sucesso face ao objetivo do comando. **FAIL** é uma falha de aplicação ou gate. **BLOCKED** identifica uma limitação externa, **SKIPPED** uma verificação deliberadamente não executada, **NOT AVAILABLE** ferramenta ausente e **TIMEOUT** expiração do limite. Nos ensaios negativos, exit 1 é PASS quando a rejeição era esperada. Um comando com exit 0 pode ser FAIL face a um oráculo funcional. A tabela usa `dendri` para o binário auditado. `<tmp>` designa a pasta de ensaio. As durações são parede, incluindo arranque Cargo e possíveis esperas pelo diretório de build. Entradas absolutas do utilizador são abreviadas para tornar a tabela executável noutro checkout.

| Comando e finalidade | Estado | Exit | s | Resultado relevante |
| --- | --- | --- | --- | --- |
| `rustc --version --verbose` | PASS | 0 | 0,019 | rustc 1.100.0 (0ef1bc386 2026-11-09) · LLVM 23.1.5 |
| `cargo --version` | PASS | 0 | 0,016 | cargo 1.100.0 (3acc79c0c 2026-11-05) |
| `cargo metadata --locked --no-deps --format-version 1` | PASS | 0 | 0,024 | 27 membros, manifestos, targets e dependências |
| `cargo fmt --all -- --check` | PASS | 0 | 1,26 | Sem saída ou avisos |
| `cargo check --locked --workspace --all-targets` | PASS | 0 | 27,172 | Finished `dev` profile [unoptimized] target(s) in 27.13s |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | PASS | 0 | 5,048 | Finished `dev` profile [unoptimized] target(s) in 4.98s |
| `cargo test --locked --workspace --no-fail-fast` | FAIL | 101 | 108,633 | 491 passaram e 1 falhou em dendri-wm. Zero ignorados |
| `cargo test --locked --release -p dendri-ast numeric::tests` | PASS | 0 | 3,579 | 5 T-NUM passaram em release. 4 testes de outras áreas filtrados |
| `cargo tree --locked --workspace --duplicates` | PASS | 0 | 0,149 | Grafo resolvido. Sem múltiplas versões usvg |
| `cargo tree --locked --workspace -e normal --prefix none --format '{p} \| {l}'` | PASS | 0 | 0,138 | Dependências normais e licenças declaradas no alvo Linux |
| `cargo --list` | PASS | 0 | 0,018 | Lista local de subcomandos Cargo |
| `cargo build --locked -p dendri-cli` | PASS | 0 | 51,351 | Finished `dev` profile [unoptimized] target(s) in 51.32s |
| `cargo run --locked -q -p dendri-cli -- standards-check` | PASS | 0 | 0,148 | standards-check OK \| file=assets/standards.toml \| standards=14 |
| `cargo run --locked -q -p dendri-cli -- provenance-check` | PASS | 0 | 0,115 | provenance-check OK \| checked_profiles=20 \| third_party=1 \| ml_restricted=0 |
| `cargo run --locked -q -p dendri-cli -- asset-check` | PASS | 0 | 0,264 | asset-check OK \| boards=4 \| components=14 \| standards=14 \| third_party=0 \| ml_restricted=0 |
| `cargo run --locked -q -p dendri-cli -- packs-check` | PASS | 0 | 0,094 | packs-check OK \| packs=4 \| symbols=16 \| ids=arduino-servo,arduino-spi,arduino-wire,plc-modbus-tcp |
| `cargo run --locked -q -p dendri-cli -- ledger-check` | PASS | 0 | 0,381 | ledger-check OK \| milestone=wave-3-exit \| open_deferrals=1 \| rust_files=197 \| foreign_nodes=0 \| active_assumptions=0 |
| `cargo run --locked -q -p dendri-cli -- bench-spice` | PASS | 0 | 0,094 | bench-spice OK \| benchmarks=6 \| max_rel_error=0.006591% (< 0.1%) |
| `cargo run --locked -q -p dendri-cli -- diff-check --suite pr` | PASS | 0 | 2,992 | diff-check OK \| scenarios=21 \| mismatches=0 |
| `dendri --root . diff-check --suite avr-simavr` | PASS | 0 | 1,116 | diff-check OK \| scenarios=4 \| mismatches=0 |
| `(cd fuzz && cargo check --locked --bins)` | PASS | 0 | 44,292 | Finished `dev` profile [unoptimized] target(s) in 44.25s |
| `(cd <tmp>/probe && cargo +1.100.0 run --offline --release)` | FAIL | 101 | 10,713 | Falha de import na sonda temporária. Corrigida antes de repetir |
| `(cd <tmp>/probe && cargo +1.100.0 run --offline --release)` | PASS | 0 | 0,836 | Reproduções WM, MNA, checkpoint e medições concluídas |
| `(cd <tmp>/probe && cargo +1.100.0 run --offline --bin structural)` | PASS | 0 | 6,227 | 36 comparações. Resultados na secção 12 |
| `dendri --root . translate '<tmp>/cases/signed.cpp' --from cpp --to micropython --board esp32-devkitc-v4 --out '<tmp>/cases/signed.py'` | PASS | 0 | 0,005 | translate OK \| from=cpp \| to=micropython \| out=<tmp>/cases/signed.py \| pous=4 \| comments=0 |
| `dendri --root . roundtrip '<tmp>/cases/signed.py' --lang micropython --board esp32-devkitc-v4` | PASS | 0 | 0,005 | Round-trip passou apesar da divergência semântica COMP-001 |
| `g++ -std=c++17 -Wall -Werror '<tmp>/cases/signed-main.cpp' -o '<tmp>/cases/signed-bin'` | PASS | 0 | 0,05 | Sem saída ou avisos |
| `'<tmp>/cases/signed-bin'` | PASS | 0 | 0,002 | -1 -1 |
| `python3 -c 'import runpy,sys; p=runpy.run_path(sys.argv[1]); print(p["divide"](-3,2), p["remainder"](-3,2))' '<tmp>/cases/signed.py'` | FAIL | 0 | 0,016 | -2 1 |
| `g++ -std=c++17 -x c++ -fsyntax-only '<tmp>/cases/sfc-to-cpp.out'` | FAIL | 1 | 0,01 | Compilador rejeitou variáveis Idle e Lit não declaradas |

Casos de fronteira, importações, repetições e pares de tradução. O nome da fixture identifica o propósito de cada linha.

| Comando e finalidade | Estado | Exit | s | Resultado relevante |
| --- | --- | --- | --- | --- |
| `dendri --root . validate '<tmp>/cases/bad_pin.toml'` | PASS | 1 | 0,173 | error[ERR_UNKNOWN_PORT] (board `esp32`): board profile `esp32-devkitc-v4` has no port `GPIO999` |
| `dendri --root . validate '<tmp>/cases/bad_resistance.toml'` | FAIL | 0 | 0,174 | validate OK \| file=<tmp>/cases/bad_resistance.toml |
| `dendri --root . validate '<tmp>/cases/bad_schema.toml'` | PASS | 1 | 0,002 | error[ERR_UNSUPPORTED_VERSION]: unsupported project schema_version `99.0` (expected "2.0") |
| `dendri --root . validate '<tmp>/cases/bad_version.toml'` | FAIL | 0 | 0,176 | validate OK \| file=<tmp>/cases/bad_version.toml |
| `dendri --root . validate '<tmp>/cases/disconnected_input.toml'` | PASS | 0 | 0,17 | validate OK \| file=<tmp>/cases/disconnected_input.toml |
| `dendri --root . validate '<tmp>/cases/division_zero.toml'` | PASS | 0 | 0,17 | validate OK \| file=<tmp>/cases/division_zero.toml |
| `dendri --root . validate '<tmp>/cases/duplicate_board.toml'` | PASS | 1 | 0,173 | error[ERR_DUPLICATE_ID] (board `uno`): duplicate instance id `uno` |
| `dendri --root . validate '<tmp>/cases/empty_expression.toml'` | PASS | 1 | 0,003 | error[ERR_TOML_SYNTAX]: invalid ASL expression ``: unexpected end of expression at 0..0 |
| `dendri --root . validate '<tmp>/cases/empty_project.toml'` | PASS | 0 | 0,179 | validate OK \| file=<tmp>/cases/empty_project.toml |
| `dendri --root . validate '<tmp>/cases/malformed_toml.toml'` | PASS | 1 | 0,002 | error[ERR_TOML_SYNTAX]: invalid table header |
| `dendri --root . validate '<tmp>/cases/missing_profile.toml'` | PASS | 1 | 0,176 | error[ERR_UNKNOWN_PROFILE] (board `uno`): unknown board profile `audit-board-missing` |
| `dendri --root . validate '<tmp>/cases/negative_resistance.toml'` | FAIL | 0 | 0,17 | validate OK \| file=<tmp>/cases/negative_resistance.toml |
| `dendri --root . validate '<tmp>/cases/pin_conflict.toml'` | PASS | 1 | 0,172 | error[ERR_HARDWARE_PIN_CONFLICT] (board `esp32`): hardware pin `GPIO2` is bound more than once on board `esp32` |
| `dendri --root . sim '<tmp>/cases/bad_resistance.toml' --spice --duration-ms 5` | FAIL | 0 | 0,183 | sim OK \| mode=spice-mna \| project=ESP32 MicroPython Button LED \| time_us=5000 \| boards=1 \| trace_events=2501 |
| `dendri --root . sim '<tmp>/cases/bad_version.toml' --spice --duration-ms 5` | FAIL | 0 | 0,173 | sim OK \| mode=spice-mna \| project=Uno button LED \| time_us=5000 \| boards=1 \| trace_events=0 |
| `dendri --root . sim '<tmp>/cases/disconnected_input.toml' --spice --duration-ms 5` | PASS | 0 | 0,182 | sim OK \| mode=spice-mna \| project=ESP32 MicroPython Button LED \| time_us=5000 \| boards=1 \| trace_events=2501 |
| `dendri --root . sim '<tmp>/cases/division_zero.toml' --spice --duration-ms 5` | PASS | 1 | 0,18 | sim RUNTIME ERROR: board `esp32` VM error: division or modulo by zero |
| `dendri --root . sim '<tmp>/cases/empty_project.toml' --spice --duration-ms 5` | PASS | 0 | 0,173 | sim OK \| mode=spice-mna \| project=Uno button LED \| time_us=5000 \| boards=0 \| trace_events=0 |
| `dendri --root . sim '<tmp>/cases/negative_resistance.toml' --spice --duration-ms 5` | PASS | 1 | 0,175 | sim SPICE ERROR: invalid component parameter on `r_led`: resistance must be finite and > 0 |
| `dendri --root . validate '<tmp>/cases/unicode_id.toml'` | PASS | 1 | 0,169 | error[ERR_BAD_ENDPOINT] (board `ação`): invalid board instance id `ação` (expected `^[a-z][a-z0-9_]*$`) |
| `dendri --root . validate '<tmp>/cases/unknown_field.toml'` | PASS | 1 | 0,002 | error[ERR_UNKNOWN_FIELD]: unknown field `unexpected_field`, expected one of `schema_version`, `asl_version`, `requires`, `name`, `author`, `description` |
| `dendri --root . import-dir examples/cpp_smart_pump --out '<tmp>/cases/cpp_smart_pump.toml'` | PASS | 0 | 0,173 | import-dir OK \| dir=examples/cpp_smart_pump \| out=<tmp>/cases/cpp_smart_pump.toml \| profile=arduino-uno-r3 \| modules=2 \| comments=2 |
| `dendri --root . import-dir examples/micropython_reservoir --out '<tmp>/cases/micropython_reservoir.toml'` | PASS | 0 | 0,175 | import-dir OK \| dir=examples/micropython_reservoir \| out=<tmp>/cases/micropython_reservoir.toml \| profile=esp32-devkitc-v4 \| modules=3 \| comments=2 |
| `dendri --root . import-dir examples/rust_pico_hysteresis --out '<tmp>/cases/rust_pico_hysteresis.toml'` | PASS | 0 | 0,173 | import-dir OK \| dir=examples/rust_pico_hysteresis \| out=<tmp>/cases/rust_pico_hysteresis.toml \| profile=raspberry-pi-pico \| modules=2 \| comments=3 |
| `dendri --root . sim '<tmp>/cases/cpp_smart_pump.toml' --spice --duration-ms 20` | PASS | 0 | 0,285 | sim OK \| mode=spice-mna \| project=cpp_smart_pump \| time_us=20000 \| boards=1 \| trace_events=13334 |
| `dendri --root . sim '<tmp>/cases/micropython_reservoir.toml' --spice --duration-ms 20` | PASS | 0 | 0,291 | sim OK \| mode=spice-mna \| project=micropython_reservoir \| time_us=20000 \| boards=1 \| trace_events=10000 |
| `dendri --root . sim '<tmp>/cases/rust_pico_hysteresis.toml' --spice --duration-ms 20` | PASS | 0 | 0,258 | sim OK \| mode=spice-mna \| project=rust_pico_hysteresis \| time_us=20000 \| boards=1 \| trace_events=10000 |
| `dendri --root . sim '<tmp>/cases/st_industrial_conveyor.toml' --spice --duration-ms 20` | PASS | 0 | 0,173 | sim OK \| mode=spice-mna \| project=st_industrial_conveyor \| time_us=20000 \| boards=1 \| trace_events=6 |
| `dendri --root . import-dir examples/st_industrial_conveyor --out '<tmp>/cases/st_industrial_conveyor.toml'` | PASS | 0 | 0,174 | import-dir OK \| dir=examples/st_industrial_conveyor \| out=<tmp>/cases/st_industrial_conveyor.toml \| profile=plc-1200-open-1214 \| modules=2 \| comments=1 |
| `dendri --root . validate '<tmp>/cases/cpp_smart_pump.toml'` | PASS | 0 | 0,174 | validate OK \| file=<tmp>/cases/cpp_smart_pump.toml |
| `dendri --root . validate '<tmp>/cases/micropython_reservoir.toml'` | PASS | 0 | 0,177 | validate OK \| file=<tmp>/cases/micropython_reservoir.toml |
| `dendri --root . validate '<tmp>/cases/rust_pico_hysteresis.toml'` | PASS | 0 | 0,171 | validate OK \| file=<tmp>/cases/rust_pico_hysteresis.toml |
| `dendri --root . validate '<tmp>/cases/st_industrial_conveyor.toml'` | PASS | 0 | 0,173 | validate OK \| file=<tmp>/cases/st_industrial_conveyor.toml |
| `dendri --root . roundtrip '<tmp>/cases/blink.cpp' --lang cpp --board arduino-uno-r3` | PASS | 0 | 0,005 | roundtrip OK \| lang=cpp \| board=arduino-uno-r3 \| pous=2 \| comments=0 \| foreign=0 \| bytes=156 |
| `dendri --root . roundtrip '<tmp>/cases/ld.txt' --lang ladder --board plc-1200-open-1214` | PASS | 0 | 0,006 | roundtrip OK \| lang=ladder \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=228 |
| `dendri --root . roundtrip '<tmp>/cases/blink.py' --lang micropython --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=micropython \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=89 |
| `dendri --root . roundtrip '<tmp>/cases/blink.rs' --lang rust --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=rust \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=264 |
| `dendri --root . roundtrip '<tmp>/cases/sfc.txt' --lang sfc --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=sfc \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=232 |
| `dendri --root . roundtrip '<tmp>/cases/loop.st' --lang st --board plc-1200-open-1214` | PASS | 0 | 0,007 | roundtrip OK \| lang=st \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=101 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/esp32-micropython-blink.toml --spice --duration-ms 50` | PASS | 0 | 0,376 | sim OK \| mode=spice-mna \| project=ESP32 MicroPython Button LED \| time_us=50000 \| boards=1 \| trace_events=25001 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/esp32-micropython-blink.toml --spice --duration-ms 50` | PASS | 0 | 0,377 | sim OK \| mode=spice-mna \| project=ESP32 MicroPython Button LED \| time_us=50000 \| boards=1 \| trace_events=25001 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/esp32-micropython-blink.toml --spice --duration-ms 50` | PASS | 0 | 0,382 | sim OK \| mode=spice-mna \| project=ESP32 MicroPython Button LED \| time_us=50000 \| boards=1 \| trace_events=25001 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/pico-rust-adc-pwm.toml --spice --duration-ms 50` | PASS | 0 | 0,463 | sim OK \| mode=spice-mna \| project=Pico Rust ADC PWM Dimmer \| time_us=50000 \| boards=1 \| trace_events=33334 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/pico-rust-adc-pwm.toml --spice --duration-ms 50` | PASS | 0 | 0,471 | sim OK \| mode=spice-mna \| project=Pico Rust ADC PWM Dimmer \| time_us=50000 \| boards=1 \| trace_events=33334 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/pico-rust-adc-pwm.toml --spice --duration-ms 50` | PASS | 0 | 0,457 | sim OK \| mode=spice-mna \| project=Pico Rust ADC PWM Dimmer \| time_us=50000 \| boards=1 \| trace_events=33334 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/uno-button-led.toml --spice --duration-ms 50` | PASS | 0 | 0,262 | sim OK \| mode=spice-mna \| project=Uno button LED \| time_us=50000 \| boards=1 \| trace_events=0 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/uno-button-led.toml --spice --duration-ms 50` | PASS | 0 | 0,258 | sim OK \| mode=spice-mna \| project=Uno button LED \| time_us=50000 \| boards=1 \| trace_events=0 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/uno-button-led.toml --spice --duration-ms 50` | PASS | 0 | 0,261 | sim OK \| mode=spice-mna \| project=Uno button LED \| time_us=50000 \| boards=1 \| trace_events=0 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/uno-plc-cell.toml --spice --duration-ms 50` | PASS | 0 | 0,264 | sim OK \| mode=spice-mna \| project=Uno + Open PLC Cell \| time_us=50000 \| boards=2 \| trace_events=7 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/uno-plc-cell.toml --spice --duration-ms 50` | PASS | 0 | 0,264 | sim OK \| mode=spice-mna \| project=Uno + Open PLC Cell \| time_us=50000 \| boards=2 \| trace_events=7 |
| `cargo run --locked -q -p dendri-cli -- sim assets/templates/uno-plc-cell.toml --spice --duration-ms 50` | PASS | 0 | 0,265 | sim OK \| mode=spice-mna \| project=Uno + Open PLC Cell \| time_us=50000 \| boards=2 \| trace_events=7 |
| `dendri --root . translate '<tmp>/cases/blink.cpp' --from cpp --to ladder --board arduino-uno-r3 --out '<tmp>/cases/cpp-to-ladder.out'` | PASS | 0 | 0,005 | translate OK \| from=cpp \| to=ladder \| out=<tmp>/cases/cpp-to-ladder.out \| pous=2 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.cpp' --from cpp --to micropython --board arduino-uno-r3 --out '<tmp>/cases/cpp-to-micropython.out'` | PASS | 0 | 0,005 | translate OK \| from=cpp \| to=micropython \| out=<tmp>/cases/cpp-to-micropython.out \| pous=2 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.cpp' --from cpp --to rust --board arduino-uno-r3 --out '<tmp>/cases/cpp-to-rust.out'` | PASS | 0 | 0,006 | translate OK \| from=cpp \| to=rust \| out=<tmp>/cases/cpp-to-rust.out \| pous=2 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.cpp' --from cpp --to sfc --board arduino-uno-r3 --out '<tmp>/cases/cpp-to-sfc.out'` | PASS | 0 | 0,004 | translate OK \| from=cpp \| to=sfc \| out=<tmp>/cases/cpp-to-sfc.out \| pous=2 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.cpp' --from cpp --to st --board arduino-uno-r3 --out '<tmp>/cases/cpp-to-st.out'` | PASS | 0 | 0,005 | translate OK \| from=cpp \| to=st \| out=<tmp>/cases/cpp-to-st.out \| pous=2 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/ld.txt' --from ladder --to cpp --board plc-1200-open-1214 --out '<tmp>/cases/ladder-to-cpp.out'` | PASS | 0 | 0,005 | translate OK \| from=ladder \| to=cpp \| out=<tmp>/cases/ladder-to-cpp.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/ld.txt' --from ladder --to micropython --board plc-1200-open-1214 --out '<tmp>/cases/ladder-to-micropython.out'` | PASS | 0 | 0,005 | translate OK \| from=ladder \| to=micropython \| out=<tmp>/cases/ladder-to-micropython.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/ld.txt' --from ladder --to rust --board plc-1200-open-1214 --out '<tmp>/cases/ladder-to-rust.out'` | PASS | 0 | 0,005 | translate OK \| from=ladder \| to=rust \| out=<tmp>/cases/ladder-to-rust.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/ld.txt' --from ladder --to sfc --board plc-1200-open-1214 --out '<tmp>/cases/ladder-to-sfc.out'` | PASS | 1 | 0,005 | error[ERR_UNSUPPORTED_CAPABILITY] (board `cli_plc`): POU `OB_MAIN` has a Ladder Diagram (`PouBody::Network`) body; use `dendri-lang-ladder` to emit Ladder POUs |
| `dendri --root . translate '<tmp>/cases/ld.txt' --from ladder --to st --board plc-1200-open-1214 --out '<tmp>/cases/ladder-to-st.out'` | PASS | 0 | 0,005 | translate OK \| from=ladder \| to=st \| out=<tmp>/cases/ladder-to-st.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.py' --from micropython --to cpp --board esp32-devkitc-v4 --out '<tmp>/cases/micropython-to-cpp.out'` | PASS | 0 | 0,005 | translate OK \| from=micropython \| to=cpp \| out=<tmp>/cases/micropython-to-cpp.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.py' --from micropython --to ladder --board esp32-devkitc-v4 --out '<tmp>/cases/micropython-to-ladder.out'` | PASS | 0 | 0,004 | translate OK \| from=micropython \| to=ladder \| out=<tmp>/cases/micropython-to-ladder.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.py' --from micropython --to rust --board esp32-devkitc-v4 --out '<tmp>/cases/micropython-to-rust.out'` | PASS | 0 | 0,005 | translate OK \| from=micropython \| to=rust \| out=<tmp>/cases/micropython-to-rust.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.py' --from micropython --to sfc --board esp32-devkitc-v4 --out '<tmp>/cases/micropython-to-sfc.out'` | PASS | 0 | 0,007 | translate OK \| from=micropython \| to=sfc \| out=<tmp>/cases/micropython-to-sfc.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.py' --from micropython --to st --board esp32-devkitc-v4 --out '<tmp>/cases/micropython-to-st.out'` | PASS | 0 | 0,006 | translate OK \| from=micropython \| to=st \| out=<tmp>/cases/micropython-to-st.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.rs' --from rust --to cpp --board esp32-devkitc-v4 --out '<tmp>/cases/rust-to-cpp.out'` | PASS | 0 | 0,005 | translate OK \| from=rust \| to=cpp \| out=<tmp>/cases/rust-to-cpp.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.rs' --from rust --to ladder --board esp32-devkitc-v4 --out '<tmp>/cases/rust-to-ladder.out'` | PASS | 0 | 0,005 | translate OK \| from=rust \| to=ladder \| out=<tmp>/cases/rust-to-ladder.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.rs' --from rust --to micropython --board esp32-devkitc-v4 --out '<tmp>/cases/rust-to-micropython.out'` | PASS | 0 | 0,005 | translate OK \| from=rust \| to=micropython \| out=<tmp>/cases/rust-to-micropython.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.rs' --from rust --to sfc --board esp32-devkitc-v4 --out '<tmp>/cases/rust-to-sfc.out'` | PASS | 0 | 0,004 | translate OK \| from=rust \| to=sfc \| out=<tmp>/cases/rust-to-sfc.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/blink.rs' --from rust --to st --board esp32-devkitc-v4 --out '<tmp>/cases/rust-to-st.out'` | PASS | 0 | 0,005 | translate OK \| from=rust \| to=st \| out=<tmp>/cases/rust-to-st.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/sfc.txt' --from sfc --to cpp --board plc-1200-open-1214 --out '<tmp>/cases/sfc-to-cpp.out'` | PASS | 0 | 0,005 | translate OK \| from=sfc \| to=cpp \| out=<tmp>/cases/sfc-to-cpp.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/sfc.txt' --from sfc --to ladder --board plc-1200-open-1214 --out '<tmp>/cases/sfc-to-ladder.out'` | PASS | 0 | 0,005 | translate OK \| from=sfc \| to=ladder \| out=<tmp>/cases/sfc-to-ladder.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/sfc.txt' --from sfc --to micropython --board plc-1200-open-1214 --out '<tmp>/cases/sfc-to-micropython.out'` | PASS | 0 | 0,004 | translate OK \| from=sfc \| to=micropython \| out=<tmp>/cases/sfc-to-micropython.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/sfc.txt' --from sfc --to rust --board plc-1200-open-1214 --out '<tmp>/cases/sfc-to-rust.out'` | PASS | 0 | 0,005 | translate OK \| from=sfc \| to=rust \| out=<tmp>/cases/sfc-to-rust.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/sfc.txt' --from sfc --to st --board plc-1200-open-1214 --out '<tmp>/cases/sfc-to-st.out'` | PASS | 0 | 0,005 | translate OK \| from=sfc \| to=st \| out=<tmp>/cases/sfc-to-st.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/loop.st' --from st --to cpp --board plc-1200-open-1214 --out '<tmp>/cases/st-to-cpp.out'` | PASS | 0 | 0,006 | translate OK \| from=st \| to=cpp \| out=<tmp>/cases/st-to-cpp.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/loop.st' --from st --to ladder --board plc-1200-open-1214 --out '<tmp>/cases/st-to-ladder.out'` | PASS | 0 | 0,005 | translate OK \| from=st \| to=ladder \| out=<tmp>/cases/st-to-ladder.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/loop.st' --from st --to micropython --board plc-1200-open-1214 --out '<tmp>/cases/st-to-micropython.out'` | PASS | 0 | 0,005 | translate OK \| from=st \| to=micropython \| out=<tmp>/cases/st-to-micropython.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/loop.st' --from st --to rust --board plc-1200-open-1214 --out '<tmp>/cases/st-to-rust.out'` | PASS | 0 | 0,005 | translate OK \| from=st \| to=rust \| out=<tmp>/cases/st-to-rust.out \| pous=1 \| comments=0 |
| `dendri --root . translate '<tmp>/cases/loop.st' --from st --to sfc --board plc-1200-open-1214 --out '<tmp>/cases/st-to-sfc.out'` | PASS | 0 | 0,005 | translate OK \| from=st \| to=sfc \| out=<tmp>/cases/st-to-sfc.out \| pous=1 \| comments=0 |
| `dendri --root . roundtrip '<tmp>/cases/cpp-to-ladder.out' --lang ladder --board arduino-uno-r3` | PASS | 0 | 0,004 | roundtrip OK \| lang=ladder \| board=arduino-uno-r3 \| pous=2 \| comments=0 \| foreign=0 \| bytes=413 |
| `dendri --root . roundtrip '<tmp>/cases/cpp-to-micropython.out' --lang micropython --board arduino-uno-r3` | PASS | 0 | 0,005 | roundtrip OK \| lang=micropython \| board=arduino-uno-r3 \| pous=2 \| comments=0 \| foreign=0 \| bytes=198 |
| `dendri --root . roundtrip '<tmp>/cases/cpp-to-rust.out' --lang rust --board arduino-uno-r3` | PASS | 0 | 0,007 | roundtrip OK \| lang=rust \| board=arduino-uno-r3 \| pous=2 \| comments=0 \| foreign=0 \| bytes=374 |
| `dendri --root . roundtrip '<tmp>/cases/cpp-to-sfc.out' --lang sfc --board arduino-uno-r3` | PASS | 0 | 0,005 | roundtrip OK \| lang=sfc \| board=arduino-uno-r3 \| pous=2 \| comments=0 \| foreign=0 \| bytes=257 |
| `dendri --root . roundtrip '<tmp>/cases/cpp-to-st.out' --lang st --board arduino-uno-r3` | PASS | 0 | 0,005 | roundtrip OK \| lang=st \| board=arduino-uno-r3 \| pous=2 \| comments=0 \| foreign=0 \| bytes=224 |
| `dendri --root . roundtrip '<tmp>/cases/ladder-to-cpp.out' --lang cpp --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=cpp \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=135 |
| `dendri --root . roundtrip '<tmp>/cases/ladder-to-micropython.out' --lang micropython --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=micropython \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=255 |
| `dendri --root . roundtrip '<tmp>/cases/ladder-to-rust.out' --lang rust --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=rust \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=487 |
| `dendri --root . roundtrip '<tmp>/cases/ladder-to-st.out' --lang st --board plc-1200-open-1214` | PASS | 0 | 0,006 | roundtrip OK \| lang=st \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=221 |
| `dendri --root . roundtrip '<tmp>/cases/micropython-to-cpp.out' --lang cpp --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=cpp \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=109 |
| `dendri --root . roundtrip '<tmp>/cases/micropython-to-ladder.out' --lang ladder --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=ladder \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=248 |
| `dendri --root . roundtrip '<tmp>/cases/micropython-to-rust.out' --lang rust --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=rust \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=264 |
| `dendri --root . roundtrip '<tmp>/cases/micropython-to-sfc.out' --lang sfc --board esp32-devkitc-v4` | PASS | 0 | 0,006 | roundtrip OK \| lang=sfc \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=176 |
| `dendri --root . roundtrip '<tmp>/cases/micropython-to-st.out' --lang st --board esp32-devkitc-v4` | PASS | 0 | 0,006 | roundtrip OK \| lang=st \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=138 |
| `dendri --root . roundtrip '<tmp>/cases/rust-to-cpp.out' --lang cpp --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=cpp \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=109 |
| `dendri --root . roundtrip '<tmp>/cases/rust-to-ladder.out' --lang ladder --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=ladder \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=239 |
| `dendri --root . roundtrip '<tmp>/cases/rust-to-micropython.out' --lang micropython --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=micropython \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=89 |
| `dendri --root . roundtrip '<tmp>/cases/rust-to-sfc.out' --lang sfc --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=sfc \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=170 |
| `dendri --root . roundtrip '<tmp>/cases/rust-to-st.out' --lang st --board esp32-devkitc-v4` | PASS | 0 | 0,005 | roundtrip OK \| lang=st \| board=esp32-devkitc-v4 \| pous=1 \| comments=0 \| foreign=0 \| bytes=139 |
| `dendri --root . roundtrip '<tmp>/cases/sfc-to-cpp.out' --lang cpp --board plc-1200-open-1214` | FAIL | 1 | 0,005 | error[ERR_UNDECLARED_SYMBOL] (board `cli_plc`): undeclared symbol `Idle` |
| `dendri --root . roundtrip '<tmp>/cases/sfc-to-ladder.out' --lang ladder --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=ladder \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=305 |
| `dendri --root . roundtrip '<tmp>/cases/sfc-to-micropython.out' --lang micropython --board plc-1200-open-1214` | PASS | 0 | 0,006 | roundtrip OK \| lang=micropython \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=1706 |
| `dendri --root . roundtrip '<tmp>/cases/sfc-to-rust.out' --lang rust --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=rust \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=1688 |
| `dendri --root . roundtrip '<tmp>/cases/sfc-to-st.out' --lang st --board plc-1200-open-1214` | FAIL | 1 | 0,004 | error[ERR_UNKNOWN_FIELD_ACCESS] (board `cli_plc`): type `BOOL` does not support field access `.X` |
| `dendri --root . roundtrip '<tmp>/cases/st-to-cpp.out' --lang cpp --board plc-1200-open-1214` | PASS | 0 | 0,007 | roundtrip OK \| lang=cpp \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=65 |
| `dendri --root . roundtrip '<tmp>/cases/st-to-ladder.out' --lang ladder --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=ladder \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=172 |
| `dendri --root . roundtrip '<tmp>/cases/st-to-micropython.out' --lang micropython --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=micropython \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=86 |
| `dendri --root . roundtrip '<tmp>/cases/st-to-rust.out' --lang rust --board plc-1200-open-1214` | PASS | 0 | 0,005 | roundtrip OK \| lang=rust \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=258 |
| `dendri --root . roundtrip '<tmp>/cases/st-to-sfc.out' --lang sfc --board plc-1200-open-1214` | PASS | 0 | 0,004 | roundtrip OK \| lang=sfc \| board=plc-1200-open-1214 \| pous=1 \| comments=0 \| foreign=0 \| bytes=101 |

| Ferramenta ou comando | Estado | Resultado ou motivo |
| --- | --- | --- |
| cargo audit, cargo deny check, cargo machete, cargo llvm-cov, cargo nextest run, cargo fuzz e cargo mutants | NOT AVAILABLE | Subcomandos ausentes de cargo --list. Nenhuma instalação efetuada |
| dendri diff-check --suite arduino-cli | SKIPPED | Core oficial e cache isolada não verificados. Não se efetuaram downloads ou instalação |
| Jobs de GitHub Actions, verificação de advisories online e ensaios BYOK remotos | SKIPPED | Auditoria local, sem contato com serviços ou credenciais |
| ngspice, iec2c e binário micropython | NOT AVAILABLE | Oráculos locais e comparador Python host usados onde aplicáveis |
| timeout 10s xvfb-run -a xwininfo -root | BLOCKED | Exit 1 do teste Xvfb na sandbox. Não foi possível fazer bind aos sockets |
| timeout 35s xvfb-run -a -e <tmp>/gui/xvfb.txt bash <tmp>/gui.sh | PASS | Quatro ensaios de GUI autorizados, exit 0. Janelas vistas em 472, 321, 317 e 315 ms. Gravação de conflito confirmada no quarto. Duração total de cada ensaio não instrumentada |
| Backups, tipo de projeto e diffs locais de integridade | PASS | Comparação por SHA-256 e working tree. Backup observado com bytes após a escrita |

### 34.4 Amostras, oráculos e reproduções

| Starter | Saída SPICE a 50 ms observada | SHA-256 abreviado da saída, três corridas |
|---|---|---|
| `uno-button-led.toml` | 1 placa, 0 eventos, 0 ciclos, sem saídas | `d1df55c73885fb2c` |
| `uno-plc-cell.toml` | 2 placas, 7 eventos, D13 true, Qa.0 false | `51b3fbaf8ad55555` |
| `esp32-micropython-blink.toml` | 1 placa, 25 001 eventos, GPIO2 false sem atuação do botão | `ba5c8f3f9e5769e3` |
| `pico-rust-adc-pwm.toml` | 1 placa, 33 334 eventos, GP25 false, GP15 duty 499633700 | `ceb91dfde78333ba` |

Foram repetidos o perfil e seed por omissão para cada template. O resumo impresso contém relógio global, saídas de placa e contagem de trace. Igualdade do resumo não implica igualdade de todos os estados internos. O benchmark SPICE teve erros relativos 0% nos casos divisor, shunt, díodo e AC a seis casas, 0,002993% no RC e 0,006591% no RL.

**Casos reproduzíveis essenciais**

- **Dados concorrentes.** Fazer cópia de `assets/templates/uno-plc-cell.toml`, abrir a cópia e, a partir de outro editor, mudar o nome para `Audit External Edit`. Esperar que Files mostre `External change detected`. Acionar File → Save sem escolher `Keep mine`. O nome em disco regressou a `Uno + Open PLC Cell`. O caso usou o item Save do menu, verificado por captura. A primeira tentativa por atalho e uma seleção incorreta de menu não executaram essa ação.
- **Semântica com sinal.** C++ `int32_t divide(int32_t n, int32_t d) { return n / d; }` e `int32_t remainder(int32_t n, int32_t d) { return n % d; }`, com `#include <Arduino.h>` e `setup/loop` vazios. Traduzir para MicroPython em ESP32 e executar as duas funções com (-3, 2). Usar g++ como oráculo com `<cstdint>` para funções sem hardware.
- **SFC.** Um `SFC_CHART Simple` com `INITIAL_STEP Idle`, `STEP Lit` e ação `N: lit;`, `lit : BOOL := FALSE;` em `VAR_GLOBAL`, e `TRANSITION Rise FROM Idle TO Lit := Idle.T >= T#10ms;`. Guardar com os terminadores `END_STEP`, `END_TRANSITION` e `END_SFC_CHART`. Traduzir para C++ e ST com perfil `plc-1200-open-1214`, tentar `roundtrip` na saída e `g++ -std=c++17 -x c++ -fsyntax-only` na saída C++.
- **Pulso e checkpoint.** Implementar um backend de ensaio com `next_electrical_event_us` a devolver o primeiro de [100, 110] superior ao último tempo de solve. A saída digital é alta só em [100, 110). Aplicar a `uno-plc-cell.toml` sem timeline adicional. Os solves ocorreram em [0, 0, 0, 1000] e [0, 0, 0, 100, 110], respetivamente. A variável `btn_presses` foi 0 e 1.
- **MNA inválido.** Ligar a massa comum a duas fontes ideais de 1 V e 2 V e interligar positivos. Combinar `Circuit::solve_dc_op` com `SpiceCircuitBackend::new` e `SimKernel::with_backend`, avançando até 500 µs. O fault da ilha foi `ConvergenceFailure`. O kernel não publicou erro na snapshot.
- **WM.** Em `fuzz_operation_sequence`, usar a sequência reduzida `[67, 0, 0, 18, 0, 1, 0, 1, 0, 43, 0, 23, 0, 0, 0, 7, 161, 137]`. O resultado foi quatro ações aplicadas, quatro recusadas e `violations: [Focus]`, com o último `Shell` auditável. O shrink original da suite foi [67, 12, 0, 0, 18, 0, 1, 0, 1, 0, 43, 0, 23, 0, 0, 0, 7, 161, 137]. O ID de seed proptest do log foi `f8a5056b331b854d7aa8d0d35f21392d0815e6b4ec8eafdd18ee8c0d9a6a2944`.

### 34.5 Checklist e limites por frente

| Frente | Estado de cobertura |
|---|---|
| 27 crates, manifestos, contratos, workflows, ativos, exemplos e fuzz | Inventariados. Percursos primários revistos em todas as camadas. Auditoria manual por risco |
| CLI e seis linguagens | Rota normal, matriz e comparadores executados. OOP recente verificado pelas fixtures da suite, sem exaustão combinatória |
| Hardware e simulação | Oráculos locais, edge cases e repetições. Sem hardware externo ou certificação |
| Desktop e ficheiros | Ensaios nativos isolados, suite kittest e percurso de conflito. Interação de todos os widgets, diálogos, DnD, DPI, temas e acessibilidade assistiva sem verificação completa |
| Segurança e dependências | Inventário, revisão defensiva de fronteiras e gates de ativos. Advisories atuais, auditoria de licenças de distribuição e resistência a inputs extremos em aberto |
| Perf e escala | MNA e janela medidos. Latência por frame, RAM, CPU prolongado, pressão de filas e benchmarks em crescimento para outros subsistemas em aberto |
| Build, CI e fuzz | Execução local do toolchain fixado, incluindo teste vermelho, e build dos 12 alvos. Mutação, fuzz em execução e jobs hospedados não foram executados |
| Riscos de disco e concorrência | Conflito real confirmado. Interrupção física, contenção cross-platform e compatibilidade de volumes em aberto |

O diretório temporário `/tmp/dendriforge-audit.OfGIDQpr` contém logs, scripts, capturas e fixtures desta execução enquanto existir. As tabelas, comandos e resultados necessários à revalidação factual estão neste relatório.


## 35. Regressão do script de sensores ultrassónicos

O script fornecido foi incorporado sem alterações na suíte de contratos. O teste
importa MicroPython, grava e reabre ASL 0.0.1, gera e reimporta cada destino e
compara distâncias filtradas, LEDs, PWM e mensagens série na VM com o perfil
Raspberry Pi Pico. O teste também passa pela ASL produzida ao reimportar o C++
gerado e regressa a MicroPython. [Script](../crates/dendri-sync/tests/fixtures/ultrasonic_indicators.py)
· [Teste de regressão](../crates/dendri-sync/tests/cross_language_contracts.rs#L5782)

A medição com LLVM 23.1.5 usou os testes de expressões ASL, dos seis frontends
e de sincronização. Os números medem linhas executáveis em cada ficheiro
de lexer. O objetivo de cobrir toda a gramática lexical continua em aberto.

| Lexer | Linhas exercitadas | Cobertura de linhas |
|---|---:|---:|
| ASL | 265 / 361 | 73,4% |
| C++ | 393 / 666 | 59,0% |
| Structured Text | 499 / 780 | 64,0% |
| Ladder | 445 / 565 | 78,8% |
| GRAFCET | 317 / 362 | 87,6% |
| MicroPython | 443 / 607 | 73,0% |
| Rust | 288 / 416 | 69,2% |
