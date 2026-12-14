FUNCTION StepStatus : UINT
    VAR_INPUT
        Current : DINT;
        Reverse : BOOL;
        Rebase : BOOL;
    END_VAR
    VAR CONSTANT
        Lower : DINT := DINT#-10_000;
        Upper : DINT := DINT#10_000;
        UpperFlag : UINT := UINT#2#001;
        LowerFlag : UINT := UINT#2#010;
        DirectionOne : WORD := WORD#2#1;
    END_VAR
