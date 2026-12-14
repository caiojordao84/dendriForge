(* Logical I/O and timer instances for a cyclic star-delta PLC task. *)
VAR_GLOBAL
    StartCmd : BOOL := FALSE;
    EmergencyOk : BOOL := TRUE;
    HornTime : TIME := T#500ms;
    StarTime : TIME := T#3000ms;
    DeadTime : TIME := T#200ms;
    FanTime : TIME := T#2000ms;

    HornTimer : TP;
    StarTimer : TON;
    DeltaTimer : TON;
    FanTimer : TOF;

    MainContactor : BOOL := FALSE;
    StarContactor : BOOL := FALSE;
    DeltaContactor : BOOL := FALSE;
    WarningHorn : BOOL := FALSE;
    CoolingFan : BOOL := FALSE;
    HornElapsed : TIME := T#0ms;
    StarElapsed : TIME := T#0ms;
    DeltaElapsed : TIME := T#0ms;
    FanElapsed : TIME := T#0ms;
END_VAR

PROGRAM OB_MAIN
    VAR
        PresetsValid : BOOL;
        RunEnabled : BOOL;
    END_VAR

    VAR CONSTANT
        ZeroTime : TIME := T#0ms;
    END_VAR
