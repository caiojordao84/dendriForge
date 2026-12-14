VAR_GLOBAL
    StartBtn : BOOL := FALSE;
    StopBtn : BOOL := FALSE;
    AlarmTrip : BOOL := FALSE;
    AlarmAck : BOOL := FALSE;
    PartSensor : BOOL := FALSE;
    CountReset : BOOL := FALSE;
    BatchLimit : DINT := 3;

    PressEdge : R_TRIG;
    ReleaseEdge : F_TRIG;
    AlarmLatch : SR;
    RunLatch : RS;
    PressCounter : CTU;

    AlarmActive : BOOL := FALSE;
    MotorRun : BOOL := FALSE;
    CountPulse : BOOL := FALSE;
    ReleasePulse : BOOL := FALSE;
    BatchReached : BOOL := FALSE;
    BatchCount : DINT := 0;
END_VAR

VAR_GLOBAL RETAIN
    RetainedTotal : DINT := 0;
    ReleaseCount : DINT := 0;
END_VAR

PROGRAM OB_MAIN
    VAR
        CountStep : BOOL;
        ReleaseStep : BOOL;
    END_VAR
    (* AlarmLatch set-dominant: AlarmTrip wins *)
    AlarmLatch(S1 := AlarmTrip, R := AlarmAck);
    (* RunLatch reset-dominant: StopBtn or AlarmLatch.Q1 *)
    RunLatch(S := StartBtn AND (NOT AlarmLatch.Q1), R1 := StopBtn OR AlarmLatch.Q1);
    (* Edge detection for PartSensor *)
    PressEdge(CLK := PartSensor);
    ReleaseEdge(CLK := PartSensor);
    (* CountStep when PressEdge and RunLatch active *)
    CountStep := PressEdge.Q AND RunLatch.Q1;
    (* ReleaseStep when ReleaseEdge and RunLatch active *)
    ReleaseStep := ReleaseEdge.Q AND RunLatch.Q1;
    (* Count pulses and reset on CountReset, count up to BatchLimit *)
    PressCounter(CU := CountStep, R := CountReset, PV := BatchLimit);
    (* Increment RetainedTotal on CountStep *)
    IF CountStep THEN RetainedTotal := RetainedTotal + 1; END_IF;
    (* Increment ReleaseCount on ReleaseStep *)
    IF ReleaseStep THEN ReleaseCount := ReleaseCount + 1; END_IF;
    (* Update status variables *)
    AlarmActive := AlarmLatch.Q1;
    MotorRun := RunLatch.Q1;
    CountPulse := CountStep;
    ReleasePulse := ReleaseStep;
    BatchReached := PressCounter.Q;
    BatchCount := PressCounter.CV;
END_PROGRAM
