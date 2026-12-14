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
