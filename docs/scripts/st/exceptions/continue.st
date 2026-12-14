VAR_GLOBAL
    Total : DINT;
END_VAR

PROGRAM OB_MAIN
    VAR
        Index : DINT;
    END_VAR
    Total := 0;
    FOR Index := 1 TO 3 DO
        IF Index = 2 THEN
            CONTINUE;
        END_IF;
        Total := Total + Index;
    END_FOR;
END_PROGRAM
