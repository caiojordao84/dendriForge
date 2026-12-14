TYPE BottlingStage : (IDLE, FILLING, CAPPING, LABELING, EJECTING, FAULT); END_TYPE

PROGRAM StageProbe
    VAR StageValue : BottlingStage := IDLE; Code : DINT := 0; END_VAR
    CASE StageValue OF
        IDLE: Code := 0;
        FILLING: Code := 1;
        CAPPING: Code := 2;
        LABELING: Code := 3;
        EJECTING: Code := 4;
        FAULT: Code := 5;
    END_CASE;
END_PROGRAM
