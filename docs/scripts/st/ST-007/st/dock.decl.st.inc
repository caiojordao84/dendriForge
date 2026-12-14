(* Logical inputs, lamps and cross-scan state for a single shared lane. *)
VAR_GLOBAL
    Now : TIME := T#0ms;
    ReqIn : BOOL := FALSE;
    ReqOut : BOOL := FALSE;
    Occupied : BOOL := FALSE;

    InGreen : BOOL := FALSE;
    OutGreen : BOOL := FALSE;
    InRed : BOOL := TRUE;
    OutRed : BOOL := TRUE;
    WaitIn : BOOL := FALSE;
    WaitOut : BOOL := FALSE;

    PrevIn : BOOL := FALSE;
    PrevOut : BOOL := FALSE;
    PreferOut : BOOL := FALSE;
    PhaseStart : TIME := T#0ms;
    Phase : INT := INT#0;
END_VAR

PROGRAM OB_MAIN
    VAR CONSTANT
        Clearance : TIME := T#250ms;
        MinGreen : TIME := T#1s;
        FullGreen : TIME := T#3s;
    END_VAR
    VAR
        WantIn : BOOL;
        WantOut : BOOL;
        PickOut : BOOL;
        Elapsed : TIME;
    END_VAR
