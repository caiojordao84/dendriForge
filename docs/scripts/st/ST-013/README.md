# ST-013 · Agendador sazonal de rega de estufa

Controlador cíclico para quatro zonas de uma estufa. As zonas 0 e 1 são interiores;
as zonas 2 e 3 são exteriores. O relógio de entrada representa a hora civil local,
sem conversão de fuso ou horário de verão. A execução exige data válida e sensores
de segurança operacionais.

## Contrato de processo

| Meses | Início | Duração por zona | Fim |
|---|---:|---:|---:|
| Dezembro, janeiro, fevereiro | 12:00 | 10 min | 12:40 |
| Março, abril, maio | 06:30 | 20 min | 07:50 |
| Junho, julho, agosto | 23:40 | 15 min | 00:40 do dia seguinte |
| Setembro, outubro, novembro | 07:00 | 15 min | 08:00 |

`Year`, `Month`, `Day`, `Hour` e `Minute` são `DINT`. As entradas de proteção
são `EmergencyOk` (contacto normalmente fechado), `TankEmpty`, `TempTenths`,
`RainDetected`, `CancelCmd` e `MaintZ0..MaintZ3`. `WindowKey` identifica a data de
início no formato `AAAAMMDD`; `ActiveSlot` identifica o intervalo agendado, e
`ActiveZone` a válvula realmente autorizada (`-1` quando nenhuma). O estado
`CancelWindowKey` é global e conserva o cancelamento durante toda a janela,
inclusive após a meia-noite. A data anterior é calculada com a duração correta
de fevereiro em anos bissextos e conserva o perfil de verão em 31 de agosto
para 1 de setembro.

A prioridade é P1 falha crítica, P2 cancelamento da janela, P3a geada abaixo
de 2,0 °C, P3b chuva nas zonas exteriores e P4 manutenção da zona. P1 acende
`AlarmLight` e apaga `BlockedLight`; P2 e P3 acendem `BlockedLight` sem ligar
bomba ou válvula na zona bloqueada. A chuva permite continuar a rega interior.
Em todos os varrimentos, no máximo uma `Valve0..Valve3` abre, e `PumpOn` só liga
com uma válvula aberta. A lógica da seleção usa `FOR`, `WHILE`, `REPEAT`,
`EXIT`, `CONTINUE` e `CASE` no núcleo ST executável.

## Vistas e verificação

| Vista | Artefacto |
|---|---|
| ST | [Declarações e funções](st/greenhouse-sched.decl.st.inc), [corpo](st/greenhouse-sched.body.st.inc), [fonte composta](st/greenhouse-sched.st) |
| LD | [Rede estrutural](ld/greenhouse-sched.ladder) |
| FBD | [PLCopen TC6](fbd/greenhouse-sched.xml) |
| SFC | [Carta de operação](sfc/greenhouse-sched.sfc) |
| CFC | [Diagrama editável](cfc/greenhouse-sched.drawio) |
| GRAFCET | [Especificação editável](grafcet/greenhouse-sched.drawio) |
| Sonda | [Tipos DATE, TOD e DT](st/probe_date_tod_dt.st) |

O [traço](trace.csv) contém 43 varrimentos em oito cenários: progressão das
quatro zonas, limites da janela, travessia da meia-noite, mudança de agosto
para setembro, fevereiro bissexto, manutenção, chuva, geada, cancelamento
retido e prioridades combinadas. O calendário e as prioridades mantêm a
continuidade funcional de CPP-013 e MPY-013. O GRAFCET avalia até à situação
estável; o SFC nativo evolui uma vez por varrimento.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_013.py --compose --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_013.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```

A sonda de data compila em RuSTy 1.0.8. O roundtrip DendriForge devolve o
diagnóstico conhecido para prefixos `D#`, `TOD#` e `DT#`; esses tipos não
fazem parte do núcleo executável.
