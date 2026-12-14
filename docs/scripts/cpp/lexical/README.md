# Controlos lexicais isolados (C++17 / N4659)

Sondas válidas que completam o denominador lexical de **C++17** sem adicionar código morto aos exemplos de engenharia `CPP-001`–`CPP-027`.

| Ficheiro | Cobertura principal |
|---|---|
| [lex-01-file-whitespace.cpp](lex-01-file-whitespace.cpp) | BOM UTF-8 (`EF BB BF`), CRLF (`\r\n`), `\v`, `\f`, *line splice* dentro de `//` e EOF sem quebra de linha |
| [lex-02-keywords-contextual.cpp](lex-02-keywords-contextual.cpp) | Restantes palavras-chave utilizáveis (`asm`, `try`/`catch`/`throw`, `const_cast`, `decltype`, `new`/`delete`, `dynamic_cast`, `friend`, `goto`, `mutable`, `noexcept`, `short`, `signed`, `thread_local`, `typedef`, `typeid`) e `final`/`override` como identificadores ordinários |
| [lex-03-digraphs-alt-ops.cpp](lex-03-digraphs-alt-ops.cpp) | Todos os 6 dígrafos (`<%`, `%>`, `<:`, `:>`, `%:`, `%:%:`), todos os 11 operadores alfabéticos (`bitand`, `bitor`, `xor`, `compl`, `and_eq`, `or_eq`, `xor_eq`, …), excepção lexical `<::`, `.*` e `->*` |
| [lex-04-preprocessor-line.cpp](lex-04-preprocessor-line.cpp) | `#line`, `#include MACRO` computado e condicionais aninhados |
| [lex-05-numeric-literals.cpp](lex-05-numeric-literals.cpp) | Sufixos `lu`/`LU`/`llu`/`LLU`, ponto flutuante `.5f`/`1.f`, hex-float (`0x1.fp+2f`) e separadores `'` em expoentes/decimais |
| [lex-06-char-string-udl.cpp](lex-06-char-string-udl.cpp) | String `L"..."`, literal multi-carácter `'AB'`, UDL *raw* (`const char*`) e *template* (`template <char...>`) |

Executar na raiz do repositório:

```sh
python3 docs/scripts/cpp/oracles/run_lexical.py
```
