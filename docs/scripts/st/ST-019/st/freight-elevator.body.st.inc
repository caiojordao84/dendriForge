PROGRAM OB_MAIN
    VAR_TEMP
        CallEdge : BOOL;
        ResetEdge : BOOL;
        BufferDone : BOOL;
        SafetyReady : BOOL;
    END_VAR
    CallEdge := CallRequest AND (NOT PrevCall);
    ResetEdge := ResetPB AND (NOT PrevReset);
    PrevCall := CallRequest;
    PrevReset := ResetPB;
    SafetyReady := MainsPowerOK AND EmergencyStop AND FloorAligned AND
                   DoorClosed AND DoorLocked AND (NOT DoorObstruction);

    IF NOT MainsPowerOK THEN
        PowerFailLight := TRUE;
        FaultLatched := TRUE;
    END_IF;
    IF NOT EmergencyStop THEN
        FaultLatched := TRUE;
    END_IF;
    IF ((State = 0) OR (State = 1)) AND ((NOT DoorClosed) OR (NOT DoorLocked) OR DoorOpen) THEN
        ForcedDoorAlarm := TRUE;
        FaultLatched := TRUE;
    END_IF;

    IF FaultLatched THEN
        State := 5;
        TargetFloor := -1;
        BufferDone := QueueClear();
        IF ResetEdge AND SafetyReady THEN
            FaultLatched := FALSE;
            ForcedDoorAlarm := FALSE;
            PowerFailLight := FALSE;
            State := 0;
        END_IF;
    ELSE
        IF (NOT CabinKey1) OR (NOT CabinKey2) THEN
            BufferDone := QueueCancelZero();
            IF (State = 0) AND (TargetFloor = 0) THEN
                TargetFloor := -1;
            END_IF;
        END_IF;
        IF CallEdge THEN
            LastCallResult := QueueInsert(CallFloor, CallFromCabin AND CabinKey1 AND CabinKey2);
            IF LastCallResult = 2 THEN
                FaultLight := TRUE;
            END_IF;
        END_IF;
        IF State = 0 THEN
            IF TargetFloor = -1 THEN
                TargetFloor := QueueTake();
            END_IF;
            IF TargetFloor = 0 AND ((NOT CabinKey1) OR (NOT CabinKey2)) THEN
                TargetFloor := -1;
            END_IF;
            IF TargetFloor >= 0 THEN
                IF TargetFloor = CurrentFloor THEN
                    State := 2;
                ELSIF SafetyReady THEN
                    State := 1;
                END_IF;
            END_IF;
        ELSIF State = 1 THEN
            IF FloorAligned AND (CurrentFloor = TargetFloor) THEN
                State := 2;
                TargetFloor := -1;
            END_IF;
        ELSIF State = 2 THEN
            IF DoorOpen THEN
                State := 3;
                DwellStartedMs := NowMs;
            END_IF;
        ELSIF State = 3 THEN
            IF (NowMs - DwellStartedMs) >= 1000 THEN
                State := 4;
            END_IF;
        ELSIF State = 4 THEN
            IF DoorObstruction THEN
                State := 2;
            ELSIF DoorClosed AND DoorLocked THEN
                State := 0;
            END_IF;
        END_IF;
    END_IF;

    SafetyBrake := (State <> 1) OR (NOT MainsPowerOK) OR (NOT EmergencyStop) OR
                   (NOT DoorClosed) OR (NOT DoorLocked) OR DoorObstruction;
    MotorUp := (State = 1) AND (CurrentFloor < TargetFloor) AND (NOT SafetyBrake) AND
               DoorClosed AND DoorLocked AND (NOT DoorObstruction) AND MainsPowerOK AND EmergencyStop;
    MotorDown := (State = 1) AND (CurrentFloor > TargetFloor) AND (NOT SafetyBrake) AND
                 DoorClosed AND DoorLocked AND (NOT DoorObstruction) AND MainsPowerOK AND EmergencyStop AND (NOT MotorUp);
    DoorOpenCmd := (State = 2) AND MainsPowerOK AND EmergencyStop;
    DoorCloseCmd := (State = 4) AND (NOT DoorObstruction) AND MainsPowerOK AND EmergencyStop;
    DoorLockCmd := DoorCloseCmd;
    FaultLight := FaultLatched OR (LastCallResult = 2);
END_PROGRAM
