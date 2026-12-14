(* Isolated VAR_GLOBAL / VAR_EXTERNAL boundary probe for ST-026. *)
VAR_GLOBAL
    BusVoltageMv : DINT := 3300;
END_VAR

PROGRAM OB_MAIN
    VAR_EXTERNAL
        BusVoltageMv : DINT;
    END_VAR
END_PROGRAM
