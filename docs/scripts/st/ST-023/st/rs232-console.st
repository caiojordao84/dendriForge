(* Byte-oriented UART state and binary transmit storage. *)
VAR_GLOBAL
    RxByteValid : BOOL := FALSE;
    RxByte : BYTE := BYTE#0;
    LineBuf : ARRAY[0..31] OF BYTE;
    LineLen : DINT := 0;
    Overflowed : BOOL := FALSE;
    LastWasCr : BOOL := FALSE;
    TxBuf : ARRAY[0..63] OF BYTE;
    TxLen : DINT := 0;
    VoltageMv : DINT := 3300;
    ErrCode : DINT := 0;
    Mode : DINT := 1;
    Offset : DINT := 12;
    StatusLed : BOOL := TRUE;
    ErrLed : BOOL := FALSE;
END_VAR

FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val; RETURN;
END_FUNCTION

FUNCTION AppendTx : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    IF TxLen < 64 THEN
        TxBuf[TxLen] := DINT_TO_BYTE(Val);
        TxLen := TxLen + 1;
    END_IF;
    AppendTx := TxLen; RETURN;
END_FUNCTION

FUNCTION AppendDecimal : DINT
    VAR_INPUT
        Value : DINT;
    END_VAR
    VAR_TEMP
        Divisor : DINT;
        Digit : DINT;
        Dummy : DINT;
        Started : BOOL;
    END_VAR
    Divisor := 10000;
    Started := FALSE;
    WHILE Divisor >= 1 DO
        Digit := (Value / Divisor) MOD 10;
        IF (Digit > 0) OR Started OR (Divisor = 1) THEN
            Dummy := AppendTx(48 + Digit);
            Started := TRUE;
        END_IF;
        Divisor := Divisor / 10;
    END_WHILE;
    AppendDecimal := TxLen; RETURN;
END_FUNCTION

FUNCTION EmitReply : DINT
    VAR_INPUT
        Code : DINT;
    END_VAR
    IF Code = 1 THEN
        TxBuf[0] := BYTE#62;
        TxBuf[1] := BYTE#32;
        TxLen := 2;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 2 THEN
        TxBuf[0] := BYTE#68;
        TxBuf[1] := BYTE#73;
        TxBuf[2] := BYTE#65;
        TxBuf[3] := BYTE#71;
        TxBuf[4] := BYTE#32;
        TxBuf[5] := BYTE#118;
        TxBuf[6] := BYTE#49;
        TxBuf[7] := BYTE#46;
        TxBuf[8] := BYTE#48;
        TxBuf[9] := BYTE#13;
        TxBuf[10] := BYTE#10;
        TxBuf[11] := BYTE#67;
        TxBuf[12] := BYTE#77;
        TxBuf[13] := BYTE#68;
        TxBuf[14] := BYTE#83;
        TxBuf[15] := BYTE#58;
        TxBuf[16] := BYTE#32;
        TxBuf[17] := BYTE#72;
        TxBuf[18] := BYTE#69;
        TxBuf[19] := BYTE#76;
        TxBuf[20] := BYTE#80;
        TxBuf[21] := BYTE#32;
        TxBuf[22] := BYTE#73;
        TxBuf[23] := BYTE#78;
        TxBuf[24] := BYTE#70;
        TxBuf[25] := BYTE#79;
        TxBuf[26] := BYTE#32;
        TxBuf[27] := BYTE#82;
        TxBuf[28] := BYTE#65;
        TxBuf[29] := BYTE#87;
        TxBuf[30] := BYTE#32;
        TxBuf[31] := BYTE#85;
        TxBuf[32] := BYTE#84;
        TxBuf[33] := BYTE#70;
        TxBuf[34] := BYTE#56;
        TxBuf[35] := BYTE#32;
        TxBuf[36] := BYTE#69;
        TxBuf[37] := BYTE#83;
        TxBuf[38] := BYTE#67;
        TxBuf[39] := BYTE#32;
        TxBuf[40] := BYTE#69;
        TxBuf[41] := BYTE#78;
        TxBuf[42] := BYTE#67;
        TxBuf[43] := BYTE#32;
        TxBuf[44] := BYTE#66;
        TxBuf[45] := BYTE#73;
        TxBuf[46] := BYTE#78;
        TxBuf[47] := BYTE#32;
        TxBuf[48] := BYTE#83;
        TxBuf[49] := BYTE#69;
        TxBuf[50] := BYTE#84;
        TxBuf[51] := BYTE#32;
        TxBuf[52] := BYTE#67;
        TxBuf[53] := BYTE#76;
        TxBuf[54] := BYTE#82;
        TxBuf[55] := BYTE#13;
        TxBuf[56] := BYTE#10;
        TxLen := 57;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 3 THEN
        TxBuf[0] := BYTE#65;
        TxBuf[1] := BYTE#92;
        TxBuf[2] := BYTE#110;
        TxBuf[3] := BYTE#66;
        TxBuf[4] := BYTE#124;
        TxBuf[5] := BYTE#67;
        TxBuf[6] := BYTE#92;
        TxBuf[7] := BYTE#116;
        TxBuf[8] := BYTE#68;
        TxBuf[9] := BYTE#124;
        TxBuf[10] := BYTE#69;
        TxBuf[11] := BYTE#92;
        TxBuf[12] := BYTE#34;
        TxBuf[13] := BYTE#70;
        TxBuf[14] := BYTE#13;
        TxBuf[15] := BYTE#10;
        TxLen := 16;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 4 THEN
        TxBuf[0] := BYTE#99;
        TxBuf[1] := BYTE#97;
        TxBuf[2] := BYTE#102;
        TxBuf[3] := BYTE#195;
        TxBuf[4] := BYTE#169;
        TxBuf[5] := BYTE#32;
        TxBuf[6] := BYTE#50;
        TxBuf[7] := BYTE#53;
        TxBuf[8] := BYTE#194;
        TxBuf[9] := BYTE#176;
        TxBuf[10] := BYTE#67;
        TxBuf[11] := BYTE#32;
        TxBuf[12] := BYTE#49;
        TxBuf[13] := BYTE#48;
        TxBuf[14] := BYTE#206;
        TxBuf[15] := BYTE#169;
        TxBuf[16] := BYTE#13;
        TxBuf[17] := BYTE#10;
        TxLen := 18;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 5 THEN
        TxBuf[0] := BYTE#27;
        TxBuf[1] := BYTE#91;
        TxBuf[2] := BYTE#48;
        TxBuf[3] := BYTE#109;
        TxBuf[4] := BYTE#7;
        TxBuf[5] := BYTE#8;
        TxBuf[6] := BYTE#12;
        TxBuf[7] := BYTE#11;
        TxBuf[8] := BYTE#9;
        TxBuf[9] := BYTE#63;
        TxBuf[10] := BYTE#92;
        TxBuf[11] := BYTE#34;
        TxBuf[12] := BYTE#39;
        TxBuf[13] := BYTE#27;
        TxBuf[14] := BYTE#13;
        TxBuf[15] := BYTE#10;
        TxLen := 16;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 6 THEN
        TxBuf[0] := BYTE#69;
        TxBuf[1] := BYTE#78;
        TxBuf[2] := BYTE#67;
        TxBuf[3] := BYTE#58;
        TxBuf[4] := BYTE#52;
        TxBuf[5] := BYTE#49;
        TxBuf[6] := BYTE#44;
        TxBuf[7] := BYTE#48;
        TxBuf[8] := BYTE#48;
        TxBuf[9] := BYTE#66;
        TxBuf[10] := BYTE#48;
        TxBuf[11] := BYTE#44;
        TxBuf[12] := BYTE#48;
        TxBuf[13] := BYTE#48;
        TxBuf[14] := BYTE#48;
        TxBuf[15] := BYTE#48;
        TxBuf[16] := BYTE#48;
        TxBuf[17] := BYTE#51;
        TxBuf[18] := BYTE#65;
        TxBuf[19] := BYTE#57;
        TxBuf[20] := BYTE#44;
        TxBuf[21] := BYTE#48;
        TxBuf[22] := BYTE#48;
        TxBuf[23] := BYTE#53;
        TxBuf[24] := BYTE#65;
        TxBuf[25] := BYTE#13;
        TxBuf[26] := BYTE#10;
        TxLen := 27;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 7 THEN
        TxBuf[0] := BYTE#170;
        TxBuf[1] := BYTE#0;
        TxBuf[2] := BYTE#255;
        TxBuf[3] := BYTE#128;
        TxBuf[4] := BYTE#0;
        TxBuf[5] := BYTE#85;
        TxLen := 6;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 8 THEN
        TxBuf[0] := BYTE#79;
        TxBuf[1] := BYTE#75;
        TxBuf[2] := BYTE#58;
        TxBuf[3] := BYTE#67;
        TxBuf[4] := BYTE#76;
        TxBuf[5] := BYTE#82;
        TxBuf[6] := BYTE#13;
        TxBuf[7] := BYTE#10;
        TxLen := 8;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 9 THEN
        TxBuf[0] := BYTE#69;
        TxBuf[1] := BYTE#82;
        TxBuf[2] := BYTE#82;
        TxBuf[3] := BYTE#58;
        TxBuf[4] := BYTE#79;
        TxBuf[5] := BYTE#86;
        TxBuf[6] := BYTE#69;
        TxBuf[7] := BYTE#82;
        TxBuf[8] := BYTE#70;
        TxBuf[9] := BYTE#76;
        TxBuf[10] := BYTE#79;
        TxBuf[11] := BYTE#87;
        TxBuf[12] := BYTE#13;
        TxBuf[13] := BYTE#10;
        TxLen := 14;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 10 THEN
        TxBuf[0] := BYTE#69;
        TxBuf[1] := BYTE#82;
        TxBuf[2] := BYTE#82;
        TxBuf[3] := BYTE#58;
        TxBuf[4] := BYTE#85;
        TxBuf[5] := BYTE#78;
        TxBuf[6] := BYTE#75;
        TxBuf[7] := BYTE#78;
        TxBuf[8] := BYTE#79;
        TxBuf[9] := BYTE#87;
        TxBuf[10] := BYTE#78;
        TxBuf[11] := BYTE#13;
        TxBuf[12] := BYTE#10;
        TxLen := 13;
        EmitReply := TxLen; RETURN;
    END_IF;
    IF Code = 11 THEN
        TxBuf[0] := BYTE#69;
        TxBuf[1] := BYTE#82;
        TxBuf[2] := BYTE#82;
        TxBuf[3] := BYTE#58;
        TxBuf[4] := BYTE#65;
        TxBuf[5] := BYTE#82;
        TxBuf[6] := BYTE#71;
        TxBuf[7] := BYTE#13;
        TxBuf[8] := BYTE#10;
        TxLen := 9;
        EmitReply := TxLen; RETURN;
    END_IF;
    EmitReply := TxLen; RETURN;
END_FUNCTION

FUNCTION RecognizeLine : DINT
    IF (LineLen = 4) AND (LineBuf[0] = 72) AND (LineBuf[1] = 69) AND (LineBuf[2] = 76) AND (LineBuf[3] = 80) THEN RecognizeLine := 2; RETURN; END_IF;
    IF (LineLen = 3) AND (LineBuf[0] = 82) AND (LineBuf[1] = 65) AND (LineBuf[2] = 87) THEN RecognizeLine := 3; RETURN; END_IF;
    IF (LineLen = 4) AND (LineBuf[0] = 85) AND (LineBuf[1] = 84) AND (LineBuf[2] = 70) AND (LineBuf[3] = 56) THEN RecognizeLine := 4; RETURN; END_IF;
    IF (LineLen = 3) AND (LineBuf[0] = 69) AND (LineBuf[1] = 83) AND (LineBuf[2] = 67) THEN RecognizeLine := 5; RETURN; END_IF;
    IF (LineLen = 3) AND (LineBuf[0] = 69) AND (LineBuf[1] = 78) AND (LineBuf[2] = 67) THEN RecognizeLine := 6; RETURN; END_IF;
    IF (LineLen = 3) AND (LineBuf[0] = 66) AND (LineBuf[1] = 73) AND (LineBuf[2] = 78) THEN RecognizeLine := 7; RETURN; END_IF;
    IF (LineLen = 4) AND (LineBuf[0] = 73) AND (LineBuf[1] = 78) AND (LineBuf[2] = 70) AND (LineBuf[3] = 79) THEN RecognizeLine := 12; RETURN; END_IF;
    IF (LineLen = 3) AND (LineBuf[0] = 67) AND (LineBuf[1] = 76) AND (LineBuf[2] = 82) THEN RecognizeLine := 8; RETURN; END_IF;
    IF (LineLen >= 3) AND (LineBuf[0] = 83) AND (LineBuf[1] = 69) AND (LineBuf[2] = 84) THEN
        IF (LineLen = 3) OR (LineBuf[3] = 32) THEN RecognizeLine := 13; RETURN; END_IF;
    END_IF;
    RecognizeLine := 0; RETURN;
END_FUNCTION

FUNCTION ParseVoltage : DINT
    VAR_TEMP
        I : DINT;
        Digit : DINT;
        Result : DINT;
    END_VAR
    IF (LineLen < 5) OR (LineLen > 9) THEN ParseVoltage := -1; RETURN; END_IF;
    Result := 0;
    FOR I := 4 TO LineLen - 1 BY 1 DO
        Digit := BYTE_TO_DINT(LineBuf[I]);
        IF (Digit < 48) OR (Digit > 57) THEN ParseVoltage := -1; RETURN; END_IF;
        Result := Result * 10 + Digit - 48;
    END_FOR;
    IF Result > 5000 THEN ParseVoltage := -1; RETURN; END_IF;
    ParseVoltage := Result; RETURN;
END_FUNCTION

FUNCTION EmitInfo : DINT
    VAR_TEMP
        Dummy : DINT;
    END_VAR
    Dummy := AppendTx(86);
    Dummy := AppendTx(61);
    Dummy := AppendDecimal(VoltageMv);
    Dummy := AppendTx(109);
    Dummy := AppendTx(86);
    Dummy := AppendTx(32);
    Dummy := AppendTx(69);
    Dummy := AppendTx(82);
    Dummy := AppendTx(82);
    Dummy := AppendTx(61);
    Dummy := AppendDecimal(ErrCode);
    Dummy := AppendTx(32);
    Dummy := AppendTx(77);
    Dummy := AppendTx(79);
    Dummy := AppendTx(68);
    Dummy := AppendTx(69);
    Dummy := AppendTx(61);
    Dummy := AppendDecimal(Mode);
    Dummy := AppendTx(32);
    Dummy := AppendTx(79);
    Dummy := AppendTx(70);
    Dummy := AppendTx(70);
    Dummy := AppendTx(61);
    Dummy := AppendDecimal(Offset);
    Dummy := AppendTx(13);
    Dummy := AppendTx(10);
    EmitInfo := TxLen; RETURN;
END_FUNCTION

FUNCTION EmitSetOk : DINT
    VAR_TEMP
        Dummy : DINT;
    END_VAR
    Dummy := AppendTx(79);
    Dummy := AppendTx(75);
    Dummy := AppendTx(58);
    Dummy := AppendTx(86);
    Dummy := AppendTx(61);
    Dummy := AppendDecimal(VoltageMv);
    Dummy := AppendTx(109);
    Dummy := AppendTx(86);
    Dummy := AppendTx(13);
    Dummy := AppendTx(10);
    EmitSetOk := TxLen; RETURN;
END_FUNCTION

FUNCTION FinishLine : DINT
    VAR_TEMP
        Code : DINT;
        Parsed : DINT;
    END_VAR
    IF Overflowed THEN
        Overflowed := FALSE;
        LineLen := 0;
        ErrCode := 2;
        FinishLine := EmitReply(9); RETURN;
    END_IF;
    IF LineLen = 0 THEN FinishLine := EmitReply(1); RETURN; END_IF;
    Code := RecognizeLine();
    IF Code <> 13 THEN LineLen := 0; END_IF;
    IF Code = 12 THEN FinishLine := EmitInfo(); RETURN; END_IF;
    IF Code = 13 THEN
        Parsed := ParseVoltage();
        LineLen := 0;
        IF Parsed < 0 THEN
            ErrCode := 3;
            FinishLine := EmitReply(11); RETURN;
        END_IF;
        VoltageMv := Parsed;
        ErrCode := 0;
        FinishLine := EmitSetOk(); RETURN;
    END_IF;
    IF Code = 8 THEN ErrCode := 0; FinishLine := EmitReply(8); RETURN; END_IF;
    IF Code = 0 THEN ErrCode := 1; FinishLine := EmitReply(10); RETURN; END_IF;
    FinishLine := EmitReply(Code); RETURN;
END_FUNCTION

FUNCTION FeedByte : DINT
    VAR_INPUT
        Value : BYTE;
        Valid : BOOL;
    END_VAR
    VAR_TEMP
        Code : DINT;
    END_VAR
    TxLen := 0;
    IF NOT Valid THEN FeedByte := TxLen; RETURN; END_IF;
    Code := BYTE_TO_DINT(Value);
    IF (Code = 10) AND LastWasCr THEN
        LastWasCr := FALSE;
        FeedByte := TxLen; RETURN;
    END_IF;
    LastWasCr := Code = 13;
    IF (Code = 10) OR (Code = 13) THEN FeedByte := FinishLine(); RETURN; END_IF;
    IF Overflowed THEN FeedByte := TxLen; RETURN; END_IF;
    IF (Code = 8) OR (Code = 127) THEN
        IF LineLen > 0 THEN LineLen := LineLen - 1; END_IF;
    ELSIF LineLen = 32 THEN
        Overflowed := TRUE;
    ELSE
        LineBuf[LineLen] := Value;
        LineLen := LineLen + 1;
    END_IF;
    FeedByte := TxLen; RETURN;
END_FUNCTION

FUNCTION StepConsole : DINT
    TxLen := FeedByte(RxByte, RxByteValid);
    StatusLed := TRUE;
    ErrLed := ErrCode <> 0;
    StepConsole := TxLen; RETURN;
END_FUNCTION
PROGRAM OB_MAIN
    VAR_TEMP Dummy : DINT; END_VAR
    Dummy := StepConsole();
END_PROGRAM
