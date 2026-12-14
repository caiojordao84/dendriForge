#!/usr/bin/env python3
"""Verify ST-009 packet framing, Unicode truncation, and six editable views."""
import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from st_common import (ROOT, add_common_args, compile_native, compose_or_verify,
    execute_grafcet, execute_network, read_cfc, read_fbd, read_grafcet,
    roundtrip, run, stdlib_flags, trace_scenarios, translate, validate_diagrams)

CASE = ROOT / 'docs/scripts/st/ST-009'
OUTPUTS = ('Sent','OutDest','Truncated','Payload','ByteLen','FirstByte','LastByte')

NATIVE_STRINGS = """\
FUNCTION STR_LEN : DINT
VAR_INPUT S : STRING[255]; END_VAR
    STR_LEN := LEN(S);
END_FUNCTION
FUNCTION STR_CHAR_AT : STRING[255]
VAR_INPUT S : STRING[255]; IDX : DINT; END_VAR
    STR_CHAR_AT := '';
    IF (IDX >= 0) AND (IDX < LEN(S)) THEN STR_CHAR_AT := MID(S, 1, IDX + 1); END_IF;
END_FUNCTION
{external}
FUNCTION UTF8_ORD : DINT
VAR_INPUT {ref} S : STRING[255]; END_VAR
END_FUNCTION
FUNCTION STR_ORD : DINT
VAR_INPUT S : STRING[255]; END_VAR
    STR_ORD := UTF8_ORD(S);
END_FUNCTION
FUNCTION Utf8WidthNative : DINT
VAR_INPUT S : STRING[255]; END_VAR
VAR_TEMP C : DINT; END_VAR
    C := STR_ORD(S);
    Utf8WidthNative := 1;
    IF C >= 65536 THEN Utf8WidthNative := 4;
    ELSIF C >= 2048 THEN Utf8WidthNative := 3;
    ELSIF C >= 128 THEN Utf8WidthNative := 2;
    END_IF;
END_FUNCTION
FUNCTION STR_CONCAT : STRING[255]
VAR_INPUT A : STRING[255]; B : STRING[255]; END_VAR
VAR_TEMP I : DINT; Used : DINT; Ch : STRING[4]; Result : STRING[255]; Full : BOOL; END_VAR
    Used := 0; Result := ''; Full := FALSE;
    FOR I := 0 TO LEN(A)-1 DO
        Ch := MID(A, 1, I+1);
        IF Used + Utf8WidthNative(Ch) > 255 THEN Full := TRUE; EXIT; END_IF;
        Result := CONCAT(Result, Ch);
        Used := Used + Utf8WidthNative(Ch);
    END_FOR;
    IF NOT Full THEN
    FOR I := 0 TO LEN(B)-1 DO
        Ch := MID(B, 1, I+1);
        IF Used + Utf8WidthNative(Ch) > 255 THEN EXIT; END_IF;
        Result := CONCAT(Result, Ch);
        Used := Used + Utf8WidthNative(Ch);
    END_FOR;
    END_IF;
    STR_CONCAT := Result;
END_FUNCTION
FUNCTION INT_TO_STR_PAD : STRING[255]
VAR_INPUT VAL : DINT; WIDTH : DINT; END_VAR
VAR_TEMP S : STRING[255]; I : DINT; Target : DINT; END_VAR
    S := DINT_TO_STRING(VAL);
    Target := WIDTH;
    IF Target < 0 THEN Target := 0; END_IF;
    IF Target > 255 THEN Target := 255; END_IF;
    IF Target > LEN(S) THEN
        FOR I := 1 TO Target - LEN(S) DO S := CONCAT(' ', S); END_FOR;
    END_IF;
    INT_TO_STR_PAD := S;
END_FUNCTION
"""

DRIVER = r'''
#include <stdint.h>
#include <stdio.h>
#include <string.h>
extern uint8_t Send, Sent, Truncated, FirstByte, LastByte;
extern int32_t Dest, Align, ChannelVal, OutDest, ByteLen;
extern char LabelText[], Payload[], OB_MAIN_instance[];
extern void OB_MAIN(void *instance);
int32_t UTF8_ORD(const char *s) {
    const unsigned char *p=(const unsigned char *)s;
    if (!p[0]) return 0;
    if (p[0]<0x80) return p[0];
    if (p[0]<0xE0) return ((p[0]&31)<<6)|(p[1]&63);
    if (p[0]<0xF0) return ((p[0]&15)<<12)|((p[1]&63)<<6)|(p[2]&63);
    return ((p[0]&7)<<18)|((p[1]&63)<<12)|((p[2]&63)<<6)|(p[3]&63);
}
static int nibble(char c) { return c <= '9' ? c-'0' : c <= 'F' ? c-'A'+10 : c-'a'+10; }
int main(void) {
    int send, dest, align, channel, count;
    char hex[128];
    while ((count=scanf("%d %d %d %d %127s",&send,&dest,&align,&channel,hex))==5) {
        Send=send; Dest=dest; Align=align; ChannelVal=channel;
        memset(LabelText,0,33);
        if (strcmp(hex,"-")!=0) {
            size_t n=strlen(hex)/2;
            if (n>32) return 2;
            for (size_t i=0;i<n;i++) LabelText[i]=(char)(nibble(hex[2*i])*16+nibble(hex[2*i+1]));
        }
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%d,%u,",(unsigned)Sent,OutDest,(unsigned)Truncated);
        for (int i=0;i<ByteLen;i++) printf("%02X",(unsigned char)Payload[i]);
        printf(",%d,%u,%u\n",ByteLen,(unsigned)FirstByte,(unsigned)LastByte);
    }
    return count==EOF ? 0 : 1;
}
'''

def raw_label(text, channel):
    return f'CH{channel:>2}:'+text

def fit_label(text, channel, align):
    raw=raw_label(text,channel)
    result=''
    for char in raw:
        if len((result+char).encode('utf-8'))>16: break
        result+=char
    width=len(result.encode('utf-8'))
    if align==1: result=' '*((16-width)//2)+result
    elif align==2: result=' '*(16-width)+result
    return result

def pack_frame(send,dest,align,text,channel):
    return (('P:' if dest==1 else 'O:')+fit_label(text,channel,align)+'\r\n') if send else ''

def model(row):
    send=int(row['send']); dest=int(row['dest']); align=int(row['align'])
    text=row['label_text']; channel=int(row['channel_val'])
    payload=pack_frame(send,dest,align,text,channel)
    data=payload.encode('utf-8')
    return (send,int(dest==1) if send else 0,
            int(len(raw_label(text,channel).encode('utf-8'))>16) if send else 0,
            payload,len(data),data[0] if data else 0,data[-1] if data else 0)

def expect(label,row,values):
    sent,dest,trunc,payload,length,first,last=values
    got=(int(bool(sent)),int(dest),int(bool(trunc)),str(payload).encode('utf-8').hex().upper(),int(length),int(first),int(last))
    want=(int(row['sent']),int(row['out_dest']),int(row['truncated']),row['payload_hex'],int(row['byte_len']),int(row['first_byte']),int(row['last_byte']))
    if got!=want: raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")
    if got[0] and (not payload.endswith('\r\n') or len(payload.encode('utf-8'))!=got[4]):
        raise ValueError(f'{label}: packet CR/LF or byte length mismatch')

def decode(value):
    if value.upper() in ('TRUE','FALSE'): return value.upper()=='TRUE'
    if value in ('',"''",'""'): return ''
    return int(value)

def inputs(row):
    return {'Send':row['send']=='1','Dest':int(row['dest']),'Align':int(row['align']),
            'LabelText':row['label_text'],'ChannelVal':int(row['channel_val'])}

FUNCTIONS={'NormDest':lambda en,dest: int(bool(en) and dest==1),
    'TruncOnSend':lambda en,text,ch: bool(en) and len(raw_label(text,ch).encode())>16,
    'PackFrame':pack_frame,'Utf8Bytes':lambda s:len(s.encode('utf-8')),
    'HeaderByte':lambda en,dest: (80 if dest==1 else 79) if en else 0,
    'TailByte':lambda en: 10 if en else 0}
SIGNATURES={'NormDest':('Enabled','Destination'),
    'TruncOnSend':('Enabled','Text','Channel'),
    'PackFrame':('Enabled','Destination','Alignment','Text','Channel'),
    'Utf8Bytes':('S',),'HeaderByte':('Enabled','Destination'),'TailByte':('Enabled',)}

def check_native(args,source,scenarios,directory,includes,lib):
    text=source.read_text().replace('USING std.iec.string;','')
    native=directory/'native.st'; native.write_text(text,encoding='utf-8')
    helpers=directory/'string_helpers.st'; helpers.write_text(NATIVE_STRINGS,encoding='utf-8')
    extra=[part for name in ('string_functions','string_conversion','to_string_conversions')
           for part in ('-i',args.stdlib.resolve()/f'include/{name}.st')]
    exe=compile_native(args.plc,args.cc,[native,helpers],DRIVER,directory,'label_printer',
                       [*includes,*extra],lib/'libiec61131std.a')
    for _,rows in scenarios:
        samples='\n'.join(f"{r['send']} {r['dest']} {r['align']} {r['channel_val']} {r['label_text'].encode().hex() or '-'}" for r in rows)+'\n'
        lines=run([exe],samples).splitlines()
        if len(lines)!=len(rows): raise ValueError('Native scan count mismatch')
        for row,line in zip(rows,lines,strict=True):
            got=line.split(',')
            want=[row[x] for x in ('sent','out_dest','truncated','payload_hex','byte_len','first_byte','last_byte')]
            if [x.upper() if i==3 else x for i,x in enumerate(got)]!=want:
                raise ValueError(f"RuSTy: {row['scenario']}/{row['scan']}: {got} != {want}")

def check_probe(dendri,plc):
    probe=CASE/'st/probe_wstring.st'
    out=subprocess.run([str(dendri),'roundtrip','--lang','st',str(probe)],cwd=ROOT,capture_output=True,text=True)
    if out.returncode==0 or 'ERR_UNKNOWN_TYPE' not in out.stdout+out.stderr:
        raise ValueError('WSTRING boundary probe no longer rejects as expected')
    run([plc,'--check',probe])

def main():
    args=add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source=compose_or_verify(CASE,('label-printer',),CASE/'st/label-printer.st',args.compose)
    if args.compose: return
    scenarios=trace_scenarios(CASE/'trace.csv')
    count=sum(len(rows) for _,rows in scenarios)
    for _,rows in scenarios:
        for row in rows: expect('Reference model',row,model(row))
    fbd=CASE/'fbd/label-printer.xml';cfc=CASE/'cfc/label-printer.drawio';graf=CASE/'grafcet/label-printer.drawio'
    validate_diagrams(args,fbd,cfc,graf)
    for lang,path in [('st',source),('ladder',CASE/'ld/label-printer.ladder'),('sfc',CASE/'sfc/label-printer.sfc')]:
        print(roundtrip(args.dendri.resolve(),lang,path),flush=True)
    ld_text=translate(args.dendri.resolve(),'ladder','st',CASE/'ld/label-printer.ladder')
    with TemporaryDirectory(prefix='st-009-') as name:
        directory=Path(name); ld=directory/'ld_as_st.st';ld.write_text(ld_text,encoding='utf-8')
        print(roundtrip(args.dendri.resolve(),'st',ld),flush=True)
        includes,lib=stdlib_flags(args)
        check_native(args,source,scenarios,directory,includes,lib)
        print(f'ST/RuSTy: exact packets match {count} scans')
        execute_network('FBD',read_fbd(fbd,decode),scenarios,inputs,expect,OUTPUTS,decode,
                        functions=FUNCTIONS,signatures=SIGNATURES)
        print(f'FBD: PLCopen connections match {count} scans')
        execute_network('CFC',read_cfc(cfc,decode),scenarios,inputs,expect,OUTPUTS,decode,
                        functions=FUNCTIONS,signatures=SIGNATURES)
        print(f'CFC: editable network matches {count} scans')
        execute_grafcet(read_grafcet(graf),scenarios,inputs,expect,OUTPUTS,
            initial_state=dict(zip(OUTPUTS,(False,0,False,'',0,0,0))),
            helpers_factory=lambda _state,_sample:FUNCTIONS)
        print(f'GRAFCET: stable situations match {count} scans')
    check_probe(args.dendri.resolve(),args.plc)
    print('WSTRING boundary probe verified')

if __name__=='__main__':
    try: main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
