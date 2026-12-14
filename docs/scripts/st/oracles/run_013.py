#!/usr/bin/env python3
"""Verify ST-013 greenhouse scheduling and provide diagram builders for ST-014."""

import argparse
import csv
import ctypes
from datetime import datetime, timedelta
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

from diagram_builder import DrawioBuilder, FbdBuilder
from st_common import (ROOT, add_common_args, compile_native, compose_or_verify,
                       execute_grafcet, execute_network, read_cfc, read_fbd,
                       read_fbd_helpers, read_grafcet, roundtrip, run,
                       trace_scenarios, translate, validate_diagrams)

CASE = ROOT / 'docs/scripts/st/ST-013'
STEM = 'greenhouse-sched'
OUTPUTS = ('WindowKey', 'ActiveSlot', 'ActiveZone', 'CancelWindowKey',
           'Valve0', 'Valve1', 'Valve2', 'Valve3', 'PumpOn', 'AlarmLight', 'BlockedLight')
INPUTS = ('Year', 'Month', 'Day', 'Hour', 'Minute', 'EmergencyOk', 'TankEmpty',
          'CancelCmd', 'TempTenths', 'RainDetected', 'MaintZ0', 'MaintZ1', 'MaintZ2', 'MaintZ3')
TYPES = {name: 'DINT' for name in ('Year', 'Month', 'Day', 'Hour', 'Minute', 'TempTenths',
                                    'WindowKey', 'ActiveSlot', 'ActiveZone', 'CancelWindowKey')}
TYPES.update({name: 'BOOL' for name in INPUTS + OUTPUTS if name not in TYPES})


def decode(value):
    if value.upper() in ('TRUE', 'FALSE'):
        return value.upper() == 'TRUE'
    if value.startswith('T#'):
        number, unit = re.fullmatch(r'T#(-?\d+)(us|ms|s)', value).groups()
        return int(number) * {'us': 1, 'ms': 1000, 's': 1000000}[unit]
    return int(re.sub(r'^(?:DINT|BYTE)#', '', value))


def function_defs(source):
    """Extract typed pure functions for both PLCopen and native oracle calls."""
    result = {}
    for match in re.finditer(r'FUNCTION\s+(\w+)\s*:\s*(\w+)(.*?)END_FUNCTION', source, re.S):
        name, result_type, content = match.groups()
        inputs, locals_ = {}, {}
        end = 0
        for block in re.finditer(r'\b(VAR_INPUT|VAR_TEMP|VAR)\b(.*?)END_VAR', content, re.S):
            target = inputs if block.group(1) == 'VAR_INPUT' else locals_
            for variable in re.finditer(r'(\w+)\s*:\s*(BOOL|DINT|BYTE|TIME)\s*(?::=\s*([^;]+))?;', block.group(2)):
                target[variable.group(1)] = (variable.group(2), variable.group(3))
            end = block.end()
        body = content[end:].strip()
        result[name] = (result_type, inputs, locals_, body)
    return result


def build_diagrams(case, stem, graph, sinks, sources, types, stage_names=None):
    """Write editable PLCopen, CFC, and stable GRAFCET mirrors."""
    funcs = function_defs((case / f'st/{stem}.st').read_text())
    fbd = FbdBuilder(title=f'{stem} FBD')
    for name in sorted(set(sources) | set(sinks)):
        if name.isdecimal() or name in ('TRUE', 'FALSE'):
            continue
        typ = types.get(name, 'DINT')
        initial = sources.get(name, 'FALSE' if typ == 'BOOL' else 'T#0ms' if typ == 'TIME' else '0')
        fbd.variable(name, typ, initial)
    for name, (ret, args, local, body) in funcs.items():
        fbd.function(name, ret, {key: typ for key, (typ, _) in args.items()}, body,
                     local_vars=local or None)
    fbd_sources = {name: fbd.source(name) for name in sources}
    fbd_ops = {}
    for tag, fn, args in graph:
        refs = {pin: fbd_ops[value[1:]] if value.startswith('@') else fbd_sources[value]
                for pin, value in zip(funcs[fn][1], args, strict=True)}
        fbd_ops[tag] = fbd.block(fn, refs)
    for name, tag in sinks.items():
        fbd.sink(name, fbd_ops[tag], column=4)
    fbd.write(case / f'fbd/{stem}.xml')

    cfc = DrawioBuilder(f'{stem} CFC', stem)
    cfc_sources = {name: cfc.source(name, value) for name, value in sources.items()}
    cfc_ops = {}
    for tag, fn, args in graph:
        block = cfc.block(fn)
        for pin, value in zip(funcs[fn][1], args, strict=True):
            cfc.wire(cfc_ops[value[1:]] if value.startswith('@') else cfc_sources[value], block, pin)
        cfc_ops[tag] = block
    for name, tag in sinks.items():
        sink = cfc.sink(name)
        cfc.wire(cfc_ops[tag], sink)
        if name in cfc_sources:
            cfc.feedback(sink, cfc_sources[name])
    cfc.write(case / f'cfc/{stem}.drawio')

    if stage_names:
        g = DrawioBuilder(f'{stem} GRAFCET', stem + '-grafcet')
        steps = {name: g.step(name, initial=i == 0, on_scan=f'Step{name}()')
                 for i, name in enumerate(stage_names)}
        for src in stage_names:
            for dst in stage_names:
                if src != dst:
                    g.transition(f'DesiredStage() = {stage_names.index(dst)}', [steps[src]], [steps[dst]])
        g.write(case / f'grafcet/{stem}.drawio')


def native_functions(plc, directory, source):
    functions = function_defs(source)
    helper_file = directory / 'helpers.st'
    helper_file.write_text(source[:source.index('PROGRAM OB_MAIN')], encoding='utf-8')
    shared = directory / 'helpers.so'
    run([plc, '--shared', '-o', shared, helper_file])
    image = ctypes.CDLL(str(shared))
    mapping = {'BOOL': ctypes.c_bool, 'DINT': ctypes.c_int32,
               'BYTE': ctypes.c_uint8, 'TIME': ctypes.c_int64}
    methods, signatures = {}, {}
    for name, (return_type, args, _, _) in functions.items():
        method = getattr(image, name)
        method.argtypes = tuple(mapping[typ] for typ, _ in args.values())
        method.restype = mapping[return_type]
        methods[name] = method
        signatures[name] = tuple(args)
    return methods, signatures


def profile(month):
    if month in (12, 1, 2):
        return 720, 10
    if month in (3, 4, 5):
        return 390, 20
    if month in (6, 7, 8):
        return 1420, 15
    return 420, 15


def reference_scan(state, sample):
    date = datetime(sample['Year'], sample['Month'], sample['Day'])
    minute = sample['Hour'] * 60 + sample['Minute']
    start, duration = profile(date.month)
    owner = date if start <= minute < start + 4 * duration else None
    if owner is None and minute < 40:
        yesterday = date - timedelta(days=1)
        if yesterday.month in (6, 7, 8):
            owner = yesterday
    key = int(owner.strftime('%Y%m%d')) if owner else 0
    if owner:
        start, duration = profile(owner.month)
        elapsed = (minute - start) % 1440
        slot = elapsed // duration if elapsed < 4 * duration else -1
    else:
        slot = -1
    cancel = key if key and (sample['CancelCmd'] or state.get('CancelWindowKey') == key) else 0
    critical = not sample['EmergencyOk'] or sample['TankEmpty']
    cancelled = key != 0 and cancel == key
    frost = sample['TempTenths'] < 20
    rain = sample['RainDetected']
    maintenance = sample[f'MaintZ{slot}'] if slot >= 0 else False
    zone = slot if slot >= 0 and not (critical or cancelled or frost or maintenance or
                                      (rain and slot >= 2)) else -1
    state.update(WindowKey=key, ActiveSlot=slot, ActiveZone=zone, CancelWindowKey=cancel,
                 Valve0=zone == 0, Valve1=zone == 1, Valve2=zone == 2, Valve3=zone == 3,
                 PumpOn=zone >= 0, AlarmLight=critical,
                 BlockedLight=slot >= 0 and not critical and (cancelled or frost or rain))
    return state


def scenarios_data():
    base = dict(Year=2026, Month=1, Day=15, Hour=11, Minute=59, EmergencyOk=True,
                TankEmpty=False, CancelCmd=False, TempTenths=180, RainDetected=False,
                MaintZ0=False, MaintZ1=False, MaintZ2=False, MaintZ3=False)
    data = {
        'winter_progression': [(1, 15, 11, 59, {}), (1, 15, 12, 0, {}), (1, 15, 12, 9, {}),
                               (1, 15, 12, 10, {}), (1, 15, 12, 20, {}), (1, 15, 12, 30, {}), (1, 15, 12, 40, {})],
        'spring_progression': [(3, 1, 6, 29, {}), (3, 1, 6, 30, {}), (3, 1, 6, 50, {}),
                               (3, 1, 7, 10, {}), (3, 1, 7, 30, {}), (3, 1, 7, 50, {})],
        'summer_midnight': [(7, 31, 23, 39, {}), (7, 31, 23, 40, {}), (7, 31, 23, 55, {}),
                            (8, 1, 0, 0, {}), (8, 1, 0, 10, {}), (8, 1, 0, 25, {}), (8, 1, 0, 40, {})],
        'season_wrap_cancel': [(8, 31, 23, 40, {}), (8, 31, 23, 55, {'CancelCmd': True}),
                               (9, 1, 0, 0, {}), (9, 1, 0, 20, {}), (9, 1, 0, 40, {}),
                               (9, 1, 7, 0, {})],
        'leap_boundary': [(2, 28, 23, 40, {'Year': 2028}), (2, 29, 0, 20, {'Year': 2028}),
                          (2, 29, 12, 0, {'Year': 2028}), (3, 1, 6, 30, {'Year': 2028})],
        'rain_maintenance': [(6, 10, 23, 40, {'MaintZ0': True}), (6, 10, 23, 55, {'RainDetected': True}),
                             (6, 11, 0, 10, {'RainDetected': True}), (6, 11, 0, 25, {'RainDetected': True}),
                             (6, 11, 0, 25, {'MaintZ3': True}), (6, 11, 0, 25, {})],
        'frost_priority': [(12, 2, 12, 0, {'TempTenths': 19}), (12, 2, 12, 10, {'TempTenths': 20}),
                           (12, 2, 12, 20, {'TempTenths': 19, 'RainDetected': True, 'MaintZ2': True})],
        'critical_override': [(7, 5, 23, 40, {'CancelCmd': True, 'TankEmpty': True,
                                               'RainDetected': True, 'TempTenths': -10}),
                              (7, 5, 23, 55, {'CancelCmd': False, 'EmergencyOk': False}),
                              (7, 6, 0, 0, {'TempTenths': 180}),
                              (7, 6, 0, 40, {})],
    }
    for name, events in data.items():
        state = {}
        for month, day, hour, minute, overrides in events:
            sample = base | dict(Month=month, Day=day, Hour=hour, Minute=minute) | overrides
            yield name, sample, reference_scan(state, sample).copy()


def write_trace(path):
    columns = ['scenario', *INPUTS, *OUTPUTS]
    with path.open('w', newline='', encoding='utf-8') as file:
        writer = csv.DictWriter(file, columns)
        writer.writeheader()
        for scenario, sample, expected in scenarios_data():
            writer.writerow({'scenario': scenario, **{k: int(v) for k, v in sample.items()},
                             **{k: int(v) for k, v in expected.items() if k in OUTPUTS}})


def graph_spec():
    graph = [
        ('key', 'ScheduleKey', ('Year', 'Month', 'Day', 'Hour', 'Minute')),
        ('slot', 'ScheduleSlot', ('@key', 'Hour', 'Minute')),
        ('cancel', 'NextCancelKey', ('@key', 'CancelCmd', 'CancelWindowKey')),
        ('cancelled', 'IsCancelled', ('@key', '@cancel')),
        ('zone', 'SelectZone', ('@slot', 'EmergencyOk', 'TankEmpty', '@cancelled',
                                'TempTenths', 'RainDetected', 'MaintZ0', 'MaintZ1', 'MaintZ2', 'MaintZ3',
                                'FALSE', 'FALSE', 'FALSE', 'FALSE', 'FALSE')),
        *[(f'v{i}', 'ValveForZone', ('@zone', str(i))) for i in range(4)],
        ('pump', 'PumpForZone', ('@zone',)),
        ('alarm', 'CriticalAlarm', ('EmergencyOk', 'TankEmpty')),
        ('blocked', 'IsBlocked', ('@slot', 'EmergencyOk', 'TankEmpty', '@cancelled',
                                   'TempTenths', 'RainDetected')),
    ]
    sinks = {'WindowKey': 'key', 'ActiveSlot': 'slot', 'CancelWindowKey': 'cancel',
             'ActiveZone': 'zone', **{f'Valve{i}': f'v{i}' for i in range(4)},
             'PumpOn': 'pump', 'AlarmLight': 'alarm', 'BlockedLight': 'blocked'}
    sources = {name: ('TRUE' if name == 'EmergencyOk' else 'FALSE' if TYPES[name] == 'BOOL'
                      else '200' if name == 'TempTenths' else '2026' if name == 'Year'
                      else '1' if name in ('Month', 'Day') else '0') for name in INPUTS}
    sources.update(CancelWindowKey='0')
    sources['FALSE'] = 'FALSE'
    for i in range(4):
        sources[str(i)] = str(i)
    return graph, sinks, sources


def read_inputs(row):
    return {name: (row[name] == '1' if TYPES[name] == 'BOOL' else int(row[name])) for name in INPUTS}


def expect(label, row, outputs):
    got = tuple(int(x) for x in outputs)
    wanted = tuple(int(row[name]) for name in OUTPUTS)
    if got != wanted:
        raise ValueError(f'{label}: {row["scenario"]} {row["Month"]}/{row["Day"]} '
                         f'{row["Hour"]}:{row["Minute"]}: expected {wanted}, got {got}')
    if sum(got[4:8]) > 1 or got[8] != int(any(got[4:8])):
        raise ValueError(f'{label}: valve/pump exclusion failed')


DRIVER = r'''
#include <stdint.h>
#include <stdio.h>
extern int32_t Year,Month,Day,Hour,Minute,TempTenths;
extern uint8_t EmergencyOk,TankEmpty,CancelCmd,RainDetected,MaintZ0,MaintZ1,MaintZ2,MaintZ3;
extern int32_t WindowKey,ActiveSlot,ActiveZone,CancelWindowKey;
extern uint8_t Valve0,Valve1,Valve2,Valve3,PumpOn,AlarmLight,BlockedLight;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);
int main(void) {
 int y,m,d,h,mi,t,em,empty,cancel,rain,m0,m1,m2,m3;
 while (scanf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d",
 &y,&m,&d,&h,&mi,&em,&empty,&cancel,&t,&rain,&m0,&m1,&m2,&m3)==14) {
 Year=y;Month=m;Day=d;Hour=h;Minute=mi;EmergencyOk=em;TankEmpty=empty;
 CancelCmd=cancel;TempTenths=t;RainDetected=rain;MaintZ0=m0;MaintZ1=m1;MaintZ2=m2;MaintZ3=m3;
 OB_MAIN(OB_MAIN_instance);
 printf("%d,%d,%d,%d,%u,%u,%u,%u,%u,%u,%u\n",WindowKey,ActiveSlot,ActiveZone,CancelWindowKey,
 Valve0,Valve1,Valve2,Valve3,PumpOn,AlarmLight,BlockedLight);
 }
 return 0;
}
'''


def native_check(args, path, directory, scenarios, label):
    program = compile_native(args.plc, args.cc, [path], DRIVER, directory, label)
    for _, rows in scenarios:
        lines = '\n'.join(' '.join(row[name] for name in INPUTS) for row in rows) + '\n'
        result = run([program], lines).splitlines()
        if len(result) != len(rows):
            raise ValueError(f'{label}: scan count mismatch')
        for row, output in zip(rows, result, strict=True):
            expect(label, row, tuple(map(int, output.split(','))))


def grafcet_helpers(state, sample):
    def step():
        reference_scan(state, sample)
        return 1
    def candidate():
        return reference_scan(state.copy(), sample)
    return {'WindowActive': lambda: int(candidate()['ActiveSlot'] >= 0),
            'DesiredZone': lambda: candidate()['ActiveZone'],
            **{f'Step{name}': step for name in ('Idle', 'Watering', 'Blocked', 'Alarm')}}


def build_grafcet():
    g = DrawioBuilder('greenhouse GRAFCET', 'greenhouse-grafcet')
    names = ('Idle', 'Watering', 'Blocked', 'Alarm')
    steps = {name: g.step(name, initial=i == 0, on_scan=f'Step{name}()') for i, name in enumerate(names)}
    conditions = {'Idle': 'WindowActive() = 0 AND EmergencyOk AND NOT TankEmpty',
                  'Watering': 'WindowActive() = 1 AND DesiredZone() >= 0 AND EmergencyOk AND NOT TankEmpty',
                  'Blocked': 'WindowActive() = 1 AND DesiredZone() < 0 AND EmergencyOk AND NOT TankEmpty',
                  'Alarm': 'NOT EmergencyOk OR TankEmpty'}
    for src in names:
        for dst in names:
            if src != dst:
                g.transition(conditions[dst], [steps[src]], [steps[dst]])
    g.write(CASE / f'grafcet/{STEM}.drawio')


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, (STEM,), CASE / f'st/{STEM}.st', args.compose)
    if args.compose:
        write_trace(CASE / 'trace.csv')
        build_diagrams(CASE, STEM, *graph_spec(), TYPES)
        build_grafcet()
        return
    scenarios = trace_scenarios(CASE / 'trace.csv')
    count = sum(len(rows) for _, rows in scenarios)
    validate_diagrams(args, CASE / f'fbd/{STEM}.xml', CASE / f'cfc/{STEM}.drawio', CASE / f'grafcet/{STEM}.drawio')
    for lang, path in (('st', source), ('ladder', CASE / f'ld/{STEM}.ladder'), ('sfc', CASE / f'sfc/{STEM}.sfc')):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)
    run([args.plc, '--check', source, CASE / 'st/probe_date_tod_dt.st'])
    probe = subprocess.run([str(args.dendri.resolve()), 'roundtrip', '--lang', 'st',
                            str(CASE / 'st/probe_date_tod_dt.st')], capture_output=True, text=True)
    if probe.returncode == 0 or 'unsupported IEC typed literal prefix' not in probe.stderr:
        raise ValueError('DATE/TOD/DT parser boundary changed unexpectedly')
    print('DATE/TOD/DT: RuSTy typecheck OK; Dendri ASL boundary diagnosed')
    with TemporaryDirectory(prefix='st-013-') as temporary:
        directory = Path(temporary)
        ld_st = directory / 'ladder_as_st.st'
        ld_st.write_text(translate(args.dendri.resolve(), 'ladder', 'st', CASE / f'ld/{STEM}.ladder'))
        print(roundtrip(args.dendri.resolve(), 'st', ld_st))
        native_check(args, source, directory, scenarios, 'ST')
        native_check(args, ld_st, directory, scenarios, 'LD_ST')
        helpers, signatures = native_functions(args.plc, directory, source.read_text())
        for year, expected in ((2026, 28), (2028, 29), (2100, 28), (2400, 29)):
            if helpers['DaysInMonth'](year, 2) != expected:
                raise ValueError(f'leap-year calendar failed for {year}')
        for label, model in (('FBD', read_fbd(CASE / f'fbd/{STEM}.xml', decode)),
                             ('CFC', read_cfc(CASE / f'cfc/{STEM}.drawio', decode))):
            execute_network(label, model, scenarios, read_inputs, expect, OUTPUTS, decode,
                            functions=helpers, signatures=signatures)
        execute_grafcet(read_grafcet(CASE / f'grafcet/{STEM}.drawio'), scenarios,
                        read_inputs, expect, OUTPUTS,
                        initial_state=dict(CancelWindowKey=0), helpers_factory=grafcet_helpers)
    print(f'ST-013: ST, LD->ST, FBD, CFC, GRAFCET match {count} scans')


if __name__ == '__main__':
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
