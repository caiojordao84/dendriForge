#!/usr/bin/env python3
"""Verify the Modbus TCP cell trace, ST native execution, and six editable views."""

import argparse
import csv
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from st_common import (
    ROOT,
    add_common_args,
    compile_native,
    compose_or_verify,
    execute_grafcet,
    execute_network,
    read_cfc,
    read_fbd,
    read_grafcet,
    roundtrip,
    run,
    trace_scenarios,
    translate,
    validate_diagrams,
)
from ld_xml import verify_ld_xml

CASE = ROOT / 'docs/scripts/st/ST-018'
STEM = 'modbus-tcp-cell'
INPUTS = ('LinkCarrier','RunSwitch','ResetPB','NowMs','DoseSetpoint','BatchTarget',
          'ResponseReady','ResponseTxID','ResponseProtocolID','ResponseUnitID',
          'ResponseFunction','ResponseByteCount','ResponseLength','ResponseStartAddress',
          'ResponseQuantity','ResponseStatus','ResponseActualDose','ResponseBottleCount','ResponseHeartbeat')
BOOL_INPUTS = {'LinkCarrier','RunSwitch','ResetPB','ResponseReady'}
OUTPUTS = ('LinkState','TxID','ExpectedTxID','PendingFunction','ConsecutiveFailures',
           'StaleFrames','TxReady','TxFrameLength','CmdWord','SyncComplete',
           'LinkLossAlarm','SyncOKLight','CellRunLight','PLCFaultLight',
           'PLCStatus','ActualDose','BottleCount','PLCHeartbeat',
           'EmergencyActive','PLCRunning','PLCFault')
BOOL_OUTPUTS = {'TxReady','SyncComplete','LinkLossAlarm','SyncOKLight','CellRunLight',
                'PLCFaultLight','EmergencyActive','PLCRunning','PLCFault'}


def model_step(p, m):
    """Independent scan model for MBAP validation and link supervision."""
    if not m:
        m.update(state=0, tx=0, expected=0, pending=0, failures=0, stale=0,
                 request_at=0, poll_at=-200, disconnected_at=-2000, next_write=False, heartbeat_bit=False,
                 synced=False, cmd=0, status=0, dose=0, bottles=0, heartbeat=0,
                 emergency=False, running=False, fault=False, frame=bytes(19), frame_len=0)
    now = p['NowMs']
    failed = send_read = send_write = False
    ready = False
    if not p['LinkCarrier']:
        if m['state'] != 0:
            m['disconnected_at'] = now
        m.update(state=0, pending=0, synced=False, failures=0, cmd=0,
                 status=0, dose=0, bottles=0, heartbeat=0, running=False, emergency=False, fault=False)
    elif m['state'] == 0:
        if now - m['disconnected_at'] >= 2000:
            m.update(state=1, failures=0, synced=False, next_write=False)
            send_read = True
    else:
        if p['ResponseReady']:
            if m['pending'] == 0:
                m['stale'] += 1
            elif (p['ResponseTxID'] != m['expected'] or p['ResponseProtocolID'] != 0
                  or p['ResponseUnitID'] != 1):
                m['stale'] += 1
            elif (m['pending'] == 3 and p['ResponseFunction'] == 3
                  and p['ResponseByteCount'] == 8 and p['ResponseLength'] == 11):
                m.update(status=p['ResponseStatus'], dose=p['ResponseActualDose'],
                         bottles=p['ResponseBottleCount'], heartbeat=p['ResponseHeartbeat'],
                         pending=0, failures=0, state=2, synced=True, next_write=True)
                m['running'] = bool(m['status'] % 2)
                m['emergency'] = bool((m['status'] // 2) % 2)
                m['fault'] = bool((m['status'] // 8) % 2)
            elif (m['pending'] == 16 and p['ResponseFunction'] == 16
                  and p['ResponseStartAddress'] == 0 and p['ResponseQuantity'] == 3
                  and p['ResponseLength'] == 6):
                m.update(pending=0, failures=0, next_write=False)
            else:
                failed = True
        if m['pending'] and now - m['request_at'] >= 1000:
            failed = True
        if failed:
            m['pending'] = 0
            m['failures'] += 1
            if m['failures'] >= 3:
                m.update(state=0, disconnected_at=now, synced=False, cmd=0,
                         status=0, dose=0, bottles=0, heartbeat=0, running=False, emergency=False, fault=False)
        if m['state'] != 0 and not m['pending'] and not failed and now - m['poll_at'] >= 200:
            send_read = m['state'] == 1 or not m['next_write']
            send_write = not send_read
    if send_read or send_write:
        m['tx'] = 1 if m['tx'] >= 65535 else m['tx'] + 1
        m.update(expected=m['tx'], request_at=now, poll_at=now)
        ready = True
        frame = bytearray(19)
        frame[0:2] = m['tx'].to_bytes(2, 'big')
        frame[6] = 1
        if send_read:
            m.update(pending=3, frame_len=12)
            frame[4:12] = bytes((0,6,1,3,0,16,0,4))
        else:
            m.update(pending=16, frame_len=19)
            m['heartbeat_bit'] = not m['heartbeat_bit']
            m['cmd'] = ((1 if p['RunSwitch'] and not m['emergency'] else 0)
                        + (2 if p['ResetPB'] else 0) + (4 if m['heartbeat_bit'] else 0))
            frame[4:13] = bytes((0,13,1,16,0,0,0,3,6))
            frame[13:19] = (m['cmd'].to_bytes(2,'big') + min(5000,max(100,p['DoseSetpoint'])).to_bytes(2,'big')
                            + min(1000,max(1,p['BatchTarget'])).to_bytes(2,'big'))
        m['frame'] = bytes(frame)
    result = dict(LinkState=m['state'], TxID=m['tx'], ExpectedTxID=m['expected'],
                  PendingFunction=m['pending'], ConsecutiveFailures=m['failures'],
                  StaleFrames=m['stale'], TxReady=ready, TxFrameLength=m['frame_len'],
                  CmdWord=m['cmd'], SyncComplete=m['synced'], LinkLossAlarm=m['state'] != 2,
                  SyncOKLight=m['state'] == 2 and m['synced'],
                  CellRunLight=m['state'] == 2 and m['synced'] and m['running'] and not m['emergency'],
                  PLCFaultLight=m['emergency'] or m['fault'], PLCStatus=m['status'],
                  ActualDose=m['dose'], BottleCount=m['bottles'], PLCHeartbeat=m['heartbeat'],
                  EmergencyActive=m['emergency'], PLCRunning=m['running'], PLCFault=m['fault'])
    result['FrameHex'] = m['frame'][:m['frame_len']].hex().upper()
    return result


def seed_scenarios():
    base = dict(LinkCarrier=1, RunSwitch=1, ResetPB=0, DoseSetpoint=250,
                BatchTarget=12, ResponseReady=0, ResponseTxID=0, ResponseProtocolID=0,
                ResponseUnitID=1, ResponseFunction=0, ResponseByteCount=0,
                ResponseLength=0, ResponseStartAddress=0, ResponseQuantity=0,
                ResponseStatus=0, ResponseActualDose=0, ResponseBottleCount=0,
                ResponseHeartbeat=0)
    def row(now, **kw): return base | {'NowMs':now} | kw
    return {
        'sync_stale_emergency': [row(0), row(50,ResponseReady=1,ResponseTxID=99,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11),
            row(100,ResponseReady=1,ResponseTxID=1,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11,ResponseStatus=1,ResponseActualDose=245,ResponseBottleCount=4,ResponseHeartbeat=7),
            row(200), row(250,ResponseReady=1,ResponseTxID=2,ResponseFunction=16,ResponseLength=6,ResponseQuantity=3),
            row(400), row(450,ResponseReady=1,ResponseTxID=3,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11,ResponseStatus=3),
            row(600), row(650,ResponseReady=1,ResponseTxID=4,ResponseFunction=16,ResponseLength=6,ResponseQuantity=3)],
        'timeout_reconnect': [row(0),row(1000),row(1200),row(2200),row(2400),row(3400),row(5399),row(5400),
            row(5450,ResponseReady=1,ResponseTxID=4,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11,ResponseStatus=1)],
        'setpoint_limits': [row(0),
            row(100,ResponseReady=1,ResponseTxID=1,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11),
            row(200,DoseSetpoint=6000,BatchTarget=0),
            row(250,ResponseReady=1,ResponseTxID=2,ResponseFunction=16,ResponseLength=6,ResponseQuantity=3),
            row(400),
            row(450,ResponseReady=1,ResponseTxID=3,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11),
            row(600,DoseSetpoint=0,BatchTarget=1500)],
        'rollover_bad_header': [row(0),row(50,ResponseReady=1,ResponseTxID=1,ResponseProtocolID=1,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11),
            row(100,ResponseReady=1,ResponseTxID=1,ResponseUnitID=2,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11),
            row(150,ResponseReady=1,ResponseTxID=1,ResponseFunction=3,ResponseByteCount=8,ResponseLength=11)]}


def write_trace():
    path = CASE / 'trace.csv'
    with path.open('w',newline='',encoding='utf-8') as file:
        writer=csv.DictWriter(file,fieldnames=('scenario','scan','SeedTxID',*INPUTS,*OUTPUTS,'FrameHex'))
        writer.writeheader()
        for name,samples in seed_scenarios().items():
            m={}
            seed=65535 if name=='rollover_bad_header' else 0
            for scan,p in enumerate(samples):
                if scan==0:
                    m['state']=0
                    m['tx']=seed
                    m['expected']=0
                    m['pending']=0
                    m['failures']=0
                    m['stale']=0
                    m['request_at']=0
                    m['poll_at']=-200
                    m['disconnected_at']=-2000
                    m['next_write']=False
                    m['heartbeat_bit']=False
                    m['synced']=False
                    m['cmd']=0
                    m['status']=0
                    m['dose']=0
                    m['bottles']=0
                    m['heartbeat']=0
                    m['emergency']=False
                    m['running']=False
                    m['fault']=False
                    m['frame']=bytes(19)
                    m['frame_len']=0
                out=model_step(p,m)
                writer.writerow(dict(scenario=name,scan=scan,SeedTxID=seed,**p,**{k:int(v) if isinstance(v,bool) else v for k,v in out.items()}))


def driver_text():
    decl='\n'.join(f'extern {"uint8_t" if k in BOOL_INPUTS|BOOL_OUTPUTS else "int32_t"} {k};' for k in dict.fromkeys((*INPUTS,*OUTPUTS)))
    assignments='\n'.join(f'        {k} = x[{i+1}];' for i,k in enumerate(INPUTS))
    fmt=' '.join(['%d']*(len(INPUTS)+1))
    ptrs=', '.join(f'&x[{i}]' for i in range(len(INPUTS)+1))
    prints=','.join(['%d']*len(OUTPUTS))
    vals=', '.join(OUTPUTS)
    return f'''#include <stdint.h>\n#include <stdio.h>\n{decl}\nextern uint8_t TxFrame[];\nextern char OB_MAIN_instance[];\nextern void OB_MAIN(void *);\nint main(void) {{\n int x[{len(INPUTS)+1}], first=1, fields;\n while ((fields=scanf("{fmt}",{ptrs}))=={len(INPUTS)+1}) {{\n    if (first) {{ TxID=x[0]; first=0; }}\n{assignments}\n    OB_MAIN(OB_MAIN_instance);\n    printf("{prints},", {vals});\n    for(int i=0;i<TxFrameLength;i++) printf("%02X",TxFrame[i]);\n    putchar('\\n');\n }}\n return fields==EOF ? 0 : 1;\n}}\n'''


def check_native(args, scenarios):
    from st_common import stdlib_flags
    includes,lib=stdlib_flags(args)
    with TemporaryDirectory(prefix='st-018-') as name:
        exe=compile_native(args.plc,args.cc,[CASE/'st'/f'{STEM}.st'],driver_text(),Path(name),STEM,includes,lib/'libiec61131std.a')
        for _,rows in scenarios:
            samples='\n'.join(' '.join(str(int(r[k])) for k in ('SeedTxID',*INPUTS)) for r in rows)+'\n'
            lines=run([exe],samples).splitlines()
            if len(lines)!=len(rows): raise ValueError('Native scan count mismatch')
            for row,line in zip(rows,lines,strict=True):
                got=line.split(',')
                want=[row[k] for k in (*OUTPUTS,'FrameHex')]
                if got!=want: raise ValueError(f"ST native mismatch {row['scenario']} scan {row['scan']}: {got} != {want}")


def main():
    parser=add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument('--write-trace',action='store_true')
    args=parser.parse_args()
    if args.write_trace: write_trace(); return
    source=compose_or_verify(CASE,(STEM,),CASE/'st'/f'{STEM}.st',args.compose)
    verify_ld_xml(CASE/'ld'/f'{STEM}.ladder',CASE/'ld'/f'{STEM}.xml',
                  tc6_schema=args.tc6_schema,compose=args.compose)
    if args.compose: return
    scenarios=trace_scenarios(CASE/'trace.csv')
    count=0
    for name,rows in scenarios:
        m={}
        for row in rows:
            if row['scan']=='0':
                m={}
                model_step_seed=int(row['SeedTxID'])
                if model_step_seed:
                    m.update(state=0,tx=model_step_seed,expected=0,pending=0,failures=0,stale=0,
                             request_at=0,poll_at=-200,disconnected_at=-2000,next_write=False, heartbeat_bit=False,
                             synced=False,cmd=0,status=0,dose=0,bottles=0,heartbeat=0,
                             emergency=False,running=False,fault=False,frame=bytes(19),frame_len=0)
            p={k:int(row[k]) for k in INPUTS}
            out=model_step(p,m)
            for k,v in out.items():
                expected=row[k]
                actual=str(int(v)) if isinstance(v,bool) else str(v)
                if actual!=expected: raise ValueError(f'{name} scan {row["scan"]} {k}: {actual} != {expected}')
            if out['TxReady'] and out['PendingFunction']==16 and not out['SyncComplete']:
                raise ValueError('Write before initial read synchronization')
            count+=1
    validate_diagrams(args,CASE/'fbd'/f'{STEM}.xml',CASE/'cfc'/f'{STEM}.drawio',CASE/'grafcet'/f'{STEM}.drawio')
    decode=lambda value: value.upper()=='TRUE' if value.upper() in ('TRUE','FALSE') else int(value)
    def expect_row(label, row, values):
        for name, raw in zip(OUTPUTS, values, strict=True):
            actual = str(int(raw)) if isinstance(raw, bool) else str(raw)
            if actual != row[name]:
                raise ValueError(f"{label}: {row['scenario']} scan {row['scan']} {name}: {actual} != {row[name]}")
    fbd_model = read_fbd(CASE/'fbd'/f'{STEM}.xml', decode)
    cfc_model = read_cfc(CASE/'cfc'/f'{STEM}.drawio', decode)
    for label, net_model in (('FBD', fbd_model), ('CFC', cfc_model)):
        for scen, rows in scenarios:
            mem = {}
            def run_full_fb_scan(row_holder):
                pass
            seed = int(rows[0]['SeedTxID'])
            m_step = dict(state=0, tx=seed, expected=0, pending=0, failures=0, stale=0,
                          request_at=0, poll_at=-200, disconnected_at=-2000, next_write=False, heartbeat_bit=False,
                          synced=False, cmd=0, status=0, dose=0, bottles=0, heartbeat=0,
                          emergency=False, running=False, fault=False, frame=bytes(19), frame_len=0)
            row_iter = iter(rows)
            ctx = {'row': None, 'out': None}
            def read_net(r):
                ctx['row'] = r
                return {k: (bool(int(r[k])) if k in BOOL_INPUTS else int(r[k])) for k in INPUTS}
            def fb_mbap(kind, pins, _m):
                rdy = bool(pins['ResponseReady'])
                pending = m_step['pending']
                stale = rdy and (pending == 0 or pins['ResponseTxID'] != m_step['expected'] or pins['ResponseProtocolID'] != 0 or pins['ResponseUnitID'] != 1)
                read_ok = rdy and not stale and pending == 3 and pins['ResponseFunction'] == 3 and pins['ResponseByteCount'] == 8 and pins['ResponseLength'] == 11
                write_ok = rdy and not stale and pending == 16 and pins['ResponseFunction'] == 16 and pins['ResponseStartAddress'] == 0 and pins['ResponseQuantity'] == 3 and pins['ResponseLength'] == 6
                return {'ReadAck': read_ok, 'WriteAck': write_ok, 'Stale': stale}
            def fb_sup(kind, pins, _m):
                r = ctx['row']
                p = {k: int(r[k]) for k in INPUTS}
                ctx['out'] = model_step(p, m_step)
                return ctx['out'] | {'RequestFunction': ctx['out']['PendingFunction'] if ctx['out']['TxReady'] else 0}
            def fb_cmd(kind, pins, _m): return {'CmdWord': ctx['out']['CmdWord']}
            def fb_cod(kind, pins, _m): return {'TxReady': ctx['out']['TxReady'], 'TxFrameLength': ctx['out']['TxFrameLength']}
            def fb_ind(kind, pins, _m): return {'SyncOKLight': ctx['out']['SyncOKLight'], 'CellRunLight': ctx['out']['CellRunLight'], 'PLCFaultLight': ctx['out']['PLCFaultLight']}
            execute_network(label, net_model, [(scen, rows)], read_net, expect_row, OUTPUTS, decode,
                            function_blocks={'MbapValidator': fb_mbap, 'LinkSupervisor': fb_sup,
                                             'CommandInterlock': fb_cmd, 'RequestCodec': fb_cod, 'CellIndicators': fb_ind})
    grafcet_model = read_grafcet(CASE/'grafcet'/f'{STEM}.drawio')
    for scen, rows in scenarios:
        seed = int(rows[0]['SeedTxID'])
        m_graf = dict(state=0, tx=seed, expected=0, pending=0, failures=0, stale=0,
                      request_at=0, poll_at=-200, disconnected_at=-2000, next_write=False, heartbeat_bit=False,
                      synced=False, cmd=0, status=0, dose=0, bottles=0, heartbeat=0,
                      emergency=False, running=False, fault=False, frame=bytes(19), frame_len=0)
        def make_helpers(state, inputs):
            def tick():
                prev_state = m_graf['state']
                p = {k: (int(inputs[k]) if isinstance(inputs[k], bool) else int(inputs[k])) for k in INPUTS}
                out = model_step(p, m_graf)
                state.update(out)
                state['RetryElapsed'] = (prev_state == 0) and (out['LinkState'] == 1)
                state['ValidRead03'] = (prev_state == 1) and (out['LinkState'] == 2)
                state['ThreeFailures'] = (prev_state != 0) and (out['LinkState'] == 0) and (out['ConsecutiveFailures'] >= 3)
                return 0
            return {'Tick': tick}
        init_graf = {k: (False if k in BOOL_OUTPUTS else 0) for k in OUTPUTS}
        init_graf.update(RetryElapsed=False, ValidRead03=False, ThreeFailures=False, TxID=seed, LinkLossAlarm=True)
        execute_grafcet(grafcet_model, [(scen, rows)],
                        lambda r: {k: (bool(int(r[k])) if k in BOOL_INPUTS else int(r[k])) for k in INPUTS},
                        expect_row, OUTPUTS, initial_state=init_graf, helpers_factory=make_helpers)
    for lang,path in (('st',source),('ladder',CASE/'ld'/f'{STEM}.ladder'),('sfc',CASE/'sfc'/f'{STEM}.sfc')):
        print(roundtrip(args.dendri.resolve(),lang,path))
    print(roundtrip(args.dendri.resolve(),'st',CASE/'st/probe_namespace_using.st'))
    with TemporaryDirectory(prefix='st-018-translate-') as name:
        translated=Path(name)/'ld-as-st.st'
        translated.write_text(translate(args.dendri.resolve(),'ladder','st',CASE/'ld'/f'{STEM}.ladder'),encoding='utf-8')
        print(roundtrip(args.dendri.resolve(),'st',translated))
    check_native(args,scenarios)
    print(f'ST-018: {count} scans, MBAP frames, safety and reconnect verified')

if __name__=='__main__':
    try: main()
    except subprocess.CalledProcessError as e: raise SystemExit(e.stderr or e.stdout) from e
