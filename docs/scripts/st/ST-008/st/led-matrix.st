FUNCTION PackRow : BYTE
    VAR_INPUT
        HiNib : BYTE;
        LoNib : BYTE;
    END_VAR
    PackRow := BIT_OR(BIT_AND(SHL(HiNib, UINT#4), BYTE#16#F0), BIT_AND(LoNib, BYTE#16#0F));
END_FUNCTION

FUNCTION RotLeft8 : BYTE
    VAR_INPUT
        Val : BYTE;
    END_VAR
    RotLeft8 := BIT_OR(BIT_AND(SHL(Val, UINT#1), BYTE#16#FE), BIT_AND(SHR(Val, UINT#7), BYTE#16#01));
END_FUNCTION

FUNCTION RotRight8 : BYTE
    VAR_INPUT
        Val : BYTE;
    END_VAR
    RotRight8 := BIT_OR(BIT_AND(SHR(Val, UINT#1), BYTE#16#7F), BIT_AND(SHL(Val, UINT#7), BYTE#16#80));
END_FUNCTION

FUNCTION ApplyRotate : BYTE
    VAR_INPUT
        Val : BYTE;
        Mode : DINT;
    END_VAR
    VAR
        Result : BYTE := BYTE#16#00;
    END_VAR
    CASE Mode OF
        1: Result := RotLeft8(Val);
        2: Result := RotRight8(Val);
    ELSE
        Result := Val;
    END_CASE;
    ApplyRotate := Result;
END_FUNCTION

FUNCTION PackSpiWord : WORD
    VAR_INPUT
        Addr : BYTE;
        Mask : BYTE;
    END_VAR
    PackSpiWord := UINT_TO_WORD(WORD_TO_UINT(SHL(BYTE_TO_WORD(Addr), UINT#8)) + BYTE_TO_UINT(Mask));
END_FUNCTION

FUNCTION ExtractTxAddr : BYTE
    VAR_INPUT
        WordVal : WORD;
    END_VAR
    ExtractTxAddr := WORD_TO_BYTE(SHR(WordVal, UINT#8));
END_FUNCTION

FUNCTION ExtractTxMask : BYTE
    VAR_INPUT
        WordVal : WORD;
    END_VAR
    ExtractTxMask := WORD_TO_BYTE(WordVal);
END_FUNCTION

FUNCTION IsValidDigit : BOOL
    VAR_INPUT
        Candidate : DINT;
    END_VAR
    IsValidDigit := (Candidate >= DINT#0) AND (Candidate <= DINT#9);
END_FUNCTION

FUNCTION NextPendingDigit : DINT
    VAR_INPUT
        Candidate : DINT;
        PrevPending : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF IsValidDigit(Candidate) THEN
        Result := Candidate;
    ELSE
        Result := PrevPending;
    END_IF;
    NextPendingDigit := Result;
END_FUNCTION

FUNCTION SelectDint : DINT
    VAR_INPUT
        Gate : BOOL;
        WhenFalse : DINT;
        WhenTrue : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF Gate THEN
        Result := WhenTrue;
    ELSE
        Result := WhenFalse;
    END_IF;
    SelectDint := Result;
END_FUNCTION

FUNCTION AdvanceNextRow : DINT
    VAR_INPUT
        RowIdx : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF RowIdx < DINT#7 THEN
        Result := RowIdx + DINT#1;
    END_IF;
    AdvanceNextRow := Result;
END_FUNCTION

FUNCTION CalcFrameCount : DINT
    VAR_INPUT
        RowIdx : DINT;
        PrevFrames : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF RowIdx = DINT#7 THEN
        Result := PrevFrames + DINT#1;
    ELSE
        Result := PrevFrames;
    END_IF;
    CalcFrameCount := Result;
END_FUNCTION

FUNCTION GlyphRow : BYTE
    VAR_INPUT
        DigitIdx : DINT;
        RowPos : DINT;
    END_VAR
    VAR
        Result : BYTE := BYTE#16#00;
    END_VAR
    CASE DigitIdx OF
        0:
            CASE RowPos OF
                0: Result := PackRow(BYTE#16#03, BYTE#16#0C);
                1: Result := BYTE#16#66;
                2: Result := BYTE#16#6E;
                3: Result := BYTE#16#76;
                4: Result := BYTE#16#66;
                5: Result := BYTE#16#66;
                6: Result := PackRow(BYTE#16#03, BYTE#16#0C);
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        1:
            CASE RowPos OF
                0: Result := BYTE#16#18;
                1: Result := BYTE#16#38;
                2: Result := BYTE#16#18;
                3: Result := BYTE#16#18;
                4: Result := BYTE#16#18;
                5: Result := BYTE#16#18;
                6: Result := BYTE#16#7E;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        2:
            CASE RowPos OF
                0: Result := BYTE#16#3C;
                1: Result := BYTE#16#66;
                2: Result := BYTE#16#06;
                3: Result := BYTE#16#1C;
                4: Result := BYTE#16#30;
                5: Result := BYTE#16#60;
                6: Result := BYTE#16#7E;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        3:
            CASE RowPos OF
                0: Result := BYTE#16#3C;
                1: Result := BYTE#16#66;
                2: Result := BYTE#16#06;
                3: Result := BYTE#16#1C;
                4: Result := BYTE#16#06;
                5: Result := BYTE#16#66;
                6: Result := BYTE#16#3C;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        4:
            CASE RowPos OF
                0: Result := BYTE#16#0C;
                1: Result := BYTE#16#1C;
                2: Result := BYTE#16#3C;
                3: Result := BYTE#16#6C;
                4: Result := BYTE#16#7E;
                5: Result := BYTE#16#0C;
                6: Result := BYTE#16#0C;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        5:
            CASE RowPos OF
                0: Result := BYTE#16#7E;
                1: Result := BYTE#16#60;
                2: Result := BYTE#16#7C;
                3: Result := BYTE#16#06;
                4: Result := BYTE#16#06;
                5: Result := BYTE#16#66;
                6: Result := BYTE#16#3C;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        6:
            CASE RowPos OF
                0: Result := BYTE#16#3C;
                1: Result := BYTE#16#60;
                2: Result := BYTE#16#7C;
                3: Result := BYTE#16#66;
                4: Result := BYTE#16#66;
                5: Result := BYTE#16#66;
                6: Result := BYTE#16#3C;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        7:
            CASE RowPos OF
                0: Result := BYTE#16#7E;
                1: Result := BYTE#16#06;
                2: Result := BYTE#16#0C;
                3: Result := BYTE#16#18;
                4: Result := BYTE#16#30;
                5: Result := BYTE#16#30;
                6: Result := BYTE#16#30;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        8:
            CASE RowPos OF
                0: Result := BYTE#16#3C;
                1: Result := BYTE#16#66;
                2: Result := BYTE#16#66;
                3: Result := BYTE#16#3C;
                4: Result := BYTE#16#66;
                5: Result := BYTE#16#66;
                6: Result := BYTE#16#3C;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
        9:
            CASE RowPos OF
                0: Result := PackRow(BYTE#16#03, BYTE#16#0C);
                1: Result := BYTE#16#66;
                2: Result := BYTE#16#66;
                3: Result := BYTE#16#3E;
                4: Result := BYTE#16#06;
                5: Result := BYTE#16#0C;
                6: Result := BYTE#16#38;
            ELSE
                Result := BYTE#16#00;
            END_CASE;
    ELSE
        Result := BYTE#16#00;
    END_CASE;
    GlyphRow := Result;
END_FUNCTION

FUNCTION ShouldEmitRow : BOOL
    VAR_INPUT
        En : BOOL;
        WasEn : BOOL;
        NowTime : TIME;
        PrevRowTime : TIME;
    END_VAR
    VAR CONSTANT
        RowPeriod : TIME := T#2ms;
    END_VAR
    ShouldEmitRow := En AND ((NOT WasEn) OR ((NowTime - PrevRowTime) >= RowPeriod));
END_FUNCTION

FUNCTION CalcRowToEmit : DINT
    VAR_INPUT
        WasEn : BOOL;
        PrevNextRow : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF WasEn THEN
        Result := PrevNextRow;
    END_IF;
    CalcRowToEmit := Result;
END_FUNCTION

FUNCTION NextActiveDigit : DINT
    VAR_INPUT
        En : BOOL;
        Emit : BOOL;
        RowToEmit : DINT;
        Pending : DINT;
        PrevActive : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF (NOT En) OR (Emit AND (RowToEmit = DINT#0)) THEN
        Result := Pending;
    ELSE
        Result := PrevActive;
    END_IF;
    NextActiveDigit := Result;
END_FUNCTION

FUNCTION NextRowIndex : DINT
    VAR_INPUT
        En : BOOL;
        Emit : BOOL;
        RowToEmit : DINT;
        PrevRow : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF En THEN
        IF Emit THEN
            Result := RowToEmit;
        ELSE
            Result := PrevRow;
        END_IF;
    END_IF;
    NextRowIndex := Result;
END_FUNCTION

FUNCTION NextSpiWord : WORD
    VAR_INPUT
        En : BOOL;
        Emit : BOOL;
        PrevWord : WORD;
        ActiveDig : DINT;
        RowToEmit : DINT;
        Mode : DINT;
    END_VAR
    VAR
        Addr : BYTE;
        Mask : BYTE;
        Result : WORD := WORD#16#0000;
    END_VAR
    IF En THEN
        IF Emit THEN
            Addr := UINT_TO_BYTE(DINT_TO_UINT(RowToEmit + DINT#1));
            Mask := ApplyRotate(GlyphRow(ActiveDig, RowToEmit), Mode);
            Result := PackSpiWord(Addr, Mask);
        ELSE
            Result := PrevWord;
        END_IF;
    END_IF;
    NextSpiWord := Result;
END_FUNCTION

FUNCTION NextLastRowTime : TIME
    VAR_INPUT
        En : BOOL;
        Emit : BOOL;
        NowTime : TIME;
        PrevTime : TIME;
    END_VAR
    VAR
        Result : TIME := T#0ms;
    END_VAR
    IF (NOT En) OR Emit THEN
        Result := NowTime;
    ELSE
        Result := PrevTime;
    END_IF;
    NextLastRowTime := Result;
END_FUNCTION

FUNCTION NextFrameCount : DINT
    VAR_INPUT
        En : BOOL;
        Emit : BOOL;
        RowToEmit : DINT;
        PrevFrames : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF En THEN
        IF Emit THEN
            Result := CalcFrameCount(RowToEmit, PrevFrames);
        ELSE
            Result := PrevFrames;
        END_IF;
    END_IF;
    NextFrameCount := Result;
END_FUNCTION

FUNCTION NextRowCursor : DINT
    VAR_INPUT
        En : BOOL;
        Emit : BOOL;
        RowToEmit : DINT;
        PrevNext : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF En THEN
        IF Emit THEN
            Result := AdvanceNextRow(RowToEmit);
        ELSE
            Result := PrevNext;
        END_IF;
    END_IF;
    NextRowCursor := Result;
END_FUNCTION

(* Logical I/O and SPI 8x8 framebuffer for ST-008 loading-bay matrix panel. *)
VAR_GLOBAL
    Enable : BOOL := FALSE;
    RequestedDigit : DINT := DINT#9;
    RotateMode : DINT := DINT#0;
    Now : TIME := T#0ms;

    SpiValid : BOOL := FALSE;
    ActiveDigit : DINT := DINT#9;
    RowIndex : DINT := DINT#0;
    TxAddr : BYTE := BYTE#16#00;
    TxMask : BYTE := BYTE#16#00;
    SpiWord : WORD := WORD#16#0000;
    InvalidDigit : BOOL := FALSE;
    FrameCount : DINT := DINT#0;

    FrameBuf : ARRAY[0..7] OF BYTE;
    WasEnabled : BOOL := FALSE;
    PendingDigit : DINT := DINT#9;
    NextRow : DINT := DINT#0;
    LastRowTime : TIME := T#0ms;
END_VAR

PROGRAM OB_MAIN
    VAR CONSTANT
        RowPeriod : TIME := T#2ms;
    END_VAR
    VAR
        Idx : DINT := DINT#0;
        RawAddr : BYTE := BYTE#16#00;
        RawMask : BYTE := BYTE#16#00;
    END_VAR
    (* Latch requested digit only when valid; reject out-of-range digits immediately. *)
    InvalidDigit := NOT IsValidDigit(RequestedDigit);
    PendingDigit := NextPendingDigit(RequestedDigit, PendingDigit);

    IF NOT Enable THEN
        WasEnabled := FALSE;
        SpiValid := FALSE;
        RowIndex := DINT#0;
        NextRow := DINT#0;
        TxAddr := BYTE#16#00;
        TxMask := BYTE#16#00;
        SpiWord := WORD#16#0000;
        FrameCount := DINT#0;
        LastRowTime := Now;
        ActiveDigit := PendingDigit;
    ELSE
        IF (NOT WasEnabled) OR ((Now - LastRowTime) >= RowPeriod) THEN
            IF NOT WasEnabled THEN
                WasEnabled := TRUE;
                NextRow := DINT#0;
            END_IF;

            // Latch a new digit strictly at frame boundary (NextRow = 0) to prevent tearing.
            IF NextRow = DINT#0 THEN
                ActiveDigit := PendingDigit;
                FOR Idx := 0 TO 7 DO
                    FrameBuf[Idx] := GlyphRow(ActiveDigit, Idx);
                END_FOR;
            END_IF;

            RowIndex := NextRow;
            RawAddr := UINT_TO_BYTE(DINT_TO_UINT(RowIndex + DINT#1));
            RawMask := ApplyRotate(FrameBuf[RowIndex], RotateMode);
            SpiWord := PackSpiWord(RawAddr, RawMask);
            TxAddr := ExtractTxAddr(SpiWord);
            TxMask := ExtractTxMask(SpiWord);
            SpiValid := TRUE;
            LastRowTime := Now;
            FrameCount := CalcFrameCount(RowIndex, FrameCount);
            NextRow := AdvanceNextRow(RowIndex);
        ELSE
            SpiValid := FALSE;
        END_IF;
    END_IF;
END_PROGRAM
