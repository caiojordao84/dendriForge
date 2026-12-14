FUNCTION NextConveyorState : DINT
    VAR_INPUT
        CurState : DINT;
        StartPulse : BOOL;
        StopOk : BOOL;
        EmergOk : BOOL;
        ResetPulse : BOOL;
        IsBatchFull : BOOL;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF NOT EmergOk THEN
        Result := DINT#3;
    ELSE
        CASE CurState OF
            0:
                IF StartPulse AND StopOk THEN
                    IF IsBatchFull THEN
                        Result := DINT#2;
                    ELSE
                        Result := DINT#1;
                    END_IF;
                ELSE
                    Result := DINT#0;
                END_IF;
            1:
                IF NOT StopOk THEN
                    Result := DINT#0;
                ELSIF IsBatchFull THEN
                    Result := DINT#2;
                ELSE
                    Result := DINT#1;
                END_IF;
            2:
                IF NOT StopOk THEN
                    Result := DINT#0;
                ELSIF NOT IsBatchFull THEN
                    Result := DINT#1;
                ELSE
                    Result := DINT#2;
                END_IF;
            3:
                IF ResetPulse THEN
                    Result := DINT#0;
                ELSE
                    Result := DINT#3;
                END_IF;
        ELSE
            Result := DINT#3;
        END_CASE;
    END_IF;
    NextConveyorState := Result;
END_FUNCTION

FUNCTION CalcMotor1 : BOOL
    VAR_INPUT
        CurState : DINT;
    END_VAR
    CalcMotor1 := CurState = DINT#1;
END_FUNCTION

FUNCTION CalcMotor2 : BOOL
    VAR_INPUT
        CurState : DINT;
        IsEmpty : BOOL;
    END_VAR
    CalcMotor2 := ((CurState = DINT#1) OR (CurState = DINT#2)) AND (NOT IsEmpty);
END_FUNCTION

FUNCTION CalcGreenLight : BOOL
    VAR_INPUT
        CurState : DINT;
    END_VAR
    CalcGreenLight := (CurState = DINT#1) OR (CurState = DINT#2);
END_FUNCTION

FUNCTION CalcRedLight : BOOL
    VAR_INPUT
        CurState : DINT;
    END_VAR
    CalcRedLight := (CurState = DINT#0) OR (CurState = DINT#3);
END_FUNCTION

FUNCTION CalcAlarmLight : BOOL
    VAR_INPUT
        CurState : DINT;
    END_VAR
    CalcAlarmLight := (CurState = DINT#2) OR (CurState = DINT#3);
END_FUNCTION

(* Logical I/O and edge/counter instances for ST-012 conveyor batch controller. *)
VAR_GLOBAL
    StartPb : BOOL := FALSE;
    StopPb : BOOL := TRUE;
    EmergencyOk : BOOL := TRUE;
    ResetPb : BOOL := FALSE;
    EntrySensor : BOOL := FALSE;
    ExitSensor : BOOL := FALSE;
    BatchTarget : DINT := DINT#3;

    StartEdge : R_TRIG;
    ResetEdge : R_TRIG;
    EntryEdge : R_TRIG;
    ExitEdge : R_TRIG;
    StorageCnt : CTUD;
    TotalBatches : CTU;

    State : DINT := DINT#0;
    Motor1 : BOOL := FALSE;
    Motor2 : BOOL := FALSE;
    GreenLight : BOOL := FALSE;
    RedLight : BOOL := TRUE;
    AlarmLight : BOOL := FALSE;
    ActiveParts : DINT := DINT#0;
    BatchFull : BOOL := FALSE;
    BeltEmpty : BOOL := TRUE;
    CompletedBatches : DINT := DINT#0;
END_VAR

PROGRAM OB_MAIN
    VAR CONSTANT
        MaxTotalBatches : DINT := DINT#100;
    END_VAR
    VAR
        FaultResetPulse : BOOL := FALSE;
        CountIn : BOOL := FALSE;
        CountOut : BOOL := FALSE;
        BatchDonePulse : BOOL := FALSE;
        PrevState : DINT := DINT#0;
    END_VAR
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
