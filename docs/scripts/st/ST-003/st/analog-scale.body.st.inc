    (* Two-point live-zero scaling across Pico, ESP32 and Uno hardware profiles. *)
    LocalOutMax := ProfileOutMax(Profile);
    LocalDuty := CalcDutyOut(Enable, Profile, RawAdc);

    // Gate outputs to safe zeros when Enable is FALSE; otherwise emit scaled values.
    OutputEnabled := Enable;
    OutMax := LocalOutMax;
    UnderRange := CalcUnderRange(Enable, Profile, RawAdc);
    OverRange := CalcOverRange(Enable, Profile, RawAdc);
    VoltageMv := CalcVoltageMv(Enable, Profile, RawAdc);
    DutyOut := LocalDuty;
    RatioNum := CalcRatioNum(Enable, LocalDuty, LocalOutMax);
    RatioDen := CalcRatioDen(Enable, LocalDuty, LocalOutMax);
END_PROGRAM
