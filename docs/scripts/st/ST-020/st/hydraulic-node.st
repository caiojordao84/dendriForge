(* Logical I/O, circular sliding-window buffers, and diagnostics for ST-020 hydraulic sensor node. *)
VAR_GLOBAL
    NowMs : DINT := 0;
    ResetCmd : BOOL := FALSE;
    RawTemp : DINT := 450;
    RawPress : DINT := 1200;
    RawCurr : DINT := 800;

    LastSampleMs : DINT := -20;
    SampledThisScan : BOOL := FALSE;

    TempAvg : DINT := 0;
    TempC : DINT := 0;
    TempCount : DINT := 0;
    TempLowAlarm : BOOL := FALSE;
    TempHighAlarm : BOOL := FALSE;
    TempFault : BOOL := FALSE;

    PressAvg : DINT := 0;
    PressBar : DINT := 0;
    PressCount : DINT := 0;
    PressLowAlarm : BOOL := FALSE;
    PressHighAlarm : BOOL := FALSE;
    PressFault : BOOL := FALSE;

    CurrAvg : DINT := 0;
    CurrA : DINT := 0;
    CurrCount : DINT := 0;
    CurrLowAlarm : BOOL := FALSE;
    CurrHighAlarm : BOOL := FALSE;
    CurrFault : BOOL := FALSE;

    AnyProcessAlarm : BOOL := FALSE;
    AnySensorFault : BOOL := FALSE;

    (* Shared circular buffers for 3 channels x 4 samples = 12 slots. *)
    WinBuf : ARRAY[0..11] OF DINT;
    WinHead : ARRAY[0..2] OF DINT;
    WinCount : ARRAY[0..2] OF DINT;
    WinSum : ARRAY[0..2] OF DINT;
END_VAR

(* Compute elapsed milliseconds since last sample without wrap-around overflow in positive scans. *)
FUNCTION CalcElapsedMs : DINT
    VAR_INPUT
        CurMs : DINT;
        PrevMs : DINT;
    END_VAR
    CalcElapsedMs := CurMs - PrevMs;
END_FUNCTION

(* Copy a typed DINT value for Ladder state updates. *)
FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val;
END_FUNCTION

(* Compute integer rational engineering value: (avg * num) / den. *)
FUNCTION ScaleRational : DINT
    VAR_INPUT
        RawAvg : DINT;
        Num : DINT;
        Den : DINT;
    END_VAR
    IF Den = 0 THEN
        ScaleRational := 0;
        RETURN;
    END_IF;
    ScaleRational := (RawAvg * Num) / Den;
END_FUNCTION

(* Update a circular buffer slot and sliding sum via VAR_IN_OUT parameters. *)
FUNCTION AdvanceSlidingWindow : DINT
    VAR_INPUT
        NewRaw : DINT;
        OldSlot : DINT;
    END_VAR
    VAR_IN_OUT
        Head : DINT;
        Count : DINT;
        Sum : DINT;
    END_VAR
    IF Count < 4 THEN
        Sum := Sum + NewRaw;
        Count := Count + 1;
    ELSE
        Sum := Sum - OldSlot + NewRaw;
    END_IF;
    Head := (Head + 1) MOD 4;
    AdvanceSlidingWindow := Sum / Count;
END_FUNCTION

(* Push a valid sample into channel ChIdx (0..2) circular buffer and return integer filtered average. *)
FUNCTION PushChannelSample : DINT
    VAR_INPUT
        ChIdx : DINT;
        RawVal : DINT;
    END_VAR
    VAR_TEMP
        Slot : DINT;
        OldVal : DINT;
        HeadVal : DINT;
        CntVal : DINT;
        SumVal : DINT;
        AvgVal : DINT;
    END_VAR
    HeadVal := WinHead[ChIdx];
    CntVal := WinCount[ChIdx];
    SumVal := WinSum[ChIdx];
    Slot := ChIdx * 4 + HeadVal;
    OldVal := WinBuf[Slot];
    WinBuf[Slot] := RawVal;
    AvgVal := AdvanceSlidingWindow(RawVal, OldVal, HeadVal, CntVal, SumVal);
    WinHead[ChIdx] := HeadVal;
    WinCount[ChIdx] := CntVal;
    WinSum[ChIdx] := SumVal;
    PushChannelSample := AvgVal;
END_FUNCTION

(* Read the active window sample count for channel ChIdx (0..2). *)
FUNCTION GetChannelCount : DINT
    VAR_INPUT
        ChIdx : DINT;
    END_VAR
    GetChannelCount := WinCount[ChIdx];
END_FUNCTION

(* Reset all circular windows, engineering outputs, alarms, and faults. *)
FUNCTION ResetHydraulicNode : DINT
    VAR_INPUT
        CurMs : DINT;
    END_VAR
    VAR_TEMP
        Ch : DINT;
        Slot : DINT;
    END_VAR
    FOR Ch := 0 TO 2 BY 1 DO
        WinHead[Ch] := 0;
        WinCount[Ch] := 0;
        WinSum[Ch] := 0;
    END_FOR;
    FOR Slot := 0 TO 11 BY 1 DO
        WinBuf[Slot] := 0;
    END_FOR;
    TempAvg := 0;
    TempC := 0;
    TempCount := 0;
    TempLowAlarm := FALSE;
    TempHighAlarm := FALSE;
    TempFault := FALSE;
    PressAvg := 0;
    PressBar := 0;
    PressCount := 0;
    PressLowAlarm := FALSE;
    PressHighAlarm := FALSE;
    PressFault := FALSE;
    CurrAvg := 0;
    CurrA := 0;
    CurrCount := 0;
    CurrLowAlarm := FALSE;
    CurrHighAlarm := FALSE;
    CurrFault := FALSE;
    AnyProcessAlarm := FALSE;
    AnySensorFault := FALSE;
    SampledThisScan := FALSE;
    LastSampleMs := CurMs;
    ResetHydraulicNode := 0;
END_FUNCTION

(* Step one non-blocking 20 ms scan across all three hydraulic sensor channels. *)
FUNCTION StepHydraulicCycle : BOOL
    VAR_INPUT
        CurMs : DINT;
        ResetIn : BOOL;
        RawTempIn : DINT;
        RawPressIn : DINT;
        RawCurrIn : DINT;
    END_VAR
    VAR_TEMP
        DummyReset : DINT;
        Elapsed : DINT;
        TempBad : BOOL;
        PressBad : BOOL;
        CurrBad : BOOL;
    END_VAR
    IF ResetIn THEN
        DummyReset := ResetHydraulicNode(CurMs);
        StepHydraulicCycle := FALSE;
        RETURN;
    END_IF;

    Elapsed := CalcElapsedMs(CurMs, LastSampleMs);
    IF Elapsed < 20 THEN
        SampledThisScan := FALSE;
        StepHydraulicCycle := FALSE;
        RETURN;
    END_IF;

    SampledThisScan := TRUE;
    LastSampleMs := CurMs;

    (* Channel 0: Oil Temperature (0..1200 ddegC -> degC / 10, low <= 150, high >= 750) *)
    TempBad := (RawTempIn < 0) OR (RawTempIn > 1200);
    TempFault := TempBad;
    IF NOT TempBad THEN
        TempAvg := PushChannelSample(0, RawTempIn);
        TempCount := WinCount[0];
        TempC := ScaleRational(TempAvg, 1, 10);
    END_IF;
    TempLowAlarm := (TempCount > 0) AND (TempAvg <= 150);
    TempHighAlarm := (TempCount > 0) AND (TempAvg >= 750);

    (* Channel 1: Line Pressure (0..2500 dbar -> bar / 10, low <= 500, high >= 2000) *)
    PressBad := (RawPressIn < 0) OR (RawPressIn > 2500);
    PressFault := PressBad;
    IF NOT PressBad THEN
        PressAvg := PushChannelSample(1, RawPressIn);
        PressCount := WinCount[1];
        PressBar := ScaleRational(PressAvg, 1, 10);
    END_IF;
    PressLowAlarm := (PressCount > 0) AND (PressAvg <= 500);
    PressHighAlarm := (PressCount > 0) AND (PressAvg >= 2000);

    (* Channel 2: Pump Current (0..2500 cA -> A / 100, low <= 100, high >= 1500) *)
    CurrBad := (RawCurrIn < 0) OR (RawCurrIn > 2500);
    CurrFault := CurrBad;
    IF NOT CurrBad THEN
        CurrAvg := PushChannelSample(2, RawCurrIn);
        CurrCount := WinCount[2];
        CurrA := ScaleRational(CurrAvg, 1, 100);
    END_IF;
    CurrLowAlarm := (CurrCount > 0) AND (CurrAvg <= 100);
    CurrHighAlarm := (CurrCount > 0) AND (CurrAvg >= 1500);

    AnyProcessAlarm := TempLowAlarm OR TempHighAlarm OR PressLowAlarm OR PressHighAlarm OR CurrLowAlarm OR CurrHighAlarm;
    AnySensorFault := TempFault OR PressFault OR CurrFault;
    StepHydraulicCycle := TRUE;
END_FUNCTION
(* Main cyclic program body for ST-020 hydraulic sensor node. *)
PROGRAM OB_MAIN
    SampledThisScan := StepHydraulicCycle(NowMs, ResetCmd, RawTemp, RawPress, RawCurr);
END_PROGRAM
