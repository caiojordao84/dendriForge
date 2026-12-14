FUNCTION_BLOCK Recipe
    VAR
        BatchSize : DINT := 12;
    END_VAR
    PROPERTY Size : DINT
        GET
            Size := BatchSize;
        END_GET
    END_PROPERTY
END_FUNCTION_BLOCK

PROGRAM OB_MAIN
END_PROGRAM
