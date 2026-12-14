(* Recipe decoder and step evaluators for the multi-sequence pneumatic station. *)
FUNCTION DecodeRecipe : DINT
    VAR_INPUT
        SelectCode : DINT;
    END_VAR
    CASE SelectCode OF
        0: (* RECIPE_CROSS *)
            DecodeRecipe := 0;
        1: (* RECIPE_SEQUENTIAL *)
            DecodeRecipe := 1;
        2: (* RECIPE_DUAL_CLAMP *)
            DecodeRecipe := 2;
        3: (* RECIPE_CLAMP_PRESS *)
            DecodeRecipe := 3;
        ELSE
            DecodeRecipe := 0;
    END_CASE;
END_FUNCTION

FUNCTION StepTargetsMet : BOOL
    VAR_INPUT
        Recipe : DINT;
        CurrentPhase : DINT;
        A0 : BOOL;
        A1 : BOOL;
        B0 : BOOL;
        B1 : BOOL;
    END_VAR
    (* Evaluate limit switches required for the active recipe step. *)
    StepTargetsMet := FALSE;
    CASE Recipe OF
        0: (* RECIPE_CROSS: A+ B+ A- B- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0);
                2:
                    StepTargetsMet := B1 AND (NOT B0);
                3:
                    StepTargetsMet := A0 AND (NOT A1);
                4:
                    StepTargetsMet := B0 AND (NOT B1);
            END_CASE;
        1: (* RECIPE_SEQUENTIAL: A+ A- B+ B- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0);
                2:
                    StepTargetsMet := A0 AND (NOT A1);
                3:
                    StepTargetsMet := B1 AND (NOT B0);
                4:
                    StepTargetsMet := B0 AND (NOT B1);
            END_CASE;
        2: (* RECIPE_DUAL_CLAMP: (A+ B+) A- B- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0) AND B1 AND (NOT B0);
                2:
                    StepTargetsMet := A0 AND (NOT A1);
                3:
                    StepTargetsMet := B0 AND (NOT B1);
            END_CASE;
        3: (* RECIPE_CLAMP_PRESS: A+ B+ B- A- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0);
                2:
                    StepTargetsMet := B1 AND (NOT B0);
                3:
                    StepTargetsMet := B0 AND (NOT B1);
                4:
                    StepTargetsMet := A0 AND (NOT A1);
            END_CASE;
    END_CASE;
END_FUNCTION

FUNCTION IsLastStep : BOOL
    VAR_INPUT
        Recipe : DINT;
        CurrentPhase : DINT;
    END_VAR
    CASE Recipe OF
        2: (* RECIPE_DUAL_CLAMP *)
            IsLastStep := CurrentPhase = 3;
        ELSE
            IsLastStep := CurrentPhase = 4;
    END_CASE;
END_FUNCTION

FUNCTION CoilDemand : BOOL
    VAR_INPUT
        Recipe : DINT;
        CurrentPhase : DINT;
        CoilSlot : DINT;
    END_VAR
    // CoilSlot: 0 = A+, 1 = A-, 2 = B+, 3 = B-.
    CoilDemand := FALSE;
    CASE Recipe OF
        0: (* RECIPE_CROSS: A+ B+ A- B- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := CoilSlot = 0;
                2:
                    CoilDemand := CoilSlot = 2;
                3:
                    CoilDemand := CoilSlot = 1;
                4:
                    CoilDemand := CoilSlot = 3;
            END_CASE;
        1: (* RECIPE_SEQUENTIAL: A+ A- B+ B- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := CoilSlot = 0;
                2:
                    CoilDemand := CoilSlot = 1;
                3:
                    CoilDemand := CoilSlot = 2;
                4:
                    CoilDemand := CoilSlot = 3;
            END_CASE;
        2: (* RECIPE_DUAL_CLAMP: (A+ B+) A- B- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := (CoilSlot = 0) OR (CoilSlot = 2);
                2:
                    CoilDemand := CoilSlot = 1;
                3:
                    CoilDemand := CoilSlot = 3;
            END_CASE;
        3: (* RECIPE_CLAMP_PRESS: A+ B+ B- A- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := CoilSlot = 0;
                2:
                    CoilDemand := CoilSlot = 2;
                3:
                    CoilDemand := CoilSlot = 3;
                4:
                    CoilDemand := CoilSlot = 1;
            END_CASE;
    END_CASE;
END_FUNCTION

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
    StartEdge := StartPb AND (NOT PrevStart);
    ResetEdge := ResetPb AND (NOT PrevReset);
    SensorConflict := (SensorA0 AND SensorA1) OR (SensorB0 AND SensorB1);
    AtHome := SensorA0 AND (NOT SensorA1) AND SensorB0 AND (NOT SensorB1);
    CycleActive := (Phase = PHASE_STEP1) OR (Phase = PHASE_STEP2)
        OR (Phase = PHASE_STEP3) OR (Phase = PHASE_STEP4);
    StepDone := StepTargetsMet(ActiveRecipe, Phase, SensorA0, SensorA1, SensorB0, SensorB1);
    TimedOut := CycleActive AND (((Now - StepStart) > MoveTimeout)
        OR ((NOT StepDone) AND ((Now - StepStart) >= MoveTimeout)));

    /* Emergency stop and limit-switch conflicts override active motion immediately. */
    IF NOT EmergencyOk THEN
        Phase := PHASE_FAULT;
        Fault := FAULT_EMERGENCY;
        LastFault := FAULT_EMERGENCY;
    ELSIF SensorConflict THEN
        Phase := PHASE_FAULT;
        Fault := FAULT_SENSOR_CONFLICT;
        LastFault := FAULT_SENSOR_CONFLICT;
    ELSIF Phase = PHASE_FAULT THEN
        IF ResetEdge THEN
            Fault := FAULT_NONE;
            Phase := PHASE_IDLE;
        END_IF;
    ELSIF CycleActive AND (NOT StopPb) THEN
        Phase := PHASE_IDLE;
    ELSIF Phase = PHASE_IDLE THEN
        IF StartEdge AND StopPb AND AtHome THEN
            IF (RecipeSelect < 0) OR (RecipeSelect > 3) THEN
                Phase := PHASE_FAULT;
                Fault := FAULT_INVALID_RECIPE;
                LastFault := FAULT_INVALID_RECIPE;
            ELSE
                ActiveRecipe := DecodeRecipe(RecipeSelect);
                Phase := PHASE_STEP1;
                StepStart := Now;
            END_IF;
        END_IF;
    ELSIF TimedOut THEN
        Phase := PHASE_FAULT;
        Fault := FAULT_LIMIT_TIMEOUT;
        LastFault := FAULT_LIMIT_TIMEOUT;
    ELSIF StepDone THEN
        IF IsLastStep(ActiveRecipe, Phase) THEN
            RetainedCycles := RetainedCycles + 1;
            Phase := PHASE_IDLE;
        ELSE
            CASE Phase OF
                1:
                    Phase := PHASE_STEP2;
                2:
                    Phase := PHASE_STEP3;
                3:
                    Phase := PHASE_STEP4;
                ELSE
                    Phase := PHASE_IDLE;
            END_CASE;
            StepStart := Now;
        END_IF;
    END_IF;

    // Interlock opposing solenoids before writing physical valve outputs.
    RawAExt := CoilDemand(ActiveRecipe, Phase, 0);
    RawARet := CoilDemand(ActiveRecipe, Phase, 1);
    RawBExt := CoilDemand(ActiveRecipe, Phase, 2);
    RawBRet := CoilDemand(ActiveRecipe, Phase, 3);

    ValveAExt := RawAExt AND (NOT RawARet);
    ValveARet := RawARet AND (NOT RawAExt);
    ValveBExt := RawBExt AND (NOT RawBRet);
    ValveBRet := RawBRet AND (NOT RawBExt);

    RunLight := (Phase = PHASE_STEP1) OR (Phase = PHASE_STEP2)
        OR (Phase = PHASE_STEP3) OR (Phase = PHASE_STEP4);
    FaultLight := Phase = PHASE_FAULT;
    TimeoutLight := (Phase = PHASE_FAULT) AND (Fault = FAULT_LIMIT_TIMEOUT);

    PrevStart := StartPb;
    PrevReset := ResetPb;
END_PROGRAM
