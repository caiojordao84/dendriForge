(* Asynchronous SHT3x CRC-8, moisture hysteresis, thermal/tank interlocks, and WDT supervision for ST-026. *)
VAR_GLOBAL
    NowMs : DINT := 0;
    ManualCmd : BOOL := FALSE;
    ResetCmd : BOOL := FALSE;
    TankLow : BOOL := FALSE;
    RawAdc : DINT := 2600;
    I2cAck : BOOL := TRUE;
    ShtB0 : BYTE := BYTE#16#63;
    ShtB1 : BYTE := BYTE#16#79;
    ShtCrcT : BYTE := BYTE#16#00;
    ShtB3 : BYTE := BYTE#16#80;
    ShtB4 : BYTE := BYTE#16#00;
    ShtCrcH : BYTE := BYTE#16#00;

    AwaitConv : BOOL := FALSE;
    MeasStartMs : DINT := 0;
    LastPollMs : DINT := -1000;
    LastDoneMs : DINT := 0;

    TempTenths : DINT := 230;
    SoilPct : DINT := 30;
    ConsecErrors : DINT := 0;
    SensorFault : BOOL := FALSE;
    FrostLock : BOOL := FALSE;
    ValveTimeoutAlarm : BOOL := FALSE;
    StallFault : BOOL := FALSE;
    ManualRejected : BOOL := FALSE;

    ValveOpenStartMs : DINT := 0;
    ValveCmd : BOOL := FALSE;
    AlarmLed : BOOL := FALSE;
    WdtFeed : BOOL := TRUE;
    PrevReset : BOOL := FALSE;
END_VAR

(* Compute elapsed milliseconds since timestamp RefMs. *)
FUNCTION CalcElapsedMs : DINT
    VAR_INPUT
        CurMs : DINT;
        RefMs : DINT;
    END_VAR
    CalcElapsedMs := CurMs - RefMs;
END_FUNCTION

(* Copy a typed DINT value for Ladder transitions. *)
FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val;
END_FUNCTION

(* Increment DINT counter by 1. *)
FUNCTION IncDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    IncDint := Val + 1;
END_FUNCTION

(* Bitwise 8-bit XOR over DINT operands. *)
FUNCTION XorDint8 : DINT
    VAR_INPUT
        A : DINT;
        B : DINT;
    END_VAR
    VAR_TEMP
        Pow2 : DINT;
        BitIdx : DINT;
        Acc : DINT;
    END_VAR
    Pow2 := 1;
    Acc := 0;
    FOR BitIdx := 0 TO 7 BY 1 DO
        IF ((A / Pow2) MOD 2) <> ((B / Pow2) MOD 2) THEN
            Acc := Acc + Pow2;
        END_IF;
        Pow2 := Pow2 * 2;
    END_FOR;
    XorDint8 := Acc;
END_FUNCTION

(* SHT3x CRC-8 (poly 0x31, init 0xFF) over two payload bytes. *)
FUNCTION ShtCrc8 : DINT
    VAR_INPUT
        Hi : BYTE;
        Lo : BYTE;
    END_VAR
    VAR_TEMP
        Crc : DINT;
        Idx : DINT;
        BitIdx : DINT;
        CurByte : DINT;
    END_VAR
    Crc := 255;
    FOR Idx := 0 TO 1 BY 1 DO
        IF Idx = 0 THEN
            CurByte := BYTE_TO_DINT(Hi);
        ELSE
            CurByte := BYTE_TO_DINT(Lo);
        END_IF;
        Crc := XorDint8(Crc, CurByte);
        FOR BitIdx := 0 TO 7 BY 1 DO
            IF (Crc / 128) <> 0 THEN
                Crc := XorDint8((Crc * 2) MOD 256, 49);
            ELSE
                Crc := (Crc * 2) MOD 256;
            END_IF;
        END_FOR;
    END_FOR;
    ShtCrc8 := Crc;
END_FUNCTION

(* Decode SHT3x 16-bit raw temperature word into tenths of degC. *)
FUNCTION DecodeTempTenths : DINT
    VAR_INPUT
        Hi : BYTE;
        Lo : BYTE;
    END_VAR
    VAR_TEMP
        RawWord : DINT;
    END_VAR
    RawWord := (BYTE_TO_DINT(Hi) * 256) + BYTE_TO_DINT(Lo);
    DecodeTempTenths := -450 + ((1750 * RawWord) / 65535);
END_FUNCTION

(* Scale capacitive soil/concentration ADC [100..4000] into [0..100]%. *)
FUNCTION ScaleSoilPct : DINT
    VAR_INPUT
        AdcVal : DINT;
    END_VAR
    VAR_TEMP
        Pct : DINT;
    END_VAR
    Pct := ((3200 - AdcVal) * 100) / 2000;
    IF Pct < 0 THEN
        Pct := 0;
    ELSIF Pct > 100 THEN
        Pct := 100;
    END_IF;
    ScaleSoilPct := Pct;
END_FUNCTION

(* Step one cyclic dosing scan: async 15 ms conversion, hysteresis, alarms, and watchdogs. *)
FUNCTION StepDosingCycle : BOOL
    VAR_INPUT
        CurMs : DINT;
        ManualIn : BOOL;
        ResetIn : BOOL;
        TankLowIn : BOOL;
        AdcIn : DINT;
        AckIn : BOOL;
        B0In : BYTE;
        B1In : BYTE;
        CrcTIn : BYTE;
        B3In : BYTE;
        B4In : BYTE;
        CrcHIn : BYTE;
    END_VAR
    VAR_TEMP
        ResetEdge : BOOL;
        AdcBad : BOOL;
        I2cOk : BOOL;
        CycleBad : BOOL;
        PrevValve : BOOL;
        AnyAlarm : BOOL;
    END_VAR
    NowMs := CurMs;
    ManualCmd := ManualIn;
    ResetCmd := ResetIn;
    TankLow := TankLowIn;
    RawAdc := AdcIn;
    I2cAck := AckIn;
    ShtB0 := B0In;
    ShtB1 := B1In;
    ShtCrcT := CrcTIn;
    ShtB3 := B3In;
    ShtB4 := B4In;
    ShtCrcH := CrcHIn;

    ResetEdge := ResetCmd AND (NOT PrevReset);
    PrevReset := ResetCmd;
    CycleBad := FALSE;
    PrevValve := ValveCmd;

    IF ResetEdge THEN
        SensorFault := FALSE;
        ConsecErrors := 0;
        ValveTimeoutAlarm := FALSE;
        StallFault := FALSE;
        LastDoneMs := CurMs;
        LastPollMs := CurMs - 1000;
        AwaitConv := FALSE;
    END_IF;

    (* Supervision watchdog: if >= 2000 ms passed without a completed cycle, stall and stop feeding WDT. *)
    IF (CurMs - LastDoneMs) >= 2000 THEN
        StallFault := TRUE;
    END_IF;

    IF (NOT AwaitConv) AND ((CurMs - LastPollMs) >= 1000) THEN
        AwaitConv := TRUE;
        MeasStartMs := CurMs;
        LastPollMs := CurMs;
    ELSIF AwaitConv AND ((CurMs - MeasStartMs) >= 15) THEN
        AwaitConv := FALSE;
        AdcBad := (RawAdc < 100) OR (RawAdc > 4000);
        I2cOk := I2cAck AND (ShtCrc8(ShtB0, ShtB1) = BYTE_TO_DINT(ShtCrcT)) AND (ShtCrc8(ShtB3, ShtB4) = BYTE_TO_DINT(ShtCrcH));
        IF AdcBad OR (NOT I2cOk) THEN
            CycleBad := TRUE;
            ConsecErrors := ConsecErrors + 1;
            IF ConsecErrors >= 2 THEN
                SensorFault := TRUE;
            END_IF;
        ELSE
            ConsecErrors := 0;
            SensorFault := FALSE;
            LastDoneMs := CurMs;
            StallFault := FALSE;
            TempTenths := DecodeTempTenths(ShtB0, ShtB1);
            SoilPct := ScaleSoilPct(RawAdc);
            IF TempTenths <= 40 THEN
                FrostLock := TRUE;
            ELSIF TempTenths >= 60 THEN
                FrostLock := FALSE;
            END_IF;
        END_IF;
    END_IF;

    IF ValveCmd AND ((CurMs - ValveOpenStartMs) >= 30000) THEN
        ValveTimeoutAlarm := TRUE;
    END_IF;

    AnyAlarm := TankLow OR FrostLock OR SensorFault OR ValveTimeoutAlarm OR StallFault;
    ManualRejected := ManualCmd AND AnyAlarm;

    IF AnyAlarm OR CycleBad THEN
        ValveCmd := FALSE;
    ELSIF ManualCmd THEN
        ValveCmd := TRUE;
    ELSIF SoilPct < 30 THEN
        ValveCmd := TRUE;
    ELSIF SoilPct >= 55 THEN
        ValveCmd := FALSE;
    END_IF;

    IF ValveCmd AND (NOT PrevValve) THEN
        ValveOpenStartMs := CurMs;
    END_IF;

    AlarmLed := AnyAlarm;
    WdtFeed := NOT StallFault;
    StepDosingCycle := ValveCmd;
END_FUNCTION
(* Main cyclic program body for ST-026 asynchronous chemical dosing station. *)
PROGRAM OB_MAIN
    ValveCmd := StepDosingCycle(NowMs, ManualCmd, ResetCmd, TankLow, RawAdc, I2cAck, ShtB0, ShtB1, ShtCrcT, ShtB3, ShtB4, ShtCrcH);
END_PROGRAM
