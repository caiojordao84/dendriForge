(* Logical I/O, ultrasonic echo timing, servo scanning, and H-bridge control for ST-024. *)
VAR_GLOBAL
    Variant : DINT := 0;
    NowMs : DINT := 0;
    EmergencyOk : BOOL := TRUE;
    ResetCmd : BOOL := FALSE;
    EchoUs : DINT := 0;

    LastPingMs : DINT := -65;
    PingFired : BOOL := FALSE;
    DistCm : DINT := -1;
    HadValidEcho : BOOL := FALSE;
    MissedReads : DINT := 0;

    ModeState : DINT := 0;
    PhaseStartMs : DINT := 0;
    ServoDeg : DINT := 90;
    ServoPulseUs : DINT := 1500;
    LeftScanCm : DINT := -1;
    RightScanCm : DINT := -1;

    LeftPwmPct : DINT := 0;
    RightPwmPct : DINT := 0;
    LeftFwd : BOOL := FALSE;
    LeftRev : BOOL := FALSE;
    RightFwd : BOOL := FALSE;
    RightRev : BOOL := FALSE;
    FaultLatched : BOOL := FALSE;
    AlarmLight : BOOL := FALSE;
    PrevReset : BOOL := FALSE;
END_VAR

(* Compute elapsed milliseconds since reference timestamp. *)
FUNCTION CalcElapsedMs : DINT
    VAR_INPUT
        CurMs : DINT;
        RefMs : DINT;
    END_VAR
    CalcElapsedMs := CurMs - RefMs;
END_FUNCTION

(* Copy a typed DINT value for Ladder state updates. *)
FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val;
END_FUNCTION

(* Convert ultrasonic echo pulse duration (us) into cm, returning -1 when out of range. *)
FUNCTION EchoUsToCm : DINT
    VAR_INPUT
        PulseUs : DINT;
    END_VAR
    IF (PulseUs <= 0) OR (PulseUs > 23200) THEN
        EchoUsToCm := -1;
        RETURN;
    END_IF;
    EchoUsToCm := PulseUs / 58;
END_FUNCTION

(* Scale servo angle [0..180 deg] into standard PWM pulse width [500..2500 us]. *)
FUNCTION AngleToPulseUs : DINT
    VAR_INPUT
        AngleDeg : DINT;
    END_VAR
    VAR_TEMP
        Clamped : DINT;
    END_VAR
    Clamped := AngleDeg;
    IF Clamped < 0 THEN
        Clamped := 0;
    ELSIF Clamped > 180 THEN
        Clamped := 180;
    END_IF;
    AngleToPulseUs := 500 + ((Clamped * 2000) / 180);
END_FUNCTION

(* Apply H-bridge drive commands with strict break-before-make mutual exclusion per side. *)
FUNCTION ApplyDriveOutputs : DINT
    VAR_INPUT
        LeftPct : DINT;
        RightPct : DINT;
        LForward : BOOL;
        LReverse : BOOL;
        RForward : BOOL;
        RReverse : BOOL;
    END_VAR
    IF (LForward AND LReverse) OR (RForward AND RReverse) OR FaultLatched OR (NOT EmergencyOk) THEN
        LeftFwd := FALSE;
        LeftRev := FALSE;
        RightFwd := FALSE;
        RightRev := FALSE;
        LeftPwmPct := 0;
        RightPwmPct := 0;
        ApplyDriveOutputs := -1;
        RETURN;
    END_IF;
    LeftFwd := LForward;
    LeftRev := LReverse;
    RightFwd := RForward;
    RightRev := RReverse;
    LeftPwmPct := LeftPct;
    RightPwmPct := RightPct;
    ApplyDriveOutputs := 0;
END_FUNCTION

(* Run one deterministic ultrasonic anticollision scan for AGV (0) or crane (1). *)
FUNCTION StepAnticollision : DINT
    VAR_INPUT
        VarIn : DINT;
        CurMs : DINT;
        EmergIn : BOOL;
        RstIn : BOOL;
        EchoIn : DINT;
    END_VAR
    VAR_TEMP
        ResetEdge : BOOL;
        ElapsedPing : DINT;
        Dummy : DINT;
        CruisePct : DINT;
    END_VAR
    Variant := VarIn;
    NowMs := CurMs;
    EmergencyOk := EmergIn;
    ResetCmd := RstIn;
    EchoUs := EchoIn;

    ResetEdge := ResetCmd AND (NOT PrevReset);
    PrevReset := ResetCmd;
    PingFired := FALSE;

    IF NOT EmergencyOk THEN
        FaultLatched := TRUE;
    END_IF;

    IF FaultLatched THEN
        IF ResetEdge AND EmergencyOk THEN
            FaultLatched := FALSE;
            ModeState := 0;
            MissedReads := 0;
            HadValidEcho := FALSE;
            DistCm := -1;
            ServoDeg := 90;
            LastPingMs := CurMs - 65;
        ELSE
            ModeState := 8;
            ServoDeg := 90;
            ServoPulseUs := AngleToPulseUs(ServoDeg);
            AlarmLight := TRUE;
            Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
            StepAnticollision := ModeState;
            RETURN;
        END_IF;
    END_IF;

    ElapsedPing := CalcElapsedMs(CurMs, LastPingMs);
    IF ElapsedPing >= 65 THEN
        PingFired := TRUE;
        LastPingMs := CurMs;
        DistCm := EchoUsToCm(EchoUs);
        IF DistCm >= 0 THEN
            HadValidEcho := TRUE;
            MissedReads := 0;
        ELSE
            MissedReads := MissedReads + 1;
        END_IF;
    END_IF;

    IF Variant = 1 THEN
        (* Overhead crane bridge linear ramp and anticollision stop *)
        ServoDeg := 90;
        IF (DistCm < 0) OR (MissedReads >= 3) OR ((DistCm >= 0) AND (DistCm < 25)) THEN
            IF (HadValidEcho) AND (DistCm < 0) AND (MissedReads < 3) AND (ModeState = 1 OR ModeState = 7) THEN
                ModeState := 7;
                Dummy := ApplyDriveOutputs(35, 35, TRUE, FALSE, TRUE, FALSE);
            ELSE
                ModeState := 0;
                Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
            END_IF;
        ELSIF DistCm < 100 THEN
            ModeState := 7;
            Dummy := ApplyDriveOutputs(35, 35, TRUE, FALSE, TRUE, FALSE);
        ELSE
            ModeState := 1;
            Dummy := ApplyDriveOutputs(75, 75, TRUE, FALSE, TRUE, FALSE);
        END_IF;
        ServoPulseUs := AngleToPulseUs(ServoDeg);
        AlarmLight := FaultLatched OR (MissedReads >= 3) OR ((DistCm >= 0) AND (DistCm < 25));
        StepAnticollision := ModeState;
        RETURN;
    END_IF;

    (* Variant 0: Autonomous AGV with lateral servo scan and recovery maneuvers *)
    IF ModeState = 2 THEN
        ServoDeg := 150;
        Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        IF (CurMs - PhaseStartMs) >= 250 THEN
            LeftScanCm := DistCm;
            ModeState := 3;
            PhaseStartMs := CurMs;
            ServoDeg := 30;
        END_IF;
    ELSIF ModeState = 3 THEN
        ServoDeg := 30;
        Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        IF (CurMs - PhaseStartMs) >= 250 THEN
            RightScanCm := DistCm;
            ServoDeg := 90;
            IF (LeftScanCm < 0) AND (RightScanCm < 0) THEN
                ModeState := 0;
                MissedReads := 0;
                HadValidEcho := FALSE;
            ELSIF ((LeftScanCm >= 0) AND (LeftScanCm < 30)) AND ((RightScanCm >= 0) AND (RightScanCm < 30)) THEN
                ModeState := 6;
                PhaseStartMs := CurMs;
            ELSIF (RightScanCm < 0) OR ((LeftScanCm >= 0) AND (LeftScanCm >= RightScanCm)) THEN
                ModeState := 4;
                PhaseStartMs := CurMs;
            ELSE
                ModeState := 5;
                PhaseStartMs := CurMs;
            END_IF;
        END_IF;
    ELSIF ModeState = 4 THEN
        ServoDeg := 90;
        IF (CurMs - PhaseStartMs) >= 400 THEN
            ModeState := 0;
            Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        ELSE
            Dummy := ApplyDriveOutputs(60, 60, FALSE, TRUE, TRUE, FALSE);
        END_IF;
    ELSIF ModeState = 5 THEN
        ServoDeg := 90;
        IF (CurMs - PhaseStartMs) >= 400 THEN
            ModeState := 0;
            Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        ELSE
            Dummy := ApplyDriveOutputs(60, 60, TRUE, FALSE, FALSE, TRUE);
        END_IF;
    ELSIF ModeState = 6 THEN
        ServoDeg := 90;
        IF (CurMs - PhaseStartMs) >= 300 THEN
            ModeState := 0;
            Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        ELSE
            Dummy := ApplyDriveOutputs(50, 50, FALSE, TRUE, FALSE, TRUE);
        END_IF;
    ELSE
        ServoDeg := 90;
        IF ((DistCm >= 0) AND (DistCm < 25)) OR (MissedReads >= 3) THEN
            ModeState := 2;
            PhaseStartMs := CurMs;
            ServoDeg := 150;
            LeftScanCm := -1;
            RightScanCm := -1;
            Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        ELSIF NOT HadValidEcho THEN
            ModeState := 0;
            Dummy := ApplyDriveOutputs(0, 0, FALSE, FALSE, FALSE, FALSE);
        ELSE
            ModeState := 1;
            IF MissedReads > 0 THEN
                CruisePct := 35;
            ELSE
                CruisePct := 75;
            END_IF;
            Dummy := ApplyDriveOutputs(CruisePct, CruisePct, TRUE, FALSE, TRUE, FALSE);
        END_IF;
    END_IF;

    ServoPulseUs := AngleToPulseUs(ServoDeg);
    AlarmLight := FaultLatched OR (MissedReads >= 3) OR ((DistCm >= 0) AND (DistCm < 25));
    StepAnticollision := ModeState;
END_FUNCTION
(* Main cyclic program body for ST-024 ultrasonic anticollision controller. *)
PROGRAM OB_MAIN
    ModeState := StepAnticollision(Variant, NowMs, EmergencyOk, ResetCmd, EchoUs);
END_PROGRAM
