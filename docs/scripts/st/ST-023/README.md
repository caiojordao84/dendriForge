# ST-023 — Consola industrial RS-232

O identificador de placa é `rs232_console`. Este caso recebe um octeto por varrimento através de `RxByteValid` e `RxByte`. A linha tem 32 posições de `BYTE`; a resposta usa `TxBuf : ARRAY[0..63] OF BYTE` e `TxLen`. O traço serializa os bytes em `TxHex` hexadecimal maiúsculo, ou `-` quando não há transmissão. A representação binária conserva `00`, `FF` e `80` sem conversão de texto.

`CR`, `LF` e `CRLF` terminam linhas; `CRLF` produz apenas uma resposta mesmo entre varrimentos. `Backspace` e `DEL` apagam um octeto enquanto não existir excesso. Após o 33.º octeto, a linha é descartada até ao terminador e responde `ERR:OVERFLOW`. A consola aceita `HELP`, `RAW`, `UTF8`, `ESC`, `ENC`, `BIN`, `INFO`, `SET <0..5000>` e `CLR`, além da linha vazia. `SET` inválido preserva `VoltageMv`, ativa `ErrCode=3` e responde `ERR:ARG`. Comando desconhecido usa `ErrCode=1`. `StatusLed` permanece ligado e `ErrLed` reflete qualquer erro.

Os payloads partilhados seguem os bytes dos casos [CPP-023](../../cpp/CPP-023/README.md) e [MPY-023](../../micropython/MPY-023/README.md), incluindo `RAW` com barras literais, `UTF8` com `café 25°C 10Ω`, e `BIN` com `AA 00 FF 80 00 55`. O banner `HELP` é abreviado para caber numa transmissão de 64 bytes. O [traço](trace.csv) cobre terminadores, comandos, edição, limite, excesso, NUL recebido, bytes não UTF-8 e recuperação.

As vistas editáveis são [ST](st/rs232-console.st), [LD](ld/rs232-console.ladder), [FBD](fbd/rs232-console.xml), [SFC](sfc/rs232-console.sfc), [CFC](cfc/rs232-console.drawio) e [GRAFCET](grafcet/rs232-console.drawio). O [XML PLCopen LD](ld/rs232-console.xml) valida contra TC6. A [sonda de escapes](st/probe_string_escapes.st) regista a fronteira lexical isolada.

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_023.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```
