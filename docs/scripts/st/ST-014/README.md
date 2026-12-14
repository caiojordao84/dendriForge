# ST-014 · Linha industrial de enchimento e acabamento

Sequenciador de uma linha de quatro postos para garrafas: enchimento, colocação
de tampa, etiquetagem e ejeção. O estado `DINT` é `0=IDLE`, `1=FILLING`,
`2=CAPPING`, `3=LABELING`, `4=EJECTING` e `5=FAULT`. Cada avanço exige a
confirmação do sensor do posto correspondente. `BottleCount` só incrementa
após a confirmação de ejeção de uma garrafa completa.

## Contrato cíclico

As entradas são `StartCmd`, `StopCmd`, `EmergencyOk` (contacto normalmente
fechado), `FaultReset`, `BottlePresent`, `FillDone`, `CapDone`, `LabelDone`,
`EjectDone`, `Now : TIME` e `StageTimeout : TIME`. `StopCmd=FALSE` aborta o
ciclo e mantém o tapete parado; uma emergência entra em `FAULT` imediatamente.
O limite de cada posto é avaliado por `Now - StageStart >= StageTimeout` antes
da confirmação, gerando `FaultCode=2`. A emergência tem `FaultCode=1` e
precedência sobre reposição e timeout. `AlarmLight` e `Buzzer` permanecem
ativos até `EmergencyOk` e `FaultReset` permitirem a recuperação. No máximo
um de `FillValve`, `CapperCmd`, `LabelerCmd` e `EjectorCmd` atua por varrimento;
em `IDLE` e `FAULT` todos ficam desligados. `ConveyorRun` alimenta a linha em
`IDLE` e `EJECTING`, condicionado por paragem e emergência.

A HMI conserva a continuidade da animação de quadros 5×5 de CPP-014 e MPY-014,
agora associada aos seis estados industriais. `FrameRow` contém as 60 linhas
dos dois quadros de cada estado. `HmiFrameIdx` alterna entre `0` e `1` quando
decorrem 500 ms desde `PhaseStart`, e volta a `0` em cada mudança de posto.
`HmiRow0..HmiRow4` são máscaras `BYTE` de cinco bits; `HmiStateCode` replica
o estado publicado.

## Vistas e verificação

| Vista | Artefacto |
|---|---|
| ST | [Declarações e funções](st/bottling-line.decl.st.inc), [corpo](st/bottling-line.body.st.inc), [fonte composta](st/bottling-line.st) |
| LD | [Rede estrutural](ld/bottling-line.ladder) e [PLCopen TC6 LD](ld/bottling-line.xml) |
| FBD | [PLCopen TC6](fbd/bottling-line.xml) |
| SFC | [Carta de seis etapas](sfc/bottling-line.sfc) |
| CFC | [Diagrama editável](cfc/bottling-line.drawio) |
| GRAFCET | [Especificação editável](grafcet/bottling-line.drawio) |
| Sondas | [Enumeração](st/probe_enum_stage.st) e [SFC textual IEC](st/probe_iec_textual_sfc.txt) |

O [traço](trace.csv) contém 60 varrimentos em oito cenários: ciclo completo,
animação da HMI, espera por confirmação, timeout nos quatro postos, reposição,
paragem e emergência durante o ciclo. O GRAFCET avalia até à situação estável;
o SFC nativo evolui uma vez por varrimento.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_014.py --compose --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_014.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```

A sonda de enumeração passa no roundtrip e no RuSTy 1.0.8. A sonda SFC
textual fixa a fronteira atual dos dois parsers num ficheiro `.sfc`
temporário; a carta executável usa a sintaxe nativa `SFC_CHART`.
