(* Boundary probe for typed TYPE enumerations with CASE and VAR_GLOBAL RETAIN.
   Parses and round-trips cleanly in dendri-lang-st and compiles in RuSTy 1.0.8;
   dendri-validate currently reports ERR_UNDECLARED_SYMBOL on enum variants. *)
TYPE
    RecipeMode : DINT (
        RECIPE_CROSS := 0,
        RECIPE_SEQUENTIAL := 1,
        RECIPE_DUAL_CLAMP := 2,
        RECIPE_CLAMP_PRESS := 3
    );
    StationPhase : DINT (
        PHASE_IDLE := 0,
        PHASE_STEP1 := 1,
        PHASE_STEP2 := 2,
        PHASE_STEP3 := 3,
        PHASE_STEP4 := 4,
        PHASE_FAULT := 5
    );
    FaultCode : DINT (
        FAULT_NONE := 0,
        FAULT_EMERGENCY := 1,
        FAULT_SENSOR_CONFLICT := 2,
        FAULT_LIMIT_TIMEOUT := 3,
        FAULT_INVALID_RECIPE := 4
    );
END_TYPE

VAR_GLOBAL RETAIN
    ActiveRecipe : RecipeMode := RECIPE_CROSS;
    LastFault : FaultCode := FAULT_NONE;
END_VAR

PROGRAM OB_MAIN
    VAR
        Phase : StationPhase := PHASE_IDLE;
        ValveAExt : BOOL := FALSE;
        ValveBExt : BOOL := FALSE;
    END_VAR
    CASE ActiveRecipe OF
        RECIPE_CROSS:
            Phase := PHASE_STEP1;
            ValveAExt := TRUE;
            ValveBExt := FALSE;
        RECIPE_SEQUENTIAL:
            Phase := PHASE_STEP1;
            ValveAExt := TRUE;
            ValveBExt := FALSE;
        RECIPE_DUAL_CLAMP:
            Phase := PHASE_STEP1;
            ValveAExt := TRUE;
            ValveBExt := TRUE;
        RECIPE_CLAMP_PRESS:
            Phase := PHASE_STEP1;
            ValveAExt := TRUE;
            ValveBExt := FALSE;
        ELSE
            LastFault := FAULT_INVALID_RECIPE;
            Phase := PHASE_FAULT;
            ValveAExt := FALSE;
            ValveBExt := FALSE;
    END_CASE;
END_PROGRAM
