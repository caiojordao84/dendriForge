(* Logical I/O. Map these variables in the PLC application. *)
VAR_GLOBAL
    AlarmRequest : BOOL := FALSE;
    ActiveHigh : BOOL := TRUE;
    Now : TIME := T#0ms;
    OnTime : TIME := T#500ms;
    OffTime : TIME := T#500ms;
    LampOn : BOOL := FALSE;
    LampLevel : BOOL := FALSE;
    PhaseStart : TIME := T#0ms;
    WasRunning : BOOL := FALSE;
END_VAR

PROGRAM OB_MAIN
    VAR
        Ready : BOOL;
        Toggle : BOOL;
    END_VAR

    VAR CONSTANT
        ZeroTime : TIME := T#0ms;
    END_VAR
