# ST-022 — Inferência TinyML quantizada

Este caso implementa a rede exata `8 → 6 ReLU → 4` do CPP-022 e MPY-022. Os pesos `W1[6][8]`, `B1[6]`, `W2[4][6]` e `B2[4]` são copiados sem alterações. A acumulação usa `DINT`, sem vírgula flutuante. Ambas as camadas dividem por `2^7` com arredondamento simétrico de metades para longe de zero. A primeira camada satura em `[0,127]` e a segunda em `[-128,127]`.

O identificador de placa é `tinyml_inference`. `Feature0..Feature7` e `InferenceEnable` são as entradas da inferência. O resultado fornece `Logit0..Logit3`, `PredClass`, `ClassBit0`, `ClassBit1`, `AlertLed` e `InferenceCount`. Um varrimento desativado conserva a última classificação. O desempate entre logits usa `>` estrito e escolhe o menor índice. `RoundProbeInput`/`RoundProbeResult` e `ProbeLogit0..3`/`ProbeClass` tornam observáveis os limites aritméticos e o desempate.

O [traço](trace.csv) inclui os quatro vetores dourados, entradas extremas, os limites `63/64` e `-63/-64`, empates e retenção. As seis vistas editáveis são [ST](st/tinyml-inference.st), [LD](ld/tinyml-inference.ladder), [FBD](fbd/tinyml-inference.xml), [SFC](sfc/tinyml-inference.sfc), [CFC](cfc/tinyml-inference.drawio) e [GRAFCET](grafcet/tinyml-inference.drawio). O [XML PLCopen LD](ld/tinyml-inference.xml) valida contra TC6. A [sonda SINT](st/probe_sint_tables.st) isola a inicialização constante que o frontend não aceita no núcleo portátil.

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_022.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```
