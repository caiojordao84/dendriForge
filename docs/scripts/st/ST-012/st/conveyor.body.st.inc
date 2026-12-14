    (* Sample rising edges once per scan so held buttons/sensors emit single counts. *)
    StartEdge(CLK := StartPb);
    ResetEdge(CLK := ResetPb);
    EntryEdge(CLK := EntrySensor);
    ExitEdge(CLK := ExitSensor);

    PrevState := State;
    FaultResetPulse := (PrevState = DINT#3) AND EmergencyOk AND ResetEdge.Q;
    CountIn := EmergencyOk AND StopPb AND (PrevState = DINT#1) AND EntryEdge.Q AND (NOT StorageCnt.QU);
    CountOut := EmergencyOk AND StopPb AND ((PrevState = DINT#1) OR (PrevState = DINT#2))
        AND ExitEdge.Q AND (NOT StorageCnt.QD);

    StorageCnt(CU := CountIn, CD := CountOut, R := FaultResetPulse, LD := FALSE, PV := BatchTarget);
    BatchDonePulse := EmergencyOk AND StopPb AND (PrevState = DINT#1) AND StorageCnt.QU;
    TotalBatches(CU := BatchDonePulse, R := FALSE, PV := MaxTotalBatches);

    // Advance conveyor state machine and decode mutually consistent outputs.
    State := NextConveyorState(PrevState, StartEdge.Q, StopPb, EmergencyOk, ResetEdge.Q, StorageCnt.QU);
    ActiveParts := StorageCnt.CV;
    BatchFull := StorageCnt.QU;
    BeltEmpty := StorageCnt.QD;
    CompletedBatches := TotalBatches.CV;
    Motor1 := CalcMotor1(State);
    Motor2 := CalcMotor2(State, BeltEmpty);
    GreenLight := CalcGreenLight(State);
    RedLight := CalcRedLight(State);
    AlarmLight := CalcAlarmLight(State);
END_PROGRAM
