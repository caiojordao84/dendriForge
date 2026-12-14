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
