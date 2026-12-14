#!/usr/bin/env python3
"""Verify ST-014 bottling line and its HMI animation against trace.csv."""

import argparse
import csv
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from run_013 import build_diagrams, native_functions
from st_common import (ROOT, add_common_args, compile_native, compose_or_verify,
                       execute_grafcet, execute_network, read_cfc, read_fbd,
                       read_grafcet, roundtrip, run, trace_scenarios, translate,
                       validate_diagrams)

CASE = ROOT / 'docs/scripts/st/ST-014'
STEM = 'bottling-line'
INPUTS = ('StartCmd', 'StopCmd', 'EmergencyOk', 'FaultReset', 'BottlePresent',
          'FillDone', 'CapDone', 'LabelDone', 'EjectDone', 'Now', 'StageTimeout')
OUTPUTS = ('Stage', 'BottleCount', 'FaultCode', 'AlarmLight', 'Buzzer', 'ConveyorRun',
           'FillValve', 'CapperCmd', 'LabelerCmd', 'EjectorCmd', 'HmiStateCode',
           'HmiFrameIdx', 'HmiRow0', 'HmiRow1', 'HmiRow2', 'HmiRow3', 'HmiRow4')
BOOLS = set(INPUTS[:9]) | set(OUTPUTS[3:10])
TIMES = {'Now', 'StageTimeout', 'StageStart', 'PhaseStart'}
BYTES = set(OUTPUTS[-5:])
TYPES = {name: ('BOOL' if name in BOOLS else 'TIME' if name in TIMES else
                'BYTE' if name in BYTES else 'DINT') for name in set(INPUTS) | set(OUTPUTS) | TIMES}
FRAMES = [
    [[0, 10, 0, 10, 0], [0, 0, 0, 0, 0]],
    [[4, 14, 14, 14, 31], [4, 14, 14, 31, 31]],
    [[14, 31, 14, 14, 14], [31, 31, 14, 14, 14]],
    [[14, 17, 21, 17, 14], [14, 17, 23, 17, 14]],
    [[4, 14, 31, 4, 4], [4, 14, 31, 8, 16]],
    [[17, 10, 4, 10, 17], [31, 31, 31, 31, 31]],
]


def decode(value):
    if value.upper() in ('TRUE', 'FALSE'):
        return value.upper() == 'TRUE'
    if value.startswith('T#'):
        import re
        magnitude, unit = re.fullmatch(r'T#(-?\d+)(us|ms|s)', value).groups()
        return int(magnitude) * {'us': 1000, 'ms': 1000000, 's': 1000000000}[unit]
    return int(value.removeprefix('DINT#').removeprefix('BYTE#'))


def reference_scan(state, sample):
    old = state.get('Stage', 0)
    now = sample['Now']
    started = state.get('StageStart', 0)
    timeout = sample['StageTimeout']
    new = old
    fault = state.get('FaultCode', 0)
    if not sample['EmergencyOk']:
        new, fault = 5, 1
    elif old == 5:
        if sample['FaultReset']:
            new, fault = 0, 0
    elif not sample['StopCmd']:
        new = 0
    elif 1 <= old <= 4 and now - started >= timeout:
        new, fault = 5, 2
    elif old == 0 and sample['StartCmd'] and sample['BottlePresent']:
        new = 1
    elif old == 1 and sample['FillDone']:
        new = 2
    elif old == 2 and sample['CapDone']:
        new = 3
    elif old == 3 and sample['LabelDone']:
        new = 4
    elif old == 4 and sample['EjectDone']:
        new = 0
    count = state.get('BottleCount', 0)
    if old == 4 and new == 0 and sample['EjectDone'] and sample['StopCmd'] and sample['EmergencyOk']:
        count += 1
    phase = state.get('PhaseStart', 0)
    frame = state.get('HmiFrameIdx', 0)
    if new != old:
        started, phase, frame = now, now, 0
    elif now - phase >= 500:
        phase, frame = now, 1 - frame
    state.update(Stage=new, BottleCount=count, FaultCode=fault, StageStart=started,
                 PhaseStart=phase, HmiFrameIdx=frame, HmiStateCode=new,
                 AlarmLight=new == 5, Buzzer=new == 5,
                 ConveyorRun=sample['StopCmd'] and sample['EmergencyOk'] and new in (0, 4),
                 FillValve=new == 1, CapperCmd=new == 2,
                 LabelerCmd=new == 3, EjectorCmd=new == 4)
    state.update({f'HmiRow{i}': row for i, row in enumerate(FRAMES[new][frame])})
    return state


def scenarios_data():
    base = dict(StartCmd=False, StopCmd=True, EmergencyOk=True, FaultReset=False,
                BottlePresent=False, FillDone=False, CapDone=False, LabelDone=False,
                EjectDone=False, Now=0, StageTimeout=3000)
    cases = {
        'normal_cycle': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                         (500, {'BottlePresent': True}), (600, {}), (1100, {'FillDone': True}),
                         (1600, {}), (1700, {'CapDone': True}), (2200, {}),
                         (2300, {'LabelDone': True}), (2800, {}), (2900, {'EjectDone': True}),
                         (3400, {})],
        'sensor_hold': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                        (599, {}), (600, {}), (1099, {}), (1100, {}),
                        (3098, {}), (3099, {'FillDone': True}), (3100, {})],
        'fill_timeout_reset': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                               (3099, {}), (3100, {'FillDone': True}), (3600, {}),
                               (3700, {'FaultReset': True}), (3800, {}),
                               (3900, {'StartCmd': True, 'BottlePresent': True})],
        'cap_timeout': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                        (200, {'FillDone': True}), (3199, {}), (3200, {'CapDone': True})],
        'label_timeout': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                          (200, {'FillDone': True}), (300, {'CapDone': True}),
                          (3300, {'LabelDone': True})],
        'eject_timeout': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                          (200, {'FillDone': True}), (300, {'CapDone': True}),
                          (400, {'LabelDone': True}), (3400, {'EjectDone': True})],
        'stop_abort': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                       (200, {'FillDone': True}), (300, {'StopCmd': False, 'CapDone': True}),
                       (400, {}), (500, {'StartCmd': True, 'BottlePresent': True})],
        'emergency_abort': [(0, {}), (100, {'StartCmd': True, 'BottlePresent': True}),
                            (200, {'FillDone': True}), (300, {'CapDone': True}),
                            (400, {'EmergencyOk': False, 'LabelDone': True}),
                            (500, {'EmergencyOk': False, 'FaultReset': True}),
                            (600, {}), (700, {'FaultReset': True}), (800, {})],
    }
    for name, events in cases.items():
        state = {}
        for now, changes in events:
            sample = base | {'Now': now} | changes
            yield name, sample, reference_scan(state, sample).copy()


def write_trace(path):
    columns = ['scenario', *INPUTS, *OUTPUTS]
    with path.open('w', newline='', encoding='utf-8') as file:
        writer = csv.DictWriter(file, columns)
        writer.writeheader()
        for name, sample, result in scenarios_data():
            writer.writerow({'scenario': name, **{key: int(value) for key, value in sample.items()},
                             **{key: int(result[key]) for key in OUTPUTS}})


def graph_spec():
    graph = [
        ('next', 'NextStage', ('Stage', 'StartCmd', 'StopCmd', 'EmergencyOk', 'FaultReset',
                               'BottlePresent', 'FillDone', 'CapDone', 'LabelDone', 'EjectDone',
                               'Now', 'StageStart', 'StageTimeout')),
        ('fault', 'NextFaultCode', ('Stage', '@next', 'EmergencyOk', 'FaultCode')),
        ('count', 'NextBottleCount', ('Stage', '@next', 'EjectDone', 'StopCmd', 'EmergencyOk', 'BottleCount')),
        ('started', 'NextStageStart', ('Stage', '@next', 'Now', 'StageStart')),
        ('frame', 'NextFrameIndex', ('Stage', '@next', 'HmiFrameIdx', 'Now', 'PhaseStart')),
        ('phase', 'NextPhaseStart', ('Stage', '@next', 'Now', 'PhaseStart')),
        ('alarm', 'StationCommand', ('@next', '5')),
        ('belt', 'BeltCommand', ('@next', 'StopCmd', 'EmergencyOk')),
        *[(f'station{i}', 'StationCommand', ('@next', str(i))) for i in range(1, 5)],
        *[(f'row{i}', 'FrameRow', ('@next', '@frame', str(i))) for i in range(5)],
    ]
    sinks = {'Stage': 'next', 'BottleCount': 'count', 'FaultCode': 'fault',
             'StageStart': 'started', 'PhaseStart': 'phase', 'HmiFrameIdx': 'frame',
             'AlarmLight': 'alarm', 'Buzzer': 'alarm', 'ConveyorRun': 'belt',
             'FillValve': 'station1', 'CapperCmd': 'station2',
             'LabelerCmd': 'station3', 'EjectorCmd': 'station4', 'HmiStateCode': 'next',
             **{f'HmiRow{i}': f'row{i}' for i in range(5)}}
    sources = {key: ('TRUE' if key in ('StopCmd', 'EmergencyOk') else
                     'FALSE' if TYPES[key] == 'BOOL' else
                     'T#3000ms' if key == 'StageTimeout' else
                     'T#0ms' if TYPES[key] == 'TIME' else '0')
               for key in set(INPUTS) | {'Stage', 'BottleCount', 'FaultCode', 'StageStart',
                                          'PhaseStart', 'HmiFrameIdx'}}
    sources.update({str(i): str(i) for i in range(6)})
    return graph, sinks, sources


def read_inputs(row):
    return {name: (row[name] == '1' if name in BOOLS else
                   int(row[name]) * 1000000 if name in ('Now', 'StageTimeout') else
                   int(row[name])) for name in INPUTS}


def expect(label, row, outputs):
    got = tuple(int(x) for x in outputs)
    wanted = tuple(int(row[name]) for name in OUTPUTS)
    if got != wanted:
        raise ValueError(f'{label}: {row["scenario"]}/{row["Now"]}: expected {wanted}, got {got}')
    if sum(got[6:10]) > 1 or (got[0] in (0, 5) and any(got[6:10])):
        raise ValueError(f'{label}: actuator exclusion failed')
    if got[0] == 5 and (not got[3] or not got[4] or got[5]):
        raise ValueError(f'{label}: fault indication or conveyor interlock failed')


DRIVER = r'''
#include <stdint.h>
#include <stdio.h>
extern uint8_t StartCmd,StopCmd,EmergencyOk,FaultReset,BottlePresent,FillDone,CapDone,LabelDone,EjectDone;
extern int64_t Now,StageTimeout;
extern int32_t Stage,BottleCount,FaultCode,HmiStateCode,HmiFrameIdx;
extern uint8_t AlarmLight,Buzzer,ConveyorRun,FillValve,CapperCmd,LabelerCmd,EjectorCmd;
extern uint8_t HmiRow0,HmiRow1,HmiRow2,HmiRow3,HmiRow4;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);
int main(void) {
 int start,stop,em,reset,bottle,fill,cap,label,eject,now,limit;
 while (scanf("%d %d %d %d %d %d %d %d %d %d %d",&start,&stop,&em,&reset,&bottle,
 &fill,&cap,&label,&eject,&now,&limit)==11) {
 StartCmd=start;StopCmd=stop;EmergencyOk=em;FaultReset=reset;BottlePresent=bottle;
 FillDone=fill;CapDone=cap;LabelDone=label;EjectDone=eject;
 Now=(int64_t)now*1000000LL;StageTimeout=(int64_t)limit*1000000LL;
 OB_MAIN(OB_MAIN_instance);
 printf("%d,%d,%d,%u,%u,%u,%u,%u,%u,%u,%d,%d,%u,%u,%u,%u,%u\n",
 Stage,BottleCount,FaultCode,AlarmLight,Buzzer,ConveyorRun,FillValve,CapperCmd,LabelerCmd,EjectorCmd,
 HmiStateCode,HmiFrameIdx,HmiRow0,HmiRow1,HmiRow2,HmiRow3,HmiRow4);
 }
 return 0;
}
'''


def native_check(args, path, directory, scenarios, label):
    program = compile_native(args.plc, args.cc, [path], DRIVER, directory, label)
    for _, rows in scenarios:
        samples = '\n'.join(' '.join(row[name] for name in INPUTS) for row in rows) + '\n'
        lines = run([program], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError(f'{label}: scan count mismatch')
        for row, output in zip(rows, lines, strict=True):
            expect(label, row, tuple(map(int, output.split(','))))


def grafcet_helpers(state, sample):
    clock = sample['Now'] // 1000000
    input_sample = {key: (sample[key] if key in BOOLS else
                          clock if key == 'Now' else
                          sample[key] // 1000000 if key == 'StageTimeout' else sample[key])
                    for key in INPUTS}
    def desired():
        copy = reference_scan(state.copy(), input_sample)
        return copy['Stage']
    def step():
        reference_scan(state, input_sample)
        return 1
    return {'DesiredStage': desired,
            **{f'Step{name}': step for name in ('IDLE', 'FILLING', 'CAPPING',
                                                 'LABELING', 'EJECTING', 'FAULT')}}


def check_probes(args, directory):
    enum = CASE / 'st/probe_enum_stage.st'
    print(roundtrip(args.dendri.resolve(), 'st', enum))
    run([args.plc, '--check', enum])
    textual = directory / 'probe_textual.sfc'
    textual.write_text((CASE / 'st/probe_iec_textual_sfc.txt').read_text())
    parser = subprocess.run([str(args.dendri.resolve()), 'roundtrip', '--lang', 'sfc', str(textual)],
                            capture_output=True, text=True)
    if parser.returncode == 0 or 'expected `:=` or `(`' not in parser.stderr:
        raise ValueError('IEC textual SFC parser boundary changed unexpectedly')
    rusty = subprocess.run([args.plc, '--check', str(textual)], capture_output=True, text=True)
    if rusty.returncode == 0 or 'Unexpected token' not in rusty.stderr:
        raise ValueError('RuSTy textual SFC parser boundary changed unexpectedly')
    print('Enum: Dendri/RuSTy OK; textual SFC boundary diagnosed')


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, (STEM,), CASE / f'st/{STEM}.st', args.compose)
    if args.compose:
        write_trace(CASE / 'trace.csv')
        build_diagrams(CASE, STEM, *graph_spec(), TYPES,
                       stage_names=('IDLE', 'FILLING', 'CAPPING', 'LABELING', 'EJECTING', 'FAULT'))
        return
    scenarios = trace_scenarios(CASE / 'trace.csv')
    count = sum(len(rows) for _, rows in scenarios)
    validate_diagrams(args, CASE / f'fbd/{STEM}.xml', CASE / f'cfc/{STEM}.drawio', CASE / f'grafcet/{STEM}.drawio')
    for lang, path in (('st', source), ('ladder', CASE / f'ld/{STEM}.ladder'), ('sfc', CASE / f'sfc/{STEM}.sfc')):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)
    run([args.plc, '--check', source])
    with TemporaryDirectory(prefix='st-014-') as temporary:
        directory = Path(temporary)
        check_probes(args, directory)
        ld_st = directory / 'ladder_as_st.st'
        ld_st.write_text(translate(args.dendri.resolve(), 'ladder', 'st', CASE / f'ld/{STEM}.ladder'))
        print(roundtrip(args.dendri.resolve(), 'st', ld_st))
        native_check(args, source, directory, scenarios, 'ST')
        native_check(args, ld_st, directory, scenarios, 'LD_ST')
        helpers, signatures = native_functions(args.plc, directory, source.read_text())
        for label, model in (('FBD', read_fbd(CASE / f'fbd/{STEM}.xml', decode)),
                             ('CFC', read_cfc(CASE / f'cfc/{STEM}.drawio', decode))):
            execute_network(label, model, scenarios, read_inputs, expect, OUTPUTS, decode,
                            functions=helpers, signatures=signatures)
        execute_grafcet(read_grafcet(CASE / f'grafcet/{STEM}.drawio'), scenarios,
                        read_inputs, expect, OUTPUTS,
                        initial_state=dict(Stage=0, StageStart=0, PhaseStart=0,
                                           BottleCount=0, FaultCode=0, HmiFrameIdx=0),
                        helpers_factory=grafcet_helpers)
    print(f'ST-014: ST, LD->ST, FBD, CFC, GRAFCET match {count} scans')


if __name__ == '__main__':
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
