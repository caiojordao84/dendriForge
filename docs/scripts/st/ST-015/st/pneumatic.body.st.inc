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
