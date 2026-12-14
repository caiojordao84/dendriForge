(* Logical I/O, Modbus holding registers, and UART buffers for ST-016 VFD RTU slave. *)
VAR_GLOBAL
    Now : TIME := T#0ms;
    EmergencyOk : BOOL := TRUE;
    RxByteValid : BOOL := FALSE;
    RxByte : BYTE := BYTE#16#00;
    TxBudget : DINT := DINT#16;

    ControlWord : WORD := WORD#16#0000;
    FreqSetpoint : WORD := WORD#16#0000;
    ActualFreq : WORD := WORD#16#0000;
    MotorTemp : WORD := WORD#16#0163;
    FaultStatus : WORD := WORD#16#0000;

    MotorRunLight : BOOL := FALSE;
    CommOkLight : BOOL := FALSE;
    CrcErrLight : BOOL := FALSE;
    TimeoutLight : BOOL := FALSE;

    TxFrameLen : DINT := DINT#0;
    TxChunkStart : DINT := DINT#0;
    TxChunkLen : DINT := DINT#0;
    TxPending : DINT := DINT#0;
    TxBuf : ARRAY[0..15] OF BYTE;

    RxBuf : ARRAY[0..15] OF BYTE;
    RxLen : DINT := DINT#0;
    RxOverflow : BOOL := FALSE;
    LastRxTime : TIME := T#0ms;
    LastValidTime : TIME := T#0ms;
    TxOffset : DINT := DINT#0;
    CommEverValid : BOOL := FALSE;
    WatchdogFault : BOOL := FALSE;
END_VAR

(* Combine big-endian high and low bytes into a 16-bit Modbus register word. *)
FUNCTION MakeWord : WORD
    VAR_INPUT
        Hi : BYTE;
        Lo : BYTE;
    END_VAR
    MakeWord := UINT_TO_WORD(WORD_TO_UINT(SHL(BYTE_TO_WORD(Hi), UINT#8)) + BYTE_TO_UINT(Lo));
END_FUNCTION

(* Extract big-endian high byte from a 16-bit register word. *)
FUNCTION WordHiByte : BYTE
    VAR_INPUT
        Val : WORD;
    END_VAR
    WordHiByte := WORD_TO_BYTE(SHR(Val, UINT#8));
END_FUNCTION

(* Extract big-endian low byte from a 16-bit register word. *)
FUNCTION WordLoByte : BYTE
    VAR_INPUT
        Val : WORD;
    END_VAR
    WordLoByte := WORD_TO_BYTE(Val);
END_FUNCTION

(* Update Modbus RTU CRC-16 (poly 0xA001, LSB-first) with one byte. *)
FUNCTION UpdateCrc16Byte : WORD
    VAR_INPUT
        Crc : WORD;
        DataByte : BYTE;
    END_VAR
    VAR_TEMP
        BitIdx : DINT;
        Acc : WORD;
    END_VAR
    Acc := BIT_XOR(Crc, BYTE_TO_WORD(DataByte));
    FOR BitIdx := 0 TO 7 BY 1 DO
        IF BIT_AND(Acc, WORD#16#0001) <> WORD#16#0000 THEN
            Acc := BIT_XOR(SHR(Acc, UINT#1), WORD#16#A001);
        ELSE
            Acc := SHR(Acc, UINT#1);
        END_IF;
    END_FOR;
    UpdateCrc16Byte := Acc;
END_FUNCTION

(* Compute Modbus CRC-16 over the first Count bytes of RxBuf. *)
FUNCTION ComputeRxCrc16 : WORD
    VAR_INPUT
        Count : DINT;
    END_VAR
    VAR_TEMP
        Idx : DINT;
        Crc : WORD;
    END_VAR
    Crc := WORD#16#FFFF;
    FOR Idx := 0 TO Count - DINT#1 BY 1 DO
        Crc := UpdateCrc16Byte(Crc, RxBuf[Idx]);
    END_FOR;
    ComputeRxCrc16 := Crc;
END_FUNCTION

(* Append Little-Endian Modbus CRC-16 to TxBuf[0..PayloadLen-1] and return frame length. *)
FUNCTION AppendTxCrc : DINT
    VAR_INPUT
        PayloadLen : DINT;
    END_VAR
    VAR_TEMP
        Idx : DINT;
        Crc : WORD;
    END_VAR
    Crc := WORD#16#FFFF;
    FOR Idx := 0 TO PayloadLen - DINT#1 BY 1 DO
        Crc := UpdateCrc16Byte(Crc, TxBuf[Idx]);
    END_FOR;
    TxBuf[PayloadLen] := WordLoByte(Crc);
    TxBuf[PayloadLen + DINT#1] := WordHiByte(Crc);
    AppendTxCrc := PayloadLen + DINT#2;
END_FUNCTION

(* Zero the transmit framebuffer and reset FIFO chunk cursors. *)
FUNCTION ClearTxBuffer : DINT
    VAR_TEMP
        Idx : DINT;
    END_VAR
    FOR Idx := 0 TO 15 BY 1 DO
        TxBuf[Idx] := BYTE#16#00;
    END_FOR;
    TxFrameLen := DINT#0;
    TxChunkStart := DINT#0;
    TxChunkLen := DINT#0;
    TxPending := DINT#0;
    TxOffset := DINT#0;
    ClearTxBuffer := DINT#0;
END_FUNCTION

(* Encode a 5-byte Modbus RTU exception response frame for Slave 0x01. *)
FUNCTION BuildExceptionFrame : DINT
    VAR_INPUT
        FuncCode : BYTE;
        ExcCode : BYTE;
    END_VAR
    VAR_TEMP
        Cleared : DINT;
        Total : DINT;
    END_VAR
    Cleared := ClearTxBuffer();
    TxBuf[0] := BYTE#16#01;
    TxBuf[1] := BIT_OR(FuncCode, BYTE#16#80);
    TxBuf[2] := ExcCode;
    Total := AppendTxCrc(DINT#3);
    TxFrameLen := Total;
    TxPending := Total;
    TxOffset := DINT#0;
    BuildExceptionFrame := Total;
END_FUNCTION

(* Read a 16-bit VFD holding register by zero-based Modbus address. *)
FUNCTION ReadRegByAddr : WORD
    VAR_INPUT
        Addr : DINT;
    END_VAR
    VAR_TEMP
        Result : WORD := WORD#16#0000;
    END_VAR
    CASE Addr OF
        0: Result := ControlWord;
        1: Result := FreqSetpoint;
        2: Result := ActualFreq;
        3: Result := MotorTemp;
        4: Result := FaultStatus;
    ELSE
        Result := WORD#16#0000;
    END_CASE;
    ReadRegByAddr := Result;
END_FUNCTION

(* Enforce NC Emergency_Stop, communication watchdog, and live VFD telemetry. *)
FUNCTION ApplySafetyAndTelemetry : BOOL
    VAR_INPUT
        NowTime : TIME;
        EmergOk : BOOL;
    END_VAR
    VAR CONSTANT
        CommPulseDuration : TIME := T#100ms;
        WatchdogDuration : TIME := T#5000ms;
        TempBaseTenths : DINT := DINT#355;
    END_VAR
    VAR_TEMP
        FreqVal : DINT;
    END_VAR
    IF NOT EmergOk THEN
        ControlWord := WORD#16#0000;
        FaultStatus := WORD#16#0001;
    ELSIF (ControlWord = WORD#16#0001) AND CommEverValid AND ((NowTime - LastValidTime) >= WatchdogDuration) THEN
        WatchdogFault := TRUE;
        ControlWord := WORD#16#0000;
        TimeoutLight := TRUE;
        FaultStatus := WORD#16#0002;
    ELSIF WatchdogFault THEN
        ControlWord := WORD#16#0000;
        FaultStatus := WORD#16#0002;
    ELSE
        FaultStatus := WORD#16#0000;
    END_IF;

    MotorRunLight := EmergOk AND (NOT WatchdogFault) AND (ControlWord = WORD#16#0001);
    IF MotorRunLight THEN
        ActualFreq := FreqSetpoint;
    ELSE
        ActualFreq := WORD#16#0000;
    END_IF;

    FreqVal := UINT_TO_DINT(WORD_TO_UINT(ActualFreq));
    MotorTemp := UINT_TO_WORD(DINT_TO_UINT(TempBaseTenths + (FreqVal / DINT#10)));
    CommOkLight := CommEverValid AND ((NowTime - LastValidTime) < CommPulseDuration);
    ApplySafetyAndTelemetry := MotorRunLight;
END_FUNCTION

(* Validate a completed RS-485 frame and generate either silence or a Modbus response. *)
FUNCTION DispatchRxFrame : DINT
    VAR_INPUT
        FrameLen : DINT;
        Overflow : BOOL;
        NowTime : TIME;
        EmergOk : BOOL;
    END_VAR
    VAR_TEMP
        Cleared : DINT;
        Func : BYTE;
        CalcCrc : WORD;
        RecvCrc : WORD;
        Addr : DINT;
        Qty : DINT;
        Val : DINT;
        Idx : DINT;
        OutPos : DINT;
        RegWord : WORD;
        Total : DINT;
        DummySafe : BOOL;
    END_VAR
    (* Short frames, buffer overflows, and frames for other slaves stay silent on RS-485. *)
    IF Overflow OR (FrameLen < DINT#4) OR (RxBuf[0] <> BYTE#16#01) THEN
        Cleared := ClearTxBuffer();
        DispatchRxFrame := DINT#0;
        RETURN;
    END_IF;

    CalcCrc := ComputeRxCrc16(FrameLen - DINT#2);
    RecvCrc := MakeWord(RxBuf[FrameLen - DINT#1], RxBuf[FrameLen - DINT#2]);
    IF CalcCrc <> RecvCrc THEN
        CrcErrLight := TRUE;
        Cleared := ClearTxBuffer();
        DispatchRxFrame := DINT#0;
        RETURN;
    END_IF;

    CrcErrLight := FALSE;
    LastValidTime := NowTime;
    CommEverValid := TRUE;
    Func := RxBuf[1];

    IF Func = BYTE#16#03 THEN
        IF FrameLen <> DINT#8 THEN
            DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#03);
            RETURN;
        END_IF;
        Addr := UINT_TO_DINT(WORD_TO_UINT(MakeWord(RxBuf[2], RxBuf[3])));
        Qty := UINT_TO_DINT(WORD_TO_UINT(MakeWord(RxBuf[4], RxBuf[5])));
        IF (Qty < DINT#1) OR (Qty > DINT#5) THEN
            DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#03);
            RETURN;
        END_IF;
        IF (Addr < DINT#0) OR ((Addr + Qty) > DINT#5) THEN
            DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#02);
            RETURN;
        END_IF;

        DummySafe := ApplySafetyAndTelemetry(NowTime, EmergOk);
        Cleared := ClearTxBuffer();
        TxBuf[0] := BYTE#16#01;
        TxBuf[1] := BYTE#16#03;
        TxBuf[2] := UINT_TO_BYTE(DINT_TO_UINT(Qty * DINT#2));
        OutPos := DINT#3;
        FOR Idx := 0 TO Qty - DINT#1 BY 1 DO
            RegWord := ReadRegByAddr(Addr + Idx);
            TxBuf[OutPos] := WordHiByte(RegWord);
            TxBuf[OutPos + DINT#1] := WordLoByte(RegWord);
            OutPos := OutPos + DINT#2;
        END_FOR;
        Total := AppendTxCrc(OutPos);
        TxFrameLen := Total;
        TxPending := Total;
        TxOffset := DINT#0;
        DispatchRxFrame := Total;
        RETURN;
    END_IF;

    IF Func = BYTE#16#06 THEN
        IF FrameLen <> DINT#8 THEN
            DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#03);
            RETURN;
        END_IF;
        Addr := UINT_TO_DINT(WORD_TO_UINT(MakeWord(RxBuf[2], RxBuf[3])));
        Val := UINT_TO_DINT(WORD_TO_UINT(MakeWord(RxBuf[4], RxBuf[5])));
        IF (Addr < DINT#0) OR (Addr > DINT#4) THEN
            DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#02);
            RETURN;
        END_IF;
        IF Addr >= DINT#2 THEN
            DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#02);
            RETURN;
        END_IF;

        IF Addr = DINT#0 THEN
            IF Val > DINT#2 THEN
                DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#03);
                RETURN;
            ELSIF Val = DINT#2 THEN
                WatchdogFault := FALSE;
                TimeoutLight := FALSE;
                ControlWord := WORD#16#0000;
            ELSIF Val = DINT#0 THEN
                ControlWord := WORD#16#0000;
            ELSIF EmergOk AND (NOT WatchdogFault) THEN
                ControlWord := WORD#16#0001;
            END_IF;
        ELSE
            IF Val > DINT#500 THEN
                DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#03);
                RETURN;
            END_IF;
            FreqSetpoint := UINT_TO_WORD(DINT_TO_UINT(Val));
        END_IF;

        Cleared := ClearTxBuffer();
        FOR Idx := 0 TO 7 BY 1 DO
            TxBuf[Idx] := RxBuf[Idx];
        END_FOR;
        TxFrameLen := DINT#8;
        TxPending := DINT#8;
        TxOffset := DINT#0;
        DispatchRxFrame := DINT#8;
        RETURN;
    END_IF;

    DispatchRxFrame := BuildExceptionFrame(Func, BYTE#16#01);
END_FUNCTION

(* Execute one VFD UART/Modbus scan: RX capture, T3.5 dispatch, safety, and TX FIFO chunking. *)
FUNCTION StepVfdCycle : BOOL
    VAR_INPUT
        NowTime : TIME;
        EmergOk : BOOL;
        ByteInValid : BOOL;
        ByteIn : BYTE;
        Budget : DINT;
    END_VAR
    VAR CONSTANT
        InterFrameSilence : TIME := T#10ms;
    END_VAR
    VAR_TEMP
        Cleared : DINT;
        FrameLen : DINT;
        WasOverflow : BOOL;
        Dispatched : DINT;
        Chunk : DINT;
        RunNow : BOOL;
    END_VAR
    IF (TxPending = DINT#0) AND (TxFrameLen > DINT#0) THEN
        Cleared := ClearTxBuffer();
    END_IF;

    RunNow := ApplySafetyAndTelemetry(NowTime, EmergOk);

    IF ByteInValid THEN
        IF RxLen < DINT#16 THEN
            RxBuf[RxLen] := ByteIn;
            RxLen := RxLen + DINT#1;
        ELSE
            RxOverflow := TRUE;
        END_IF;
        LastRxTime := NowTime;
    ELSIF (RxLen > DINT#0) AND ((NowTime - LastRxTime) >= InterFrameSilence) THEN
        FrameLen := RxLen;
        WasOverflow := RxOverflow;
        RxLen := DINT#0;
        RxOverflow := FALSE;
        Dispatched := DispatchRxFrame(FrameLen, WasOverflow, NowTime, EmergOk);
        RunNow := ApplySafetyAndTelemetry(NowTime, EmergOk);
    END_IF;

    IF (TxPending > DINT#0) AND (Budget > DINT#0) THEN
        Chunk := Budget;
        IF TxPending < Chunk THEN
            Chunk := TxPending;
        END_IF;
        TxChunkStart := TxOffset;
        TxChunkLen := Chunk;
        TxOffset := TxOffset + Chunk;
        TxPending := TxPending - Chunk;
    ELSE
        TxChunkStart := DINT#0;
        TxChunkLen := DINT#0;
    END_IF;

    StepVfdCycle := RunNow;
END_FUNCTION

PROGRAM OB_MAIN
    VAR_TEMP
        RunOut : BOOL := FALSE;
    END_VAR    RunOut := StepVfdCycle(Now, EmergencyOk, RxByteValid, RxByte, TxBudget);
END_PROGRAM
