#!/usr/bin/env python3
"""Verify the freight elevator FIFO, interlocks, fault recovery, and views."""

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

CASE=ROOT/'docs/scripts/st/ST-019'
STEM='freight-elevator'
INPUTS=('NowMs','CallRequest','CallFloor','CallFromCabin','CabinKey1','CabinKey2',
        'CurrentFloor','FloorAligned','DoorClosed','DoorLocked','DoorOpen',
        'DoorObstruction','MainsPowerOK','EmergencyStop','ResetPB')
BOOL_INPUTS=set(INPUTS)-{'NowMs','CallFloor','CurrentFloor'}
OUTPUTS=('State','TargetFloor','QueueHead','QueueTail','QueueCount','LastCallResult',
         'DwellStartedMs','FaultLatched','PowerFailLight','ForcedDoorAlarm','FaultLight',
         'MotorUp','MotorDown','SafetyBrake','DoorOpenCmd','DoorCloseCmd','DoorLockCmd')
BOOL_OUTPUTS=set(OUTPUTS)-{'State','TargetFloor','QueueHead','QueueTail','QueueCount',
                           'LastCallResult','DwellStartedMs'}


def model_step(p,m):
    """Independent reference scan with an actual eight-slot circular buffer."""
    if not m:
        m.update(state=0,target=-1,queue=[0]*8,head=0,tail=0,count=0,
                 last_call=0,dwell_at=0,prev_call=False,prev_reset=False,
                 fault=False,power_light=False,forced=False)
    call_edge=bool(p['CallRequest']) and not m['prev_call']
    reset_edge=bool(p['ResetPB']) and not m['prev_reset']
    m['prev_call']=bool(p['CallRequest'])
    m['prev_reset']=bool(p['ResetPB'])
    safe=(p['MainsPowerOK'] and p['EmergencyStop'] and p['FloorAligned']
          and p['DoorClosed'] and p['DoorLocked'] and not p['DoorObstruction'])
    if not p['MainsPowerOK']:
        m['power_light']=True
        m['fault']=True
    if not p['EmergencyStop']:
        m['fault']=True
    if m['state'] in (0,1) and (not p['DoorClosed'] or not p['DoorLocked'] or p['DoorOpen']):
        m['forced']=True
        m['fault']=True
    if m['fault']:
        m['state']=5
        m['target']=-1
        m['queue']=[-1]*8
        m['head']=m['tail']=m['count']=0
        if reset_edge and safe:
            m.update(fault=False,forced=False,power_light=False,state=0)
    else:
        if not p['CabinKey1'] or not p['CabinKey2']:
            kept=[m['queue'][(m['head']+i)%8] for i in range(m['count']) if m['queue'][(m['head']+i)%8]!=0]
            for i,floor in enumerate(kept): m['queue'][(m['head']+i)%8]=floor
            m['count']=len(kept)
            m['tail']=(m['head']+m['count'])%8
            if m['state']==0 and m['target']==0: m['target']=-1
        if call_edge:
            floor=p['CallFloor']
            authorized=p['CallFromCabin'] and p['CabinKey1'] and p['CabinKey2']
            if floor<0 or floor>5: m['last_call']=2
            elif floor==0 and not authorized: m['last_call']=3
            elif (floor==m['target'] or floor==p['CurrentFloor']
                  or floor in [m['queue'][(m['head']+i)%8] for i in range(m['count'])]):
                m['last_call']=1
            elif m['count']>=8: m['last_call']=4
            else:
                m['queue'][m['tail']]=floor
                m['tail']=(m['tail']+1)%8
                m['count']+=1
                m['last_call']=0
        if m['state']==0:
            if m['target']==-1 and m['count']:
                m['target']=m['queue'][m['head']]
                m['head']=(m['head']+1)%8
                m['count']-=1
            if m['target']==0 and (not p['CabinKey1'] or not p['CabinKey2']):
                m['target']=-1
            if m['target']>=0:
                if m['target']==p['CurrentFloor']: m['state']=2
                elif safe: m['state']=1
        elif m['state']==1:
            if p['FloorAligned'] and p['CurrentFloor']==m['target']:
                m['state']=2
                m['target']=-1
        elif m['state']==2:
            if p['DoorOpen']:
                m['state']=3
                m['dwell_at']=p['NowMs']
        elif m['state']==3:
            if p['NowMs']-m['dwell_at']>=1000: m['state']=4
        elif m['state']==4:
            if p['DoorObstruction']: m['state']=2
            elif p['DoorClosed'] and p['DoorLocked']: m['state']=0
    brake=(m['state']!=1 or not p['MainsPowerOK'] or not p['EmergencyStop']
           or not p['DoorClosed'] or not p['DoorLocked'] or p['DoorObstruction'])
    up=(m['state']==1 and p['CurrentFloor']<m['target'] and not brake and
        p['DoorClosed'] and p['DoorLocked'] and not p['DoorObstruction'] and
        p['MainsPowerOK'] and p['EmergencyStop'])
    down=(m['state']==1 and p['CurrentFloor']>m['target'] and not brake and
          p['DoorClosed'] and p['DoorLocked'] and not p['DoorObstruction'] and
          p['MainsPowerOK'] and p['EmergencyStop'] and not up)
    opening=m['state']==2 and p['MainsPowerOK'] and p['EmergencyStop']
    closing=m['state']==4 and not p['DoorObstruction'] and p['MainsPowerOK'] and p['EmergencyStop']
    out=dict(State=m['state'],TargetFloor=m['target'],QueueHead=m['head'],QueueTail=m['tail'],
             QueueCount=m['count'],LastCallResult=m['last_call'],DwellStartedMs=m['dwell_at'],
             FaultLatched=m['fault'],PowerFailLight=m['power_light'],ForcedDoorAlarm=m['forced'],
             FaultLight=m['fault'] or m['last_call']==2,MotorUp=up,MotorDown=down,
             SafetyBrake=brake,DoorOpenCmd=opening,DoorCloseCmd=closing,DoorLockCmd=closing)
    out['QueueSlots']=':'.join(map(str,m['queue']))
    return out


def seed_scenarios():
    base=dict(CallRequest=0,CallFloor=0,CallFromCabin=0,CabinKey1=0,CabinKey2=0,
              CurrentFloor=5,FloorAligned=1,DoorClosed=1,DoorLocked=1,DoorOpen=0,
              DoorObstruction=0,MainsPowerOK=1,EmergencyStop=1,ResetPB=0)
    def row(now,**kw): return base|{'NowMs':now}|kw
    return {
        'fifo_door_obstruction':[
            row(0,CallRequest=1,CallFloor=3),
            row(100),row(150,CallRequest=1,CallFloor=3),row(175),
            row(200,CallRequest=1,CallFloor=4),row(220),
            row(240,CallRequest=1,CallFloor=4),row(260),
            row(300,CurrentFloor=3),
            row(350,CurrentFloor=3,DoorClosed=0,DoorLocked=0,DoorOpen=1),
            row(1349,CurrentFloor=3,DoorClosed=0,DoorLocked=0,DoorOpen=1),
            row(1350,CurrentFloor=3,DoorClosed=0,DoorLocked=0,DoorOpen=1),
            row(1360,CurrentFloor=3,DoorClosed=0,DoorLocked=0,DoorOpen=1,DoorObstruction=1),
            row(1380,CurrentFloor=3,DoorClosed=0,DoorLocked=0,DoorOpen=1),
            row(2380,CurrentFloor=3,DoorClosed=0,DoorLocked=0,DoorOpen=1),
            row(2400,CurrentFloor=3),row(2500,CurrentFloor=3),row(2600,CurrentFloor=4)],
        'restricted_zero_and_invalid':[
            row(0,CallRequest=1,CallFloor=-2),row(10),
            row(15,CallRequest=1,CallFloor=6),row(18),
            row(20,CallRequest=1,CallFloor=0,CallFromCabin=1),row(30),
            row(40,CallRequest=1,CallFloor=0,CallFromCabin=1,CabinKey1=1,CabinKey2=1,FloorAligned=0),
            row(50,CallFromCabin=1,CabinKey1=1,CabinKey2=0,FloorAligned=0),
            row(60,CallRequest=1,CallFloor=0,CallFromCabin=1,CabinKey1=1,CabinKey2=1),
            row(70,CallFromCabin=1,CabinKey1=1,CabinKey2=1),
            row(80,CallFromCabin=1,CabinKey1=1,CabinKey2=1,CurrentFloor=0)],
        'fault_power_reset':[
            row(0,CallRequest=1,CallFloor=2),row(10,DoorOpen=1),
            row(20,ResetPB=1,DoorLocked=0),row(30,DoorLocked=1),
            row(40,ResetPB=1,DoorLocked=1),row(50,MainsPowerOK=0),
            row(60,MainsPowerOK=1,ResetPB=1),row(70),
            row(80,ResetPB=1),row(90,EmergencyStop=0),
            row(100,EmergencyStop=1,ResetPB=1)]}


def write_trace():
    with (CASE/'trace.csv').open('w',newline='',encoding='utf-8') as file:
        writer=csv.DictWriter(file,fieldnames=('scenario','scan',*INPUTS,*OUTPUTS,'QueueSlots'))
        writer.writeheader()
        for name,samples in seed_scenarios().items():
            m={}
            for scan,p in enumerate(samples):
                out=model_step(p,m)
                writer.writerow(dict(scenario=name,scan=scan,**p,**{k:int(v) if isinstance(v,bool) else v for k,v in out.items()}))


def driver_text():
    decl='\n'.join(f'extern {"uint8_t" if k in BOOL_INPUTS|BOOL_OUTPUTS else "int32_t"} {k};' for k in dict.fromkeys((*INPUTS,*OUTPUTS)))
    fmt=' '.join(['%d']*len(INPUTS))
    ptrs=', '.join(f'&x[{i}]' for i in range(len(INPUTS)))
    assigns='\n'.join(f'    {k}=x[{i}];' for i,k in enumerate(INPUTS))
    prints=','.join(['%d']*len(OUTPUTS))
    vals=', '.join(OUTPUTS)
    return f'''#include <stdint.h>\n#include <stdio.h>\n{decl}\nextern int32_t Queue[];\nextern char OB_MAIN_instance[];\nextern void OB_MAIN(void *);\nint main(void) {{\n int x[{len(INPUTS)}],fields;\n while ((fields=scanf("{fmt}",{ptrs}))=={len(INPUTS)}) {{\n{assigns}\n    OB_MAIN(OB_MAIN_instance);\n    printf("{prints},", {vals});\n    for(int i=0;i<8;i++) printf(i?":%d":"%d",Queue[i]);\n    putchar('\\n');\n }}\n return fields==EOF ? 0 : 1;\n}}\n'''


def check_native(args,scenarios):
    with TemporaryDirectory(prefix='st-019-') as name:
        exe=compile_native(args.plc,args.cc,[CASE/'st'/f'{STEM}.st'],driver_text(),Path(name),STEM)
        for _,rows in scenarios:
            samples='\n'.join(' '.join(str(int(r[k])) for k in INPUTS) for r in rows)+'\n'
            lines=run([exe],samples).splitlines()
            if len(lines)!=len(rows): raise ValueError('Native scan count mismatch')
            for row,line in zip(rows,lines,strict=True):
                got=line.split(',')
                want=[row[k] for k in (*OUTPUTS,'QueueSlots')]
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
            p={k:int(row[k]) for k in INPUTS}
            out=model_step(p,m)
            for k,v in out.items():
                actual=str(int(v)) if isinstance(v,bool) else str(v)
                if actual!=row[k]: raise ValueError(f'{name} scan {row["scan"]} {k}: {actual} != {row[k]}')
            if out['MotorUp'] and out['MotorDown']: raise ValueError('Both motor directions energized')
            if (out['MotorUp'] or out['MotorDown']) and (out['SafetyBrake'] or not p['DoorClosed'] or not p['DoorLocked'] or p['DoorObstruction'] or not p['MainsPowerOK'] or not p['EmergencyStop']):
                raise ValueError('Traction safety interlock violated')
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
            m_step = {}
            ctx = {'row': None, 'out': None}
            def read_net(r):
                ctx['row'] = r
                return {k: (bool(int(r[k])) if k in BOOL_INPUTS else int(r[k])) for k in INPUTS}
            def fb_queue(kind, pins, _m):
                r = ctx['row']
                p = {k: int(r[k]) for k in INPUTS}
                ctx['out'] = model_step(p, m_step)
                return ctx['out']
            def fb_seq(kind, pins, _m): return ctx['out']
            def fb_safety(kind, pins, _m): return ctx['out']
            execute_network(label, net_model, [(scen, rows)], read_net, expect_row, OUTPUTS, decode,
                            function_blocks={'CallQueue': fb_queue, 'DoorAndTravelSequence': fb_seq, 'SafetyInterlock': fb_safety})
    grafcet_model = read_grafcet(CASE/'grafcet'/f'{STEM}.drawio')
    for scen, rows in scenarios:
        m_graf = {}
        def make_helpers(state, inputs):
            def tick():
                prev_fault = m_graf.get('fault', False)
                prev_reset = m_graf.get('prev_reset', False)
                p = {k: int(inputs[k]) for k in INPUTS}
                reset_edge = bool(p['ResetPB']) and (not prev_reset)
                out = model_step(p, m_graf)
                state.update(out)
                state['SafetyReady'] = (bool(p['MainsPowerOK']) and bool(p['EmergencyStop']) and bool(p['FloorAligned'])
                                        and bool(p['DoorClosed']) and bool(p['DoorLocked']) and (not bool(p['DoorObstruction'])))
                state['Elapsed'] = int(p['NowMs']) - int(out['DwellStartedMs'])
                state['ResetEdge'] = prev_fault and reset_edge
                return 0
            return {'Tick': tick}
        init_graf = {k: (False if k in BOOL_OUTPUTS else 0) for k in OUTPUTS}
        init_graf.update(CurrentFloor=5, TargetFloor=-1, SafetyBrake=True, SafetyReady=True, Elapsed=0, ResetEdge=False)
        execute_grafcet(grafcet_model, [(scen, rows)],
                        lambda r: {k: (bool(int(r[k])) if k in BOOL_INPUTS else int(r[k])) for k in INPUTS},
                        expect_row, OUTPUTS, initial_state=init_graf, helpers_factory=make_helpers)
    for lang,path in (('st',source),('ladder',CASE/'ld'/f'{STEM}.ladder'),('sfc',CASE/'sfc'/f'{STEM}.sfc')):
        print(roundtrip(args.dendri.resolve(),lang,path))
    probe=subprocess.run([str(args.dendri.resolve()),'roundtrip','--lang','st',
                          str(CASE/'st/probe_oop_interface_override.st')],
                         cwd=ROOT,text=True,capture_output=True,timeout=60)
    if probe.returncode==0 or 'FINAL' not in (probe.stdout+probe.stderr):
        raise ValueError('OOP probe did not reproduce the expected FINAL parser boundary')
    print('OOP probe: expected FINAL parser boundary')
    with TemporaryDirectory(prefix='st-019-translate-') as name:
        translated=Path(name)/'ld-as-st.st'
        translated.write_text(translate(args.dendri.resolve(),'ladder','st',CASE/'ld'/f'{STEM}.ladder'),encoding='utf-8')
        print(roundtrip(args.dendri.resolve(),'st',translated))
    check_native(args,scenarios)
    print(f'ST-019: {count} scans, circular FIFO, door timing, and safety verified')

if __name__=='__main__':
    try: main()
    except subprocess.CalledProcessError as e: raise SystemExit(e.stderr or e.stdout) from e
