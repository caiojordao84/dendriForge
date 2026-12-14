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
