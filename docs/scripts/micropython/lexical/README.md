# Controlos lexicais isolados (MicroPython / Python 3)

Sondas de palavras-chave, operadores, indentação, codificação e fronteiras
de strings, independentes dos casos funcionais. Todos os ficheiros desta
pasta compilam em CPython 3.14. A compilação com `mpy-cross` 1.29.0 aceita
`lex-01`, `lex-02`, `lex-04`, `lex-06` e `lex-08`. A tabela assinala a primeira
rejeição nos outros ficheiros.

| Ficheiro | Cobertura principal |
|---|---|
| [lex-01-file-indent-eol.py](lex-01-file-indent-eol.py) | BOM UTF-8 (`EF BB BF`), `# -*- coding: utf-8 -*-`, CRLF (`\r\n`), `\f` (`0x0C`), continuação implícita vs `\`, comentários `#` verbatim e EOF sem quebra de linha com múltiplos `DEDENT`s |
| [lex-02-keywords-identifiers.py](lex-02-keywords-identifiers.py) | Todas as 35 palavras reservadas (`False`..`yield`), nomes contextuais (`match`, `case`, `type`, `_`), identificadores UTF-8 e convenções `_priv`/`__mangled`/`__dunder__` |
| [lex-03-operators-delimiters.py](lex-03-operators-delimiters.py) | Operadores, comparações encadeadas e unpacking. Em MicroPython 1.29.0, a primeira rejeição ocorre em `{**kw}` |
| [lex-04-numeric-literals.py](lex-04-numeric-literals.py) | Inteiros em 4 bases (`0b`/`0B`, `0o`/`0O`, `0x`/`0X`, decimal), `_`, inteiro `> 2^128`, divisão inteira negativa (`COMP-001`), floats (`.5`, `1.`, `e`/`E`) e complexos (`1j`, `2.5J`) |
| [lex-05-strings-bytes-fstrings.py](lex-05-strings-bytes-fstrings.py) | Aspas, prefixos, escapes, concatenação e *f-strings*. Em MicroPython 1.29.0, a primeira rejeição ocorre no prefixo raw maiúsculo `R` |
| [lex-06-annotations-oop-idioms.py](lex-06-annotations-oop-idioms.py) | Anotações PEP-484 (`Final`, `list[int]`, `"int16"`, `-> None`), `@dataclass`, `IntEnum`, `Protocol` (`...`) e `super()` |
| [lex-07-dialect-boundaries.py](lex-07-dialect-boundaries.py) | Escapes Unicode por nome e conversões de *f-string*. Em MicroPython 1.29.0, a primeira rejeição ocorre em `\N{...}` |
| [lex-08-template-strings.py](lex-08-template-strings.py) | Prefixos `t`, `tr` e `rt`, valores interpolados e preservação do texto raw. A execução requer um port compilado com suporte a *template strings* |

Executar na raiz do repositório:

```sh
python3 docs/scripts/micropython/oracles/run_lexical.py
```
