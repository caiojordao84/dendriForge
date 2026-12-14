(* Six-floor freight lift logical I/O and circular call buffer. *)
VAR_GLOBAL
    NowMs : DINT := 0;
    CallRequest : BOOL := FALSE;
    CallFloor : DINT := 0;
    CallFromCabin : BOOL := FALSE;
    CabinKey1 : BOOL := FALSE;
    CabinKey2 : BOOL := FALSE;
    CurrentFloor : DINT := 5;
    FloorAligned : BOOL := TRUE;
    DoorClosed : BOOL := TRUE;
    DoorLocked : BOOL := TRUE;
    DoorOpen : BOOL := FALSE;
    DoorObstruction : BOOL := FALSE;
    MainsPowerOK : BOOL := TRUE;
    EmergencyStop : BOOL := TRUE;
    ResetPB : BOOL := FALSE;

    State : DINT := 0;
    TargetFloor : DINT := -1;
    Queue : ARRAY[0..7] OF DINT;
    QueueHead : DINT := 0;
    QueueTail : DINT := 0;
    QueueCount : DINT := 0;
    LastCallResult : DINT := 0;
    DwellStartedMs : DINT := 0;
    PrevCall : BOOL := FALSE;
    PrevReset : BOOL := FALSE;
    FaultLatched : BOOL := FALSE;
    PowerFailLight : BOOL := FALSE;
    ForcedDoorAlarm : BOOL := FALSE;
    FaultLight : BOOL := FALSE;
    MotorUp : BOOL := FALSE;
    MotorDown : BOOL := FALSE;
    SafetyBrake : BOOL := TRUE;
    DoorOpenCmd : BOOL := FALSE;
    DoorCloseCmd : BOOL := FALSE;
    DoorLockCmd : BOOL := FALSE;
END_VAR

(* Insert a floor ID into the fixed eight-slot circular FIFO. *)
FUNCTION QueueInsert : DINT
    VAR_INPUT FloorId : DINT; AuthorizedZero : BOOL; END_VAR
    VAR_TEMP Index : DINT; Slot : DINT; END_VAR
    IF (FloorId < 0) OR (FloorId > 5) THEN
        QueueInsert := 2;
        RETURN;
    END_IF;
    IF (FloorId = 0) AND (NOT AuthorizedZero) THEN
        QueueInsert := 3;
        RETURN;
    END_IF;
    IF (FloorId = TargetFloor) OR (FloorId = CurrentFloor) THEN
        QueueInsert := 1;
        RETURN;
    END_IF;
    FOR Index := 0 TO QueueCount - 1 DO
        Slot := (QueueHead + Index) MOD 8;
        IF Queue[Slot] = FloorId THEN
            QueueInsert := 1;
            RETURN;
        END_IF;
    END_FOR;
    IF QueueCount >= 8 THEN
        QueueInsert := 4;
        RETURN;
    END_IF;
    Queue[QueueTail] := FloorId;
    QueueTail := (QueueTail + 1) MOD 8;
    QueueCount := QueueCount + 1;
    QueueInsert := 0;
END_FUNCTION

(* Remove the oldest queued floor ID. *)
FUNCTION QueueTake : DINT
    IF QueueCount = 0 THEN
        QueueTake := -1;
        RETURN;
    END_IF;
    QueueTake := Queue[QueueHead];
    QueueHead := (QueueHead + 1) MOD 8;
    QueueCount := QueueCount - 1;
END_FUNCTION

(* Remove every pending restricted-floor call when either key is revoked. *)
FUNCTION QueueCancelZero : BOOL
    VAR_TEMP
        Index : DINT;
        ReadSlot : DINT;
        WriteSlot : DINT;
        Kept : DINT;
    END_VAR
    Kept := 0;
    FOR Index := 0 TO QueueCount - 1 DO
        ReadSlot := (QueueHead + Index) MOD 8;
        IF Queue[ReadSlot] <> 0 THEN
            WriteSlot := (QueueHead + Kept) MOD 8;
            Queue[WriteSlot] := Queue[ReadSlot];
            Kept := Kept + 1;
        END_IF;
    END_FOR;
    QueueCount := Kept;
    QueueTail := (QueueHead + Kept) MOD 8;
    QueueCancelZero := TRUE;
END_FUNCTION

(* Empty the buffer after a safety fault. *)
FUNCTION QueueClear : BOOL
    VAR_TEMP Index : DINT; END_VAR
    FOR Index := 0 TO 7 DO
        Queue[Index] := -1;
    END_FOR;
    QueueHead := 0;
    QueueTail := 0;
    QueueCount := 0;
    QueueClear := TRUE;
END_FUNCTION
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
