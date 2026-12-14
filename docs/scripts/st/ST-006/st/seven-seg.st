FUNCTION ClampDisplay : DINT
    VAR_INPUT
        Candidate : DINT;
    END_VAR
    VAR CONSTANT
        MinVal : DINT := DINT#0;
        MaxVal : DINT := DINT#9999;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF Candidate < MinVal THEN
        Result := MinVal;
    ELSIF Candidate > MaxVal THEN
        Result := MaxVal;
    ELSE
        Result := Candidate;
    END_IF;
    ClampDisplay := Result;
END_FUNCTION

FUNCTION CalcOutOfRange : BOOL
    VAR_INPUT
        En : BOOL;
        Candidate : DINT;
    END_VAR
    CalcOutOfRange := En AND ((Candidate < DINT#0) OR (Candidate > DINT#9999));
END_FUNCTION

FUNCTION ExtractDigit : DINT
    VAR_INPUT
        Candidate : DINT;
        Pos : DINT;
    END_VAR
    VAR
        Clamped : DINT;
        Result : DINT := DINT#0;
    END_VAR
    Clamped := ClampDisplay(Candidate);
    CASE Pos OF
        0: Result := (Clamped / DINT#1000) MOD DINT#10;
        1: Result := (Clamped / DINT#100) MOD DINT#10;
        2: Result := (Clamped / DINT#10) MOD DINT#10;
        3: Result := Clamped MOD DINT#10;
    ELSE
        Result := DINT#0;
    END_CASE;
    ExtractDigit := Result;
END_FUNCTION

FUNCTION CalcCurrentGlyph : DINT
    VAR_INPUT
        En : BOOL;
        Candidate : DINT;
        DigitIdx : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF En THEN
        Result := ExtractDigit(Candidate, DigitIdx);
    END_IF;
    CalcCurrentGlyph := Result;
END_FUNCTION

FUNCTION BuildSegmentMask : BYTE
    VAR_INPUT
        RawMask : BYTE;
        ShowDp : BOOL;
        ToggleDp : BOOL;
        Invert : BOOL;
    END_VAR
    VAR CONSTANT
        DpMask : BYTE := BYTE#16#80;
        FullMask : BYTE := BYTE#16#FF;
    END_VAR
    VAR
        Mask : BYTE;
    END_VAR
    Mask := RawMask;
    IF ShowDp THEN
        Mask := BIT_OR(Mask, DpMask);
    END_IF;
    IF ToggleDp THEN
        Mask := BIT_XOR(Mask, DpMask);
    END_IF;
    IF Invert THEN
        Mask := BIT_AND(BIT_NOT(Mask), FullMask);
    END_IF;
    BuildSegmentMask := Mask;
END_FUNCTION

FUNCTION BlankSegmentMask : BYTE
    VAR_INPUT
        Invert : BOOL;
    END_VAR
    VAR
        Result : BYTE := BYTE#16#00;
    END_VAR
    IF Invert THEN
        Result := BYTE#16#FF;
    END_IF;
    BlankSegmentMask := Result;
END_FUNCTION

FUNCTION CalcSegmentOut : BYTE
    VAR_INPUT
        En : BOOL;
        Invert : BOOL;
        RawMask : BYTE;
        DpPos : DINT;
        DigitIdx : DINT;
        HbState : BOOL;
    END_VAR
    VAR
        Result : BYTE := BYTE#16#00;
    END_VAR
    IF En THEN
        Result := BuildSegmentMask(
            RawMask,
            DpPos = DigitIdx,
            HbState AND (DigitIdx = DINT#3),
            Invert
        );
    ELSE
        Result := BlankSegmentMask(Invert);
    END_IF;
    CalcSegmentOut := Result;
END_FUNCTION

FUNCTION CalcSelectMask : BYTE
    VAR_INPUT
        En : BOOL;
        DigitIdx : DINT;
    END_VAR
    VAR CONSTANT
        OneBit : BYTE := BYTE#16#01;
        NibbleMask : BYTE := BYTE#16#0F;
    END_VAR
    VAR
        Result : BYTE := BYTE#16#00;
    END_VAR
    IF En THEN
        CASE DigitIdx OF
            0: Result := BIT_AND(OneBit, NibbleMask);
            1: Result := BIT_AND(SHL(OneBit, UINT#1), NibbleMask);
            2: Result := BIT_AND(SHL(OneBit, UINT#2), NibbleMask);
            3: Result := BIT_AND(SHL(OneBit, UINT#3), NibbleMask);
        ELSE
            Result := BYTE#16#00;
        END_CASE;
    END_IF;
    CalcSelectMask := Result;
END_FUNCTION

FUNCTION LookupDigitMask : BYTE
    VAR_INPUT
        GlyphVal : DINT;
    END_VAR
    VAR
        Result : BYTE := BYTE#16#00;
    END_VAR
    CASE GlyphVal OF
        0: Result := BYTE#2#0011_1111;
        1: Result := BYTE#2#0000_0110;
        2: Result := BYTE#2#0101_1011;
        3: Result := BYTE#2#0100_1111;
        4: Result := BYTE#2#0110_0110;
        5: Result := BYTE#2#0110_1101;
        6: Result := BYTE#2#0111_1101;
        7: Result := BYTE#2#0000_0111;
        8: Result := BYTE#2#0111_1111;
        9: Result := BYTE#2#0110_1111;
    ELSE
        Result := BYTE#16#00;
    END_CASE;
    LookupDigitMask := Result;
END_FUNCTION

FUNCTION NextScanDigit : DINT
    VAR_INPUT
        En : BOOL;
        WasEn : BOOL;
        NowTime : TIME;
        LastScanTime : TIME;
        PrevDigit : DINT;
    END_VAR
    VAR CONSTANT
        ScanPeriod : TIME := T#4ms;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF En AND WasEn THEN
        IF (NowTime - LastScanTime) >= ScanPeriod THEN
            Result := (PrevDigit + DINT#1) MOD DINT#4;
        ELSE
            Result := PrevDigit;
        END_IF;
    END_IF;
    NextScanDigit := Result;
END_FUNCTION

FUNCTION NextScanTime : TIME
    VAR_INPUT
        En : BOOL;
        WasEn : BOOL;
        NowTime : TIME;
        LastScanTime : TIME;
    END_VAR
    VAR CONSTANT
        ScanPeriod : TIME := T#4ms;
    END_VAR
    VAR
        Result : TIME := T#0ms;
    END_VAR
    IF (NOT En) OR (NOT WasEn) THEN
        Result := NowTime;
    ELSIF (NowTime - LastScanTime) >= ScanPeriod THEN
        Result := NowTime;
    ELSE
        Result := LastScanTime;
    END_IF;
    NextScanTime := Result;
END_FUNCTION

FUNCTION NextHeartbeatState : BOOL
    VAR_INPUT
        En : BOOL;
        WasEn : BOOL;
        NowTime : TIME;
        LastHbTime : TIME;
        PrevHbState : BOOL;
    END_VAR
    VAR CONSTANT
        HbPeriod : TIME := T#500ms;
    END_VAR
    VAR
        Result : BOOL := FALSE;
    END_VAR
    IF En AND WasEn THEN
        IF (NowTime - LastHbTime) >= HbPeriod THEN
            Result := NOT PrevHbState;
        ELSE
            Result := PrevHbState;
        END_IF;
    END_IF;
    NextHeartbeatState := Result;
END_FUNCTION

FUNCTION NextHeartbeatTime : TIME
    VAR_INPUT
        En : BOOL;
        WasEn : BOOL;
        NowTime : TIME;
        LastHbTime : TIME;
    END_VAR
    VAR CONSTANT
        HbPeriod : TIME := T#500ms;
    END_VAR
    VAR
        Result : TIME := T#0ms;
    END_VAR
    IF (NOT En) OR (NOT WasEn) THEN
        Result := NowTime;
    ELSIF (NowTime - LastHbTime) >= HbPeriod THEN
        Result := NowTime;
    ELSE
        Result := LastHbTime;
    END_IF;
    NextHeartbeatTime := Result;
END_FUNCTION

(* Logical I/O and multiplexed array tables for ST-006 seven-segment display. *)
VAR_GLOBAL
    DisplayEnable : BOOL := FALSE;
    CommonAnode : BOOL := FALSE;
    DisplayValue : DINT := DINT#0;
    DpDigit : DINT := DINT#-1;
    Now : TIME := T#0ms;

    ActiveDigit : DINT := DINT#0;
    CurrentGlyph : DINT := DINT#0;
    SegmentMask : BYTE := BYTE#16#00;
    DigitSelectMask : BYTE := BYTE#16#00;
    HeartbeatOn : BOOL := FALSE;
    OutOfRange : BOOL := FALSE;

    TableInit : BOOL := FALSE;
    DigitMasks : ARRAY[0..9] OF BYTE;
    Digits : ARRAY[0..3] OF DINT;
    WasEnabled : BOOL := FALSE;
    LastScan : TIME := T#0ms;
    LastHeartbeat : TIME := T#0ms;
END_VAR

PROGRAM OB_MAIN
    VAR
        RawMask : BYTE := BYTE#16#00;
        Idx : DINT := DINT#0;
    END_VAR
    (* Populate 0..9 lookup table once because ASL omits array literal initializers. *)
    IF NOT TableInit THEN
        FOR Idx := 0 TO 9 DO
            DigitMasks[Idx] := LookupDigitMask(Idx);
        END_FOR;
        TableInit := TRUE;
    END_IF;

    IF NOT DisplayEnable THEN
        WasEnabled := FALSE;
        ActiveDigit := DINT#0;
        CurrentGlyph := DINT#0;
        HeartbeatOn := FALSE;
        OutOfRange := FALSE;
        LastScan := Now;
        LastHeartbeat := Now;
        DigitSelectMask := BYTE#16#00;
        SegmentMask := BlankSegmentMask(CommonAnode);
    ELSE
        ActiveDigit := NextScanDigit(TRUE, WasEnabled, Now, LastScan, ActiveDigit);
        LastScan := NextScanTime(TRUE, WasEnabled, Now, LastScan);
        HeartbeatOn := NextHeartbeatState(TRUE, WasEnabled, Now, LastHeartbeat, HeartbeatOn);
        LastHeartbeat := NextHeartbeatTime(TRUE, WasEnabled, Now, LastHeartbeat);
        WasEnabled := TRUE;

        // Decompose clamped value into 4 digits and look up active glyph in DigitMasks.
        OutOfRange := CalcOutOfRange(TRUE, DisplayValue);
        FOR Idx := 0 TO 3 DO
            Digits[Idx] := ExtractDigit(DisplayValue, Idx);
        END_FOR;

        CurrentGlyph := Digits[ActiveDigit];
        RawMask := DigitMasks[CurrentGlyph];
        SegmentMask := CalcSegmentOut(TRUE, CommonAnode, RawMask, DpDigit, ActiveDigit, HeartbeatOn);
        DigitSelectMask := CalcSelectMask(TRUE, ActiveDigit);
    END_IF;
END_PROGRAM
