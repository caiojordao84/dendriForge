(* Station state and elapsed clocks persist across PLC scans. *)
VAR_GLOBAL
    StartCmd : BOOL := FALSE;
    StopCmd : BOOL := TRUE;
    EmergencyOk : BOOL := TRUE;
    FaultReset : BOOL := FALSE;
    BottlePresent : BOOL := FALSE;
    FillDone : BOOL := FALSE;
    CapDone : BOOL := FALSE;
    LabelDone : BOOL := FALSE;
    EjectDone : BOOL := FALSE;
    Now : TIME := T#0ms;
    StageTimeout : TIME := T#3000ms;
    Stage : DINT := 0;
    BottleCount : DINT := 0;
    FaultCode : DINT := 0;
    StageStart : TIME := T#0ms;
    PhaseStart : TIME := T#0ms;
    AlarmLight : BOOL := FALSE;
    Buzzer : BOOL := FALSE;
    ConveyorRun : BOOL := FALSE;
    FillValve : BOOL := FALSE;
    CapperCmd : BOOL := FALSE;
    LabelerCmd : BOOL := FALSE;
    EjectorCmd : BOOL := FALSE;
    HmiStateCode : DINT := 0;
    HmiFrameIdx : DINT := 0;
    HmiRow0 : BYTE := BYTE#0;
    HmiRow1 : BYTE := BYTE#0;
    HmiRow2 : BYTE := BYTE#0;
    HmiRow3 : BYTE := BYTE#0;
    HmiRow4 : BYTE := BYTE#0;
END_VAR

FUNCTION NextStage : DINT
    VAR_INPUT Cur : DINT; Start : BOOL; StopOk : BOOL; EmergOk : BOOL; Reset : BOOL; Bottle : BOOL;
        Filled : BOOL; Capped : BOOL; Labeled : BOOL; Ejected : BOOL;
        Clock : TIME; Began : TIME; Limit : TIME; END_VAR
    NextStage := Cur;
    IF NOT EmergOk THEN NextStage := 5; RETURN; END_IF;
    IF Cur = 5 THEN
        IF Reset THEN NextStage := 0; END_IF;
        RETURN;
    END_IF;
    IF NOT StopOk THEN NextStage := 0; RETURN; END_IF;
    IF (Cur >= 1) AND (Cur <= 4) AND ((Clock - Began) >= Limit) THEN
        NextStage := 5; RETURN;
    END_IF;
    CASE Cur OF
        0: IF Start AND Bottle THEN NextStage := 1; END_IF;
        1: IF Filled THEN NextStage := 2; END_IF;
        2: IF Capped THEN NextStage := 3; END_IF;
        3: IF Labeled THEN NextStage := 4; END_IF;
        4: IF Ejected THEN NextStage := 0; END_IF;
        ELSE NextStage := 5;
    END_CASE;
END_FUNCTION

FUNCTION NextFaultCode : DINT
    VAR_INPUT Cur : DINT; NewStage : DINT; EmergOk : BOOL; Previous : DINT; END_VAR
    NextFaultCode := Previous;
    IF NOT EmergOk THEN NextFaultCode := 1;
    ELSIF (Cur = 5) AND (NewStage = 0) THEN NextFaultCode := 0;
    ELSIF (NewStage = 5) AND (Cur <> 5) THEN NextFaultCode := 2;
    END_IF;
END_FUNCTION

FUNCTION NextBottleCount : DINT
    VAR_INPUT Cur : DINT; NewStage : DINT; Ejected : BOOL; StopOk : BOOL; EmergOk : BOOL; Previous : DINT; END_VAR
    NextBottleCount := Previous;
    IF (Cur = 4) AND (NewStage = 0) AND Ejected AND StopOk AND EmergOk THEN NextBottleCount := Previous + 1; END_IF;
END_FUNCTION

FUNCTION NextStageStart : TIME
    VAR_INPUT Cur : DINT; NewStage : DINT; Clock : TIME; Previous : TIME; END_VAR
    NextStageStart := Previous;
    IF Cur <> NewStage THEN NextStageStart := Clock; END_IF;
END_FUNCTION

FUNCTION NextFrameIndex : DINT
    VAR_INPUT Cur : DINT; NewStage : DINT; Previous : DINT; Clock : TIME; Began : TIME; END_VAR
    NextFrameIndex := Previous;
    IF Cur <> NewStage THEN NextFrameIndex := 0;
    ELSIF (Clock - Began) >= T#500ms THEN NextFrameIndex := 1 - Previous;
    END_IF;
END_FUNCTION

FUNCTION NextPhaseStart : TIME
    VAR_INPUT Cur : DINT; NewStage : DINT; Clock : TIME; Began : TIME; END_VAR
    NextPhaseStart := Began;
    IF (Cur <> NewStage) OR ((Clock - Began) >= T#500ms) THEN NextPhaseStart := Clock; END_IF;
END_FUNCTION

FUNCTION StationCommand : BOOL
    VAR_INPUT Cur : DINT; Requested : DINT; END_VAR
    StationCommand := Cur = Requested;
END_FUNCTION

FUNCTION BeltCommand : BOOL
    VAR_INPUT Cur : DINT; StopOk : BOOL; EmergOk : BOOL; END_VAR
    BeltCommand := StopOk AND EmergOk AND ((Cur = 0) OR (Cur = 4));
END_FUNCTION

FUNCTION FrameRow : BYTE
    VAR_INPUT Cur : DINT; Frame : DINT; RowNo : DINT; END_VAR
    VAR Lookup : DINT; END_VAR
    Lookup := Cur * 10 + Frame * 5 + RowNo;
    CASE Lookup OF
        0: FrameRow := BYTE#0;
        1: FrameRow := BYTE#10;
        2: FrameRow := BYTE#0;
        3: FrameRow := BYTE#10;
        4: FrameRow := BYTE#0;
        5: FrameRow := BYTE#0;
        6: FrameRow := BYTE#0;
        7: FrameRow := BYTE#0;
        8: FrameRow := BYTE#0;
        9: FrameRow := BYTE#0;
        10: FrameRow := BYTE#4;
        11: FrameRow := BYTE#14;
        12: FrameRow := BYTE#14;
        13: FrameRow := BYTE#14;
        14: FrameRow := BYTE#31;
        15: FrameRow := BYTE#4;
        16: FrameRow := BYTE#14;
        17: FrameRow := BYTE#14;
        18: FrameRow := BYTE#31;
        19: FrameRow := BYTE#31;
        20: FrameRow := BYTE#14;
        21: FrameRow := BYTE#31;
        22: FrameRow := BYTE#14;
        23: FrameRow := BYTE#14;
        24: FrameRow := BYTE#14;
        25: FrameRow := BYTE#31;
        26: FrameRow := BYTE#31;
        27: FrameRow := BYTE#14;
        28: FrameRow := BYTE#14;
        29: FrameRow := BYTE#14;
        30: FrameRow := BYTE#14;
        31: FrameRow := BYTE#17;
        32: FrameRow := BYTE#21;
        33: FrameRow := BYTE#17;
        34: FrameRow := BYTE#14;
        35: FrameRow := BYTE#14;
        36: FrameRow := BYTE#17;
        37: FrameRow := BYTE#23;
        38: FrameRow := BYTE#17;
        39: FrameRow := BYTE#14;
        40: FrameRow := BYTE#4;
        41: FrameRow := BYTE#14;
        42: FrameRow := BYTE#31;
        43: FrameRow := BYTE#4;
        44: FrameRow := BYTE#4;
        45: FrameRow := BYTE#4;
        46: FrameRow := BYTE#14;
        47: FrameRow := BYTE#31;
        48: FrameRow := BYTE#8;
        49: FrameRow := BYTE#16;
        50: FrameRow := BYTE#17;
        51: FrameRow := BYTE#10;
        52: FrameRow := BYTE#4;
        53: FrameRow := BYTE#10;
        54: FrameRow := BYTE#17;
        55: FrameRow := BYTE#31;
        56: FrameRow := BYTE#31;
        57: FrameRow := BYTE#31;
        58: FrameRow := BYTE#31;
        59: FrameRow := BYTE#31;
        ELSE FrameRow := BYTE#0;
    END_CASE;
END_FUNCTION

PROGRAM OB_MAIN
    VAR CONSTANT
        ST_IDLE : DINT := DINT#0;
        ST_FILLING : DINT := DINT#1;
        ST_CAPPING : DINT := DINT#2;
        ST_LABELING : DINT := DINT#3;
        ST_EJECTING : DINT := DINT#4;
        ST_FAULT : DINT := DINT#5;
    END_VAR
    VAR PrevStage : DINT; Next : DINT; END_VAR
    PrevStage := Stage;
    Next := NextStage(PrevStage, StartCmd, StopCmd, EmergencyOk, FaultReset, BottlePresent,
        FillDone, CapDone, LabelDone, EjectDone, Now, StageStart, StageTimeout);
    FaultCode := NextFaultCode(PrevStage, Next, EmergencyOk, FaultCode);
    BottleCount := NextBottleCount(PrevStage, Next, EjectDone, StopCmd, EmergencyOk, BottleCount);
    StageStart := NextStageStart(PrevStage, Next, Now, StageStart);
    HmiFrameIdx := NextFrameIndex(PrevStage, Next, HmiFrameIdx, Now, PhaseStart);
    PhaseStart := NextPhaseStart(PrevStage, Next, Now, PhaseStart);
    Stage := Next;
    AlarmLight := Stage = ST_FAULT;
    Buzzer := Stage = ST_FAULT;
    ConveyorRun := BeltCommand(Stage, StopCmd, EmergencyOk);
    FillValve := StationCommand(Stage, ST_FILLING);
    CapperCmd := StationCommand(Stage, ST_CAPPING);
    LabelerCmd := StationCommand(Stage, ST_LABELING);
    EjectorCmd := StationCommand(Stage, ST_EJECTING);
    HmiStateCode := Stage;
    HmiRow0 := FrameRow(Stage, HmiFrameIdx, 0);
    HmiRow1 := FrameRow(Stage, HmiFrameIdx, 1);
    HmiRow2 := FrameRow(Stage, HmiFrameIdx, 2);
    HmiRow3 := FrameRow(Stage, HmiFrameIdx, 3);
    HmiRow4 := FrameRow(Stage, HmiFrameIdx, 4);
END_PROGRAM
