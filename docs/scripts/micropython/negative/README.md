# Controlos negativos lexicais (MicroPython / Python 3)

Casos rejeitados por CPython 3.14. O `mpy-cross` 1.29.0 aceita `neg-05`
e rejeita os outros onze. A segunda sonda produz `TabError`
em CPython e `IndentationError` em MicroPython.

| Ficheiro | Erro sob teste |
|---|---|
| [neg-01-inconsistent-dedent.py](neg-01-inconsistent-dedent.py) | `IndentationError`: *dedent* que não coincide com nenhum nível anterior |
| [neg-02-mixed-tabs-spaces.py](neg-02-mixed-tabs-spaces.py) | `TabError`: mistura de tabulações e espaços no mesmo bloco |
| [neg-03-invalid-line-continuation.py](neg-03-invalid-line-continuation.py) | `SyntaxError`: espaço em branco após `\` antes da quebra de linha |
| [neg-04-leading-zero-int.py](neg-04-leading-zero-int.py) | CPython e MicroPython 1.29.0 rejeitam `007` |
| [neg-05-invalid-int-separators.py](neg-05-invalid-int-separators.py) | CPython rejeita `1_`, `1__0` e `0x__1`. MicroPython 1.29.0 aceita estas formas |
| [neg-06-invalid-radix-digits.py](neg-06-invalid-radix-digits.py) | `SyntaxError`: dígitos fora da base em binário (`0b102`) e octal (`0o89`) |
| [neg-07-invalid-float-literals.py](neg-07-invalid-float-literals.py) | `SyntaxError`: expoente incompleto (`1e`) e `_` adjacente ao ponto (`1_.0`) |
| [neg-08-unterminated-string-raw-bs.py](neg-08-unterminated-string-raw-bs.py) | `SyntaxError`: *raw string* terminada em barra invertida simples (`r"\"`) e string aberta |
| [neg-09-invalid-string-escapes.py](neg-09-invalid-string-escapes.py) | `SyntaxError`: escapes `\x1` e `\u123` truncados |
| [neg-10-invalid-fstring.py](neg-10-invalid-fstring.py) | `SyntaxError`: campo vazio `f"{}"` e chaveta aberta `f"{1"` em *f-string* |
| [neg-11-reserved-keyword-ident.py](neg-11-reserved-keyword-ident.py) | `SyntaxError`: tentativa de usar palavras reservadas (`class`, `async`) como identificadores |
| [neg-12-stray-characters.py](neg-12-stray-characters.py) | `SyntaxError`: caracteres avulsos fora de tokens válidos (`$`, `` ` ``, `?`) |

Executar na raiz do repositório:

```sh
python3 docs/scripts/micropython/oracles/run_lexical.py
```
