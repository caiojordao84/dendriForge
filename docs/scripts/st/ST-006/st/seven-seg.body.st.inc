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
