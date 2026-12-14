# Controlos negativos lexicais (C++17 / N4659)

Casos inválidos intencionais cuja rejeição pelo compilador (`g++ -std=c++17 -pedantic-errors -fsyntax-only`) e pelo lexer/parser do dendriForge é esperada.

| Ficheiro | Erro lexical / pré-processador sob teste |
|---|---|
| [neg-01-unterminated-comment.cpp](neg-01-unterminated-comment.cpp) | Comentário `/*` sem fecho |
| [neg-02-invalid-int-separator.cpp](neg-02-invalid-int-separator.cpp) | Separador `'` à direita (`1'`) e adjacente (`1''0`) |
| [neg-03-invalid-radix-digit.cpp](neg-03-invalid-radix-digit.cpp) | Dígito fora da base em binário (`0b102`) e octal (`08`) |
| [neg-04-invalid-float-exponent.cpp](neg-04-invalid-float-exponent.cpp) | Expoente incompleto decimal (`1e`) e binário (`0x1.p`) |
| [neg-05-invalid-raw-delimiter.cpp](neg-05-invalid-raw-delimiter.cpp) | Delimitador *raw* com 17 caracteres (`> 16`) e string sem fecho |
| [neg-06-invalid-preprocessor.cpp](neg-06-invalid-preprocessor.cpp) | Diretiva após código na mesma linha e `#if` sem `#endif` |
| [neg-07-reserved-unused-keywords.cpp](neg-07-reserved-unused-keywords.cpp) | Uso de palavras reservadas em C++17 (`register`, `export`) como identificadores |
| [neg-08-stray-characters.cpp](neg-08-stray-characters.cpp) | Caracteres avulsos reservados para diagnóstico (`@`, `` ` ``) |

Executar na raiz do repositório:

```sh
python3 docs/scripts/cpp/oracles/run_lexical.py
```
