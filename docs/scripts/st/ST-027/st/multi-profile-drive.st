(* Portable multi-profile motor/valve controller (Uno, ESP32, Pico) for ST-027. *)
VAR_GLOBAL
    ProfileId : DINT := 0;
    NowMs : DINT := 0;
    EnableCmd : BOOL := FALSE;
    DirReq : BOOL := FALSE;
    RawAdc : DINT := 0;
    PwmChannel : DINT := 0;
    FaultIn : BOOL := FALSE;
    ResetCmd : BOOL := FALSE;

    AdcMax : DINT := 1023;
    PwmMax : DINT := 255;
    PwmFreqHz : DINT := 490;
    MaxChannels : DINT := 6;

    LastTickMs : DINT := -10;
    TargetPermille : DINT := 0;
    CurrentPermille : DINT := 0;
    ActiveDir : BOOL := FALSE;
    RawPwm : DINT := 0;
    DriveEnabled : BOOL := FALSE;
    ChannelFault : BOOL := FALSE;
    AdcFault : BOOL := FALSE;
    FaultLatched : BOOL := FALSE;
    FaultLight : BOOL := FALSE;
    ReversingWait : BOOL := FALSE;
    PrevReset : BOOL := FALSE;
END_VAR

(* Compute elapsed milliseconds since RefMs. *)
FUNCTION CalcElapsedMs : DINT
    VAR_INPUT CurMs : DINT; RefMs : DINT; END_VAR
    CalcElapsedMs := CurMs - RefMs;
END_FUNCTION

(* Copy a typed DINT value for Ladder transitions. *)
FUNCTION CopyDint : DINT
    VAR_INPUT Val : DINT; END_VAR
    CopyDint := Val;
END_FUNCTION

(* Return ADC full-scale limit for target profile (0=Uno, 1=ESP32, 2=Pico). *)
FUNCTION ProfileAdcMax : DINT
    VAR_INPUT Prof : DINT; END_VAR
    IF Prof = 0 THEN
        ProfileAdcMax := 1023;
    ELSE
        ProfileAdcMax := 4095;
    END_IF;
END_FUNCTION

(* Return PWM full-scale count for target profile (0=Uno 8b, 1=ESP32 10b, 2=Pico 12b). *)
FUNCTION ProfilePwmMax : DINT
    VAR_INPUT Prof : DINT; END_VAR
    IF Prof = 0 THEN
        ProfilePwmMax := 255;
    ELSIF Prof = 1 THEN
        ProfilePwmMax := 1023;
    ELSE
        ProfilePwmMax := 4095;
    END_IF;
END_FUNCTION

(* Return nominal PWM frequency in Hz for target profile. *)
FUNCTION ProfilePwmFreq : DINT
    VAR_INPUT Prof : DINT; END_VAR
    IF Prof = 0 THEN
        ProfilePwmFreq := 490;
    ELSIF Prof = 1 THEN
        ProfilePwmFreq := 5000;
    ELSE
        ProfilePwmFreq := 20000;
    END_IF;
END_FUNCTION

(* Return maximum valid PWM channels for target profile. *)
FUNCTION ProfileMaxChannels : DINT
    VAR_INPUT Prof : DINT; END_VAR
    IF Prof = 0 THEN
        ProfileMaxChannels := 6;
    ELSE
        ProfileMaxChannels := 16;
    END_IF;
END_FUNCTION

(* Convert raw ADC reading into permille [0..1000] with < 50 permille deadband. *)
FUNCTION AdcToPermille : DINT
    VAR_INPUT RawVal : DINT; MaxAdc : DINT; END_VAR
    VAR_TEMP Pm : DINT; END_VAR
    IF MaxAdc <= 0 THEN
        AdcToPermille := 0;
        RETURN;
    END_IF;
    Pm := ((RawVal * 1000) + (MaxAdc / 2)) / MaxAdc;
    IF Pm < 50 THEN
        Pm := 0;
    ELSIF Pm > 1000 THEN
        Pm := 1000;
    END_IF;
    AdcToPermille := Pm;
END_FUNCTION

(* Convert permille [0..1000] into target hardware PWM duty counts (round half-up). *)
FUNCTION PermilleToPwm : DINT
    VAR_INPUT Pm : DINT; MaxPwm : DINT; END_VAR
    IF Pm <= 0 THEN
        PermilleToPwm := 0;
        RETURN;
    END_IF;
    IF Pm >= 1000 THEN
        PermilleToPwm := MaxPwm;
        RETURN;
    END_IF;
    PermilleToPwm := ((Pm * MaxPwm) + 500) / 1000;
END_FUNCTION

(* Advance ramp toward GoalPm by at most 100 permille per 10 ms tick. *)
FUNCTION RampPermilleStep : DINT
    VAR_INPUT CurPm : DINT; GoalPm : DINT; END_VAR
    IF CurPm < GoalPm THEN
        IF (GoalPm - CurPm) > 100 THEN
            RampPermilleStep := CurPm + 100;
        ELSE
            RampPermilleStep := GoalPm;
        END_IF;
    ELSIF CurPm > GoalPm THEN
        IF (CurPm - GoalPm) > 100 THEN
            RampPermilleStep := CurPm - 100;
        ELSE
            RampPermilleStep := GoalPm;
        END_IF;
    ELSE
        RampPermilleStep := CurPm;
    END_IF;
END_FUNCTION

(* Execute one portable 10 ms motor/valve control cycle; returns RawPwm. *)
FUNCTION StepPortableDrive : DINT
    VAR_INPUT
        ProfIn : DINT;
        CurMs : DINT;
        EnableIn : BOOL;
        DirIn : BOOL;
        AdcIn : DINT;
        ChanIn : DINT;
        FaultExtIn : BOOL;
        ResetIn : BOOL;
    END_VAR
    VAR_TEMP
        ResetEdge : BOOL;
        ProfBad : BOOL;
        GoalPm : DINT;
    END_VAR
    ProfileId := ProfIn;
    NowMs := CurMs;
    EnableCmd := EnableIn;
    DirReq := DirIn;
    RawAdc := AdcIn;
    PwmChannel := ChanIn;
    FaultIn := FaultExtIn;
    ResetCmd := ResetIn;

    ResetEdge := ResetCmd AND (NOT PrevReset);
    PrevReset := ResetCmd;

    ProfBad := (ProfileId < 0) OR (ProfileId > 2);
    IF NOT ProfBad THEN
        AdcMax := ProfileAdcMax(ProfileId);
        PwmMax := ProfilePwmMax(ProfileId);
        PwmFreqHz := ProfilePwmFreq(ProfileId);
        MaxChannels := ProfileMaxChannels(ProfileId);
    ELSE
        AdcMax := 1023;
        PwmMax := 255;
        PwmFreqHz := 490;
        MaxChannels := 6;
    END_IF;

    ChannelFault := ProfBad OR (PwmChannel < 0) OR (PwmChannel >= MaxChannels);
    AdcFault := (RawAdc < 0) OR (RawAdc > AdcMax);

    IF FaultIn OR ChannelFault OR AdcFault THEN
        FaultLatched := TRUE;
    ELSIF ResetEdge THEN
        FaultLatched := FALSE;
    END_IF;

    IF FaultLatched THEN
        TargetPermille := 0;
        CurrentPermille := 0;
        RawPwm := 0;
        DriveEnabled := FALSE;
        ReversingWait := FALSE;
        FaultLight := TRUE;
        LastTickMs := CurMs - 10;
        StepPortableDrive := 0;
        RETURN;
    END_IF;

    IF EnableCmd THEN
        TargetPermille := AdcToPermille(RawAdc, AdcMax);
    ELSE
        TargetPermille := 0;
    END_IF;

    IF (CurMs - LastTickMs) >= 10 THEN
        LastTickMs := CurMs;
        IF (DirReq <> ActiveDir) AND (CurrentPermille > 0) THEN
            ReversingWait := TRUE;
            GoalPm := 0;
        ELSE
            IF CurrentPermille = 0 THEN
                ActiveDir := DirReq;
            END_IF;
            ReversingWait := FALSE;
            GoalPm := TargetPermille;
        END_IF;
        CurrentPermille := RampPermilleStep(CurrentPermille, GoalPm);
        IF (CurrentPermille = 0) AND (DirReq <> ActiveDir) THEN
            ActiveDir := DirReq;
            ReversingWait := FALSE;
        END_IF;
    ELSE
        ReversingWait := (DirReq <> ActiveDir) AND (CurrentPermille > 0);
    END_IF;

    RawPwm := PermilleToPwm(CurrentPermille, PwmMax);
    DriveEnabled := EnableCmd OR (CurrentPermille > 0);
    FaultLight := FALSE;
    StepPortableDrive := RawPwm;
END_FUNCTION
(* Main cyclic program body for ST-027 portable multi-profile controller. *)
PROGRAM OB_MAIN
    RawPwm := StepPortableDrive(ProfileId, NowMs, EnableCmd, DirReq, RawAdc, PwmChannel, FaultIn, ResetCmd);
END_PROGRAM
