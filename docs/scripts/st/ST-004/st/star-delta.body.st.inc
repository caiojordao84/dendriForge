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
