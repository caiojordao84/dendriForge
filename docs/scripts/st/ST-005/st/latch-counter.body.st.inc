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
