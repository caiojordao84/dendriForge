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
