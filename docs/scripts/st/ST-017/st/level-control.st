(* Logical I/O and state memory for ST-017 dual-variant industrial level controller. *)
VAR_GLOBAL
    PlantVariant : DINT := DINT#0;
    StartPb : BOOL := FALSE;
    StopPb : BOOL := TRUE;
    EmergencyOk : BOOL := TRUE;
    ResetPb : BOOL := FALSE;
    SilencePb : BOOL := FALSE;
    HighCapacity : BOOL := FALSE;
    EnablePurge : BOOL := TRUE;
    LevelPercent : DINT := DINT#50;
    SensorLow : BOOL := FALSE;
    SensorHigh : BOOL := FALSE;
    SensorCrit : BOOL := FALSE;

    State : DINT := DINT#0;
    FillCmd : BOOL := FALSE;
    PurgeCmd : BOOL := FALSE;
    FillLight : BOOL := FALSE;
    LevelOkLight : BOOL := FALSE;
    AlarmLight : BOOL := FALSE;
    Buzzer : BOOL := FALSE;
    FaultLatched : BOOL := FALSE;
    BuzzerMuted : BOOL := FALSE;

    PrevReset : BOOL := FALSE;
    PrevSilence : BOOL := FALSE;
    PrevAlarmCode : DINT := DINT#0;
END_VAR

(* Detect physically contradictory floats or analog out-of-range faults with early RETURN. *)
FUNCTION DetectSensorFault : BOOL
    VAR_INPUT
        Variant : DINT;
        LevelPct : DINT;
        LowS : BOOL;
        HighS : BOOL;
        CritS : BOOL;
    END_VAR
    IF HighS AND (NOT LowS) THEN
        DetectSensorFault := TRUE;
        RETURN;
    END_IF;
    IF CritS AND ((NOT HighS) OR (NOT LowS)) THEN
        DetectSensorFault := TRUE;
        RETURN;
    END_IF;
    IF (Variant = DINT#0) AND ((LevelPct < DINT#0) OR (LevelPct > DINT#100)) THEN
        DetectSensorFault := TRUE;
        RETURN;
    END_IF;
    DetectSensorFault := FALSE;
END_FUNCTION

(* Evaluate Reservoir (Variant 0) next state with configurable hysteresis and early RETURN. *)
FUNCTION EvaluateReservoirNext : DINT
    VAR_INPUT
        CurState : DINT;
        LevelPct : DINT;
        CritS : BOOL;
        HighCap : BOOL;
    END_VAR
    VAR_TEMP
        LowTh : DINT;
        HighTh : DINT;
        MaxTh : DINT;
    END_VAR
    LowTh := DINT#25;
    HighTh := DINT#75;
    MaxTh := DINT#90;
    IF HighCap THEN
        LowTh := DINT#35;
        HighTh := DINT#85;
        MaxTh := DINT#92;
    END_IF;

    IF (LevelPct >= MaxTh) OR CritS THEN
        EvaluateReservoirNext := DINT#3;
        RETURN;
    END_IF;
    IF (CurState = DINT#3) AND (LevelPct > HighTh) THEN
        EvaluateReservoirNext := DINT#3;
        RETURN;
    END_IF;
    IF LevelPct < LowTh THEN
        EvaluateReservoirNext := DINT#1;
        RETURN;
    END_IF;
    IF LevelPct >= HighTh THEN
        EvaluateReservoirNext := DINT#2;
        RETURN;
    END_IF;
    IF CurState = DINT#1 THEN
        EvaluateReservoirNext := DINT#1;
        RETURN;
    END_IF;
    EvaluateReservoirNext := DINT#2;
END_FUNCTION

(* Evaluate Port Grain Silo (Variant 1) next state over 3 discrete floats with early RETURN. *)
FUNCTION EvaluateSiloNext : DINT
    VAR_INPUT
        CurState : DINT;
        LowS : BOOL;
        HighS : BOOL;
        CritS : BOOL;
        PurgeEn : BOOL;
    END_VAR
    IF CritS AND PurgeEn THEN
        EvaluateSiloNext := DINT#3;
        RETURN;
    END_IF;
    IF (CurState = DINT#3) AND HighS AND PurgeEn THEN
        EvaluateSiloNext := DINT#3;
        RETURN;
    END_IF;
    IF NOT LowS THEN
        EvaluateSiloNext := DINT#1;
        RETURN;
    END_IF;
    IF HighS THEN
        EvaluateSiloNext := DINT#2;
        RETURN;
    END_IF;
    IF CurState = DINT#1 THEN
        EvaluateSiloNext := DINT#1;
        RETURN;
    END_IF;
    EvaluateSiloNext := DINT#2;
END_FUNCTION

(* Enforce break-before-make mutual exclusion for the fill valve / feed conveyor. *)
FUNCTION SafeFillCmd : BOOL
    VAR_INPUT
        NextState : DINT;
        PurgeOut : BOOL;
    END_VAR
    IF PurgeOut THEN
        SafeFillCmd := FALSE;
        RETURN;
    END_IF;
    SafeFillCmd := (NextState = DINT#1);
END_FUNCTION

(* Enforce break-before-make mutual exclusion for the discard valve / purge gate. *)
FUNCTION SafePurgeCmd : BOOL
    VAR_INPUT
        NextState : DINT;
        PurgeEn : BOOL;
    END_VAR
    IF NOT PurgeEn THEN
        SafePurgeCmd := FALSE;
        RETURN;
    END_IF;
    SafePurgeCmd := (NextState = DINT#3);
END_FUNCTION

(* Execute one deterministic industrial level control scan and update all outputs. *)
FUNCTION StepLevelCycle : DINT
    VAR_INPUT
        Variant : DINT;
        StartIn : BOOL;
        StopIn : BOOL;
        EmergIn : BOOL;
        ResetIn : BOOL;
        SilenceIn : BOOL;
        HighCap : BOOL;
        PurgeEn : BOOL;
        LevelPct : DINT;
        LowS : BOOL;
        HighS : BOOL;
        CritS : BOOL;
    END_VAR
    VAR_TEMP
        ResetRise : BOOL;
        SilenceRise : BOOL;
        SensorBad : BOOL;
        NextState : DINT;
        AlarmCode : DINT;
        AlarmNow : BOOL;
        PurgeActive : BOOL;
    END_VAR
    ResetRise := ResetIn AND (NOT PrevReset);
    SilenceRise := SilenceIn AND (NOT PrevSilence);
    SensorBad := DetectSensorFault(Variant, LevelPct, LowS, HighS, CritS);
    NextState := State;

    IF NOT EmergIn THEN
        NextState := DINT#5;
        FaultLatched := TRUE;
    ELSIF SensorBad THEN
        NextState := DINT#4;
        FaultLatched := TRUE;
    ELSIF (State = DINT#5) OR (State = DINT#4) OR FaultLatched THEN
        IF ResetRise THEN
            FaultLatched := FALSE;
            IF (Variant = DINT#0) AND (NOT StopIn) THEN
                NextState := DINT#0;
            ELSIF Variant = DINT#0 THEN
                IF StartIn THEN
                    NextState := EvaluateReservoirNext(DINT#2, LevelPct, CritS, HighCap);
                ELSE
                    NextState := DINT#0;
                END_IF;
            ELSE
                NextState := EvaluateSiloNext(DINT#2, LowS, HighS, CritS, PurgeEn);
            END_IF;
        END_IF;
    ELSIF Variant = DINT#0 THEN
        IF NOT StopIn THEN
            NextState := DINT#0;
        ELSIF (State = DINT#0) AND (NOT StartIn) THEN
            NextState := DINT#0;
        ELSE
            NextState := EvaluateReservoirNext(State, LevelPct, CritS, HighCap);
        END_IF;
    ELSE
        NextState := EvaluateSiloNext(State, LowS, HighS, CritS, PurgeEn);
    END_IF;

    PurgeActive := SafePurgeCmd(NextState, PurgeEn OR (Variant = DINT#0));
    PurgeCmd := PurgeActive;
    FillCmd := SafeFillCmd(NextState, PurgeActive);

    AlarmCode := DINT#0;
    IF (NextState = DINT#5) OR (NextState = DINT#4) OR (NextState = DINT#3) THEN
        AlarmCode := NextState;
    ELSIF (Variant = DINT#1) AND CritS THEN
        AlarmCode := DINT#6;
    END_IF;
    AlarmNow := AlarmCode <> DINT#0;

    IF NOT AlarmNow THEN
        BuzzerMuted := FALSE;
    ELSIF AlarmCode <> PrevAlarmCode THEN
        BuzzerMuted := FALSE;
    ELSIF SilenceRise THEN
        BuzzerMuted := TRUE;
    END_IF;

    State := NextState;
    FillLight := FillCmd;
    LevelOkLight := (NextState = DINT#2) AND (NOT AlarmNow);
    AlarmLight := AlarmNow;
    Buzzer := AlarmNow AND (NOT BuzzerMuted);

    PrevReset := ResetIn;
    PrevSilence := SilenceIn;
    PrevAlarmCode := AlarmCode;
    StepLevelCycle := NextState;
END_FUNCTION

PROGRAM OB_MAIN
    VAR_TEMP
        ActiveState : DINT := DINT#0;
    END_VAR    ActiveState := StepLevelCycle(
        PlantVariant,
        StartPb,
        StopPb,
        EmergencyOk,
        ResetPb,
        SilencePb,
        HighCapacity,
        EnablePurge,
        LevelPercent,
        SensorLow,
        SensorHigh,
        SensorCrit
    );
END_PROGRAM
