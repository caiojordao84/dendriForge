    CmdOut := AdvanceRecipe(WriteReq, Page, Offset, Value, FlushReq, WriteFail, ClearReq);
    PageOut := FlushedPage;
    Byte0 := Tx0;
    Byte1 := Tx1;
    Byte2 := Tx2;
    Byte3 := Tx3;
    Busy := FlushBusy;
    WriteErr := FlushErr;
    MaskOut := DirtyMask;
END_FUNCTION_BLOCK

VAR_GLOBAL
    WriteBtn : BOOL := FALSE;
    PageIndex : DINT := DINT#0;
    ByteIndex : DINT := DINT#0;
    WriteValue : BYTE := BYTE#16#00;
    FlushBtn : BOOL := FALSE;
    WriteFail : BOOL := FALSE;
    ClearBtn : BOOL := FALSE;
    CmdIssued : DINT := DINT#0;
    FlushedPage : DINT := DINT#-1;
    Tx0 : BYTE := BYTE#16#00;
    Tx1 : BYTE := BYTE#16#00;
    Tx2 : BYTE := BYTE#16#00;
    Tx3 : BYTE := BYTE#16#00;
    FlushBusy : BOOL := FALSE;
    FlushErr : BOOL := FALSE;
    DirtyMask : BYTE := BYTE#16#00;
    Processed : BOOL := FALSE;
    Store : ARRAY[0..7] OF BYTE;
    Dirty0 : BOOL := FALSE;
    Dirty1 : BOOL := FALSE;
    Retry0 : BOOL := FALSE;
    Retry1 : BOOL := FALSE;
    Header : PageHeader;
    Mgr : PageManager;
END_VAR

PROGRAM OB_MAIN
    Processed := FALSE;
    Mgr(WriteReq := WriteBtn, Page := PageIndex, Offset := ByteIndex,
        Value := WriteValue, FlushReq := FlushBtn, WriteFail := WriteFail,
        ClearReq := ClearBtn, CmdOut => CmdIssued, PageOut => FlushedPage,
        Byte0 => Tx0, Byte1 => Tx1, Byte2 => Tx2, Byte3 => Tx3,
        Busy => FlushBusy, WriteErr => FlushErr, MaskOut => DirtyMask);
    CmdIssued := AdvanceRecipe(WriteBtn, PageIndex, ByteIndex, WriteValue,
                               FlushBtn, WriteFail, ClearBtn);
END_PROGRAM
