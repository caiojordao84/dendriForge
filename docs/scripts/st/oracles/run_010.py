#!/usr/bin/env python3
"""Verify ST-010 paged recipe writes, ordered flushes, retry, and six views."""
import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from st_common import (ROOT, add_common_args, compile_native, compose_or_verify,
    execute_grafcet, execute_network, read_cfc, read_fbd, read_grafcet,
    roundtrip, run, trace_scenarios, translate, validate_diagrams)

CASE=ROOT/'docs/scripts/st/ST-010'
OUTPUTS=('CmdIssued','FlushedPage','Tx0','Tx1','Tx2','Tx3','FlushBusy','FlushErr','DirtyMask')
PINS=('WriteReq','Page','Offset','Value','FlushReq','WriteFail','ClearReq')
DRIVER=r'''
#include <stdint.h>
#include <stdio.h>
extern uint8_t WriteBtn, WriteValue, FlushBtn, WriteFail, ClearBtn;
extern uint8_t Tx0, Tx1, Tx2, Tx3, FlushBusy, FlushErr, DirtyMask;
extern int32_t PageIndex, ByteIndex, CmdIssued, FlushedPage;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);
int main(void) {
    int w,p,o,v,f,e,c,count;
    while ((count=scanf("%d %d %d %d %d %d %d",&w,&p,&o,&v,&f,&e,&c))==7) {
        WriteBtn=w;PageIndex=p;ByteIndex=o;WriteValue=v;FlushBtn=f;WriteFail=e;ClearBtn=c;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%d,%u,%u,%u,%u,%u,%u,%u\n",CmdIssued,FlushedPage,
          (unsigned)Tx0,(unsigned)Tx1,(unsigned)Tx2,(unsigned)Tx3,
          (unsigned)FlushBusy,(unsigned)FlushErr,(unsigned)DirtyMask);
    }
    return count==EOF ? 0 : 1;
}
'''

def decode(text):
    if text.upper() in ('TRUE','FALSE'): return text.upper()=='TRUE'
    return int(text)

def inputs(row):
    return dict(zip(('WriteBtn','PageIndex','ByteIndex','WriteValue','FlushBtn','WriteFail','ClearBtn'),
        (row['write_btn']=='1',int(row['page_index']),int(row['byte_index']),int(row['write_value']),
         row['flush_btn']=='1',row['write_fail']=='1',row['clear_btn']=='1')))

def tick(pins,memory):
    store=memory.setdefault('store',[0]*8)
    dirty=memory.setdefault('dirty',[False,False])
    retry=memory.setdefault('retry',[False,False])
    write,page,offset,val,flush,fail,clear=(pins[n] for n in PINS)
    cmd=0;outpage=-1;tx=[0]*4;err=False
    if write and 0<=page<2 and 0<=offset<4:
        store[page*4+offset]=val;dirty[page]=True
        memory['active']=page;memory['last']=val
    if clear and 0<=page<2:
        store[page*4:page*4+4]=[0]*4;dirty[page]=retry[page]=False
        cmd=3;outpage=page
    elif (flush or any(retry)) and any(dirty):
        target=0 if retry[0] else 1 if retry[1] else 0 if dirty[0] else 1
        outpage=target;tx=store[target*4:target*4+4]
        cmd=2 if retry[target] else 1
        if fail: err=True;retry[target]=True
        else:dirty[target]=retry[target]=False
    mask=int(dirty[0])+2*int(dirty[1]);busy=any(dirty)
    return {'CmdOut':cmd,'PageOut':outpage,'Byte0':tx[0],'Byte1':tx[1],
            'Byte2':tx[2],'Byte3':tx[3],'Busy':busy,'WriteErr':err,'MaskOut':mask}

def expected(row):
    return tuple(int(row[n]) for n in ('cmd_issued','flushed_page','tx0','tx1','tx2','tx3','flush_busy','flush_err','dirty_mask'))

def expect(label,row,values):
    got=tuple(int(x) for x in values)
    want=expected(row)
    if got!=want:raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")
    if got[0] not in range(4):raise ValueError(f'{label}: unknown write command')

def check_model(scenarios):
    for _,rows in scenarios:
        memory={}
        for row in rows:
            sample=inputs(row)
            pins=dict(zip(PINS,sample.values()))
            result=tick(pins,memory)
            expect('Reference model',row,tuple(result[n] for n in ('CmdOut','PageOut','Byte0','Byte1','Byte2','Byte3','Busy','WriteErr','MaskOut')))
            if bytes(memory['store']).hex().upper()!=row['store_hex']:
                raise ValueError(f"Reference store mismatch at {row['scenario']}/{row['scan']}")
            if (memory.get('active',0),memory.get('last',0),int(result['Busy']))!=(int(row['header_active']),int(row['header_last']),int(row['header_pending'])):
                raise ValueError(f"Reference header mismatch at {row['scenario']}/{row['scan']}")

def check_native(args,source,scenarios,directory):
    exe=compile_native(args.plc,args.cc,[source],DRIVER,directory,'recipe_pages')
    for _,rows in scenarios:
        samples='\n'.join(' '.join(r[x] for x in ('write_btn','page_index','byte_index','write_value','flush_btn','write_fail','clear_btn')) for r in rows)+'\n'
        lines=run([exe],samples).splitlines()
        if len(lines)!=len(rows):raise ValueError('Native scan count mismatch')
        for row,line in zip(rows,lines,strict=True):
            got=tuple(int(x) for x in line.split(','))
            if got!=expected(row):raise ValueError(f"RuSTy: {row['scenario']}/{row['scan']}: {got} != {expected(row)}")

def check_probe(dendri,directory):
    text=(CASE/'st/probe_sfc_output_binding.txt').read_text()
    probe=directory/'probe_sfc_output_binding.sfc';probe.write_text(text)
    result=subprocess.run([str(dendri),'roundtrip','--lang','sfc',str(probe)],cwd=ROOT,text=True,capture_output=True)
    if result.returncode==0 or 'unexpected token `Gt`' not in result.stdout+result.stderr:
        raise ValueError('SFC output binding probe did not reproduce parser boundary')

def main():
    args=add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source=compose_or_verify(CASE,('recipe-pages',),CASE/'st/recipe-pages.st',args.compose)
    if args.compose:return
    scenarios=trace_scenarios(CASE/'trace.csv')
    count=sum(len(rows) for _,rows in scenarios)
    check_model(scenarios)
    fbd=CASE/'fbd/recipe-pages.xml';cfc=CASE/'cfc/recipe-pages.drawio';graf=CASE/'grafcet/recipe-pages.drawio'
    validate_diagrams(args,fbd,cfc,graf)
    for lang,path in [('st',source),('ladder',CASE/'ld/recipe-pages.ladder'),('sfc',CASE/'sfc/recipe-pages.sfc')]:
        print(roundtrip(args.dendri.resolve(),lang,path),flush=True)
    ld_text=translate(args.dendri.resolve(),'ladder','st',CASE/'ld/recipe-pages.ladder')
    with TemporaryDirectory(prefix='st-010-') as name:
        directory=Path(name);ld=directory/'ld_as_st.st';ld.write_text(ld_text,encoding='utf-8')
        print(roundtrip(args.dendri.resolve(),'st',ld),flush=True)
        check_native(args,source,scenarios,directory)
        print(f'ST/RuSTy: page commands and bytes match {count} scans')
        callback=lambda kind,pins,memory:tick(pins,memory)
        execute_network('FBD',read_fbd(fbd,decode),scenarios,inputs,expect,OUTPUTS,decode,
            function_blocks={'PageManager':callback})
        print(f'FBD: PLCopen FB ports match {count} scans')
        execute_network('CFC',read_cfc(cfc,decode),scenarios,inputs,expect,OUTPUTS,decode,
            function_blocks={'PageManager':callback})
        print(f'CFC: editable FB instance matches {count} scans')
        def make_helpers(state,sample):
            def step():
                pins=dict(zip(PINS,sample.values()))
                outputs=tick(pins,state)
                state.update(dict(zip(OUTPUTS,outputs.values())))
                return 0
            return {'Tick':step}
        execute_grafcet(read_grafcet(graf),scenarios,inputs,expect,OUTPUTS,
            initial_state={n:0 for n in OUTPUTS},helpers_factory=make_helpers)
        print(f'GRAFCET: stable situations match {count} scans')
        check_probe(args.dendri.resolve(),directory)
    print('SFC output-binding parser boundary verified')

if __name__=='__main__':
    try:main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
