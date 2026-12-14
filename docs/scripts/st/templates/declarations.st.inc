PROGRAM OB_MAIN
    (* Variable declarations. *)
    VAR
        Enable : BOOL := FALSE;
        Measured : DINT := 0;
        OutputActive : BOOL := FALSE;
    END_VAR

    VAR CONSTANT
        Threshold : DINT := 100;
    END_VAR

