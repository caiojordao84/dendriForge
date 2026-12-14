FUNCTION LimitPosition : DINT
    VAR_INPUT
        Candidate : DINT;
    END_VAR
    VAR CONSTANT
        Lower : DINT := DINT#-10_000;
        Upper : DINT := DINT#10_000;
    END_VAR
