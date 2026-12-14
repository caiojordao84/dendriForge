    (* Check PT100 range and latch fault counter on rising sensor fault edge. *)
    FaultNow := CheckSensorFault(TempTenths);
    FaultCount := NextFaultCount(FaultNow, PrevSensorFault, FaultCount);
    PrevSensorFault := FaultNow;
    SensorFault := FaultNow;

    (* Evaluate TON guards once per scan using current state before updating outputs. *)
    RestartGuard(IN := Enable AND HadRun AND (NOT CompressorOn), PT := MinOffDelay);
    MaxRunGuard(IN := Enable AND CompressorOn, PT := MaxRunTime);

    NextLockout := NextRunLockout(Enable, RunLockout, FaultReset, FaultNow, MaxRunGuard.Q);
    WantCool := Enable AND WantCooling(TempTenths, CompressorOn, FaultNow OR NextLockout);
    NeedDelay := CalcRestartBlocked(Enable, WantCool, CompressorOn, HadRun, RestartGuard.Q);
    NextComp := WantCool AND (NOT NeedDelay);

    // Commit control outputs and timer telemetry.
    RunLockout := NextLockout;
    RestartBlocked := NeedDelay;
    CompressorOn := NextComp;
    HadRun := Enable AND (HadRun OR NextComp);
    OffElapsed := RestartGuard.ET;
    RunElapsed := MaxRunGuard.ET;
END_PROGRAM
