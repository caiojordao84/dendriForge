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
    (* Positive star and dead-time presets prevent zero-gap switchover. *)
    PresetsValid := (StarTime > ZeroTime) AND (DeadTime > ZeroTime)
        AND (HornTime >= ZeroTime) AND (FanTime >= ZeroTime);
    RunEnabled := StartCmd AND EmergencyOk AND PresetsValid;

    HornTimer(IN := RunEnabled, PT := HornTime);
    StarTimer(IN := RunEnabled, PT := StarTime);
    DeltaTimer(IN := RunEnabled, PT := StarTime + DeadTime);

    // Mutual exclusion: Delta requires StarTimer.Q and DeltaTimer.Q while Star is open.
    MainContactor := RunEnabled;
    StarContactor := RunEnabled AND (NOT StarTimer.Q);
    DeltaContactor := RunEnabled AND StarTimer.Q AND DeltaTimer.Q AND (NOT StarContactor);

    /* Post-stop cooling fan continues for FanTime after KM1 drops. */
    FanTimer(IN := MainContactor, PT := FanTime);

    WarningHorn := HornTimer.Q;
    CoolingFan := FanTimer.Q;
    HornElapsed := HornTimer.ET;
    StarElapsed := StarTimer.ET;
    DeltaElapsed := DeltaTimer.ET;
    FanElapsed := FanTimer.ET;
END_PROGRAM
