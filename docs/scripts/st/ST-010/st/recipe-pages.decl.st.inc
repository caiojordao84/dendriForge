TYPE
    PageHeader : STRUCT
        ActivePage : DINT;
        PendingDirty : BOOL;
        LastVal : BYTE;
    END_STRUCT;
END_TYPE

FUNCTION AdvanceRecipe : DINT
VAR_INPUT
    WriteReq : BOOL;
    Page : DINT;
    Offset : DINT;
    Value : BYTE;
    FlushReq : BOOL;
    WriteFail : BOOL;
    ClearReq : BOOL;
END_VAR
VAR_TEMP Index : DINT; TargetPage : DINT; END_VAR
    IF NOT Processed THEN
        Processed := TRUE;
        CmdIssued := 0;
        FlushedPage := -1;
        Tx0 := BYTE#16#00;
        Tx1 := BYTE#16#00;
        Tx2 := BYTE#16#00;
        Tx3 := BYTE#16#00;
        FlushErr := FALSE;
        IF WriteReq AND (Page >= 0) AND (Page < 2) AND (Offset >= 0) AND (Offset < 4) THEN
            Index := Page * 4 + Offset;
            Store[Index] := Value;
            Header.ActivePage := Page;
            Header.LastVal := Value;
            IF Page = 0 THEN Dirty0 := TRUE; ELSE Dirty1 := TRUE; END_IF;
        END_IF;
        IF ClearReq AND (Page >= 0) AND (Page < 2) THEN
            Index := Page * 4;
            Store[Index] := BYTE#16#00;
            Store[Index + 1] := BYTE#16#00;
            Store[Index + 2] := BYTE#16#00;
            Store[Index + 3] := BYTE#16#00;
            IF Page = 0 THEN Dirty0 := FALSE; Retry0 := FALSE;
            ELSE Dirty1 := FALSE; Retry1 := FALSE;
            END_IF;
            CmdIssued := 3;
            FlushedPage := Page;
        ELSIF (FlushReq OR Retry0 OR Retry1) AND (Dirty0 OR Dirty1) THEN
            TargetPage := 0;
            IF Retry0 THEN TargetPage := 0;
            ELSIF Retry1 THEN TargetPage := 1;
            ELSIF NOT Dirty0 THEN TargetPage := 1;
            END_IF;
            FlushedPage := TargetPage;
            Index := TargetPage * 4;
            Tx0 := Store[Index];
            Tx1 := Store[Index + 1];
            Tx2 := Store[Index + 2];
            Tx3 := Store[Index + 3];
            CmdIssued := 1;
            IF ((TargetPage = 0) AND Retry0) OR ((TargetPage = 1) AND Retry1) THEN CmdIssued := 2; END_IF;
            IF WriteFail THEN
                FlushErr := TRUE;
                IF TargetPage = 0 THEN Retry0 := TRUE; ELSE Retry1 := TRUE; END_IF;
            ELSE
                IF TargetPage = 0 THEN Dirty0 := FALSE; Retry0 := FALSE;
                ELSE Dirty1 := FALSE; Retry1 := FALSE;
                END_IF;
            END_IF;
        END_IF;
        DirtyMask := BYTE#16#00;
        IF Dirty0 AND Dirty1 THEN DirtyMask := BYTE#16#03;
        ELSIF Dirty0 THEN DirtyMask := BYTE#16#01;
        ELSIF Dirty1 THEN DirtyMask := BYTE#16#02;
        END_IF;
        FlushBusy := Dirty0 OR Dirty1;
        Header.PendingDirty := FlushBusy;
    END_IF;
    AdvanceRecipe := CmdIssued;
END_FUNCTION

FUNCTION_BLOCK PageManager
VAR_INPUT
    WriteReq : BOOL;
    Page : DINT;
    Offset : DINT;
    Value : BYTE;
    FlushReq : BOOL;
    WriteFail : BOOL;
    ClearReq : BOOL;
END_VAR
VAR_OUTPUT
    CmdOut : DINT;
    PageOut : DINT;
    Byte0 : BYTE;
    Byte1 : BYTE;
    Byte2 : BYTE;
    Byte3 : BYTE;
    Busy : BOOL;
    WriteErr : BOOL;
    MaskOut : BYTE;
END_VAR
VAR_TEMP
    Index : DINT;
    TargetPage : DINT;
END_VAR
