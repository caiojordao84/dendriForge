(* Logical I/O and retained state for the multi-sequence pneumatic station. *)
VAR_GLOBAL
    SensorA0 : BOOL := TRUE;
    SensorA1 : BOOL := FALSE;
    SensorB0 : BOOL := TRUE;
    SensorB1 : BOOL := FALSE;
    StartPb : BOOL := FALSE;
    StopPb : BOOL := TRUE;
    EmergencyOk : BOOL := TRUE;
    ResetPb : BOOL := FALSE;
    RecipeSelect : DINT := 0;
    Now : TIME := T#0ms;
    MoveTimeout : TIME := T#3000ms;

    Phase : DINT := 0;
    Fault : DINT := 0;
    StepStart : TIME := T#0ms;
    PrevStart : BOOL := FALSE;
    PrevReset : BOOL := FALSE;

    ValveAExt : BOOL := FALSE;
    ValveARet : BOOL := FALSE;
    ValveBExt : BOOL := FALSE;
    ValveBRet : BOOL := FALSE;
    RunLight : BOOL := FALSE;
    FaultLight : BOOL := FALSE;
    TimeoutLight : BOOL := FALSE;
END_VAR

VAR_GLOBAL RETAIN
    ActiveRecipe : DINT := 0;
    RetainedCycles : DINT := 0;
    LastFault : DINT := 0;
END_VAR

PROGRAM OB_MAIN
    VAR CONSTANT
        PHASE_IDLE : DINT := 0;
        PHASE_STEP1 : DINT := 1;
        PHASE_STEP2 : DINT := 2;
        PHASE_STEP3 : DINT := 3;
        PHASE_STEP4 : DINT := 4;
        PHASE_FAULT : DINT := 5;
        FAULT_NONE : DINT := 0;
        FAULT_EMERGENCY : DINT := 1;
        FAULT_SENSOR_CONFLICT : DINT := 2;
        FAULT_LIMIT_TIMEOUT : DINT := 3;
        FAULT_INVALID_RECIPE : DINT := 4;
    END_VAR

    VAR
        StartEdge : BOOL;
        ResetEdge : BOOL;
        SensorConflict : BOOL;
        AtHome : BOOL;
        CycleActive : BOOL;
        StepDone : BOOL;
        TimedOut : BOOL;
        RawAExt : BOOL;
        RawARet : BOOL;
        RawBExt : BOOL;
        RawBRet : BOOL;
    END_VAR
