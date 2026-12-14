FUNCTION CheckSensorFault : BOOL
    VAR_INPUT
        TempVal : DINT;
    END_VAR
    VAR CONSTANT
        SensorMin : DINT := DINT#-400;
        SensorMax : DINT := DINT#800;
    END_VAR
    CheckSensorFault := (TempVal < SensorMin) OR (TempVal > SensorMax);
END_FUNCTION

FUNCTION NextFaultCount : DINT
    VAR_INPUT
        FaultNow : BOOL;
        PrevFault : BOOL;
        PrevCount : DINT;
    END_VAR
    VAR
        Result : DINT := DINT#0;
    END_VAR
    IF FaultNow AND (NOT PrevFault) THEN
        Result := PrevCount + DINT#1;
    ELSIF PrevCount <> DINT#0 THEN
        Result := PrevCount;
    END_IF;
    NextFaultCount := Result;
END_FUNCTION

FUNCTION NextRunLockout : BOOL
    VAR_INPUT
        En : BOOL;
        CurLockout : BOOL;
        Rst : BOOL;
        FaultNow : BOOL;
        MaxRunQ : BOOL;
    END_VAR
    VAR
        Result : BOOL := FALSE;
    END_VAR
    IF NOT En THEN
        Result := FALSE;
    ELSIF MaxRunQ THEN
        Result := TRUE;
    ELSIF Rst AND (NOT FaultNow) THEN
        Result := FALSE;
    ELSE
        Result := CurLockout;
    END_IF;
    NextRunLockout := Result;
END_FUNCTION

FUNCTION WantCooling : BOOL
    VAR_INPUT
        TempVal : DINT;
        PrevComp : BOOL;
        Blocked : BOOL;
    END_VAR
    VAR CONSTANT
        CoolOnThresh : DINT := DINT#80;
        CoolOffThresh : DINT := DINT#20;
    END_VAR
    VAR
        Result : BOOL := FALSE;
    END_VAR
    IF Blocked THEN
        Result := FALSE;
    ELSIF TempVal >= CoolOnThresh THEN
        Result := TRUE;
    ELSIF TempVal <= CoolOffThresh THEN
        Result := FALSE;
    ELSE
        Result := PrevComp;
    END_IF;
    WantCooling := Result;
END_FUNCTION

FUNCTION CalcRestartBlocked : BOOL
    VAR_INPUT
        En : BOOL;
        WantCool : BOOL;
        PrevComp : BOOL;
        HadRunVal : BOOL;
        RestartQ : BOOL;
    END_VAR
    CalcRestartBlocked := En AND WantCool AND (NOT PrevComp) AND HadRunVal AND (NOT RestartQ);
END_FUNCTION

(* Logical I/O and TON guards for ST-011 cold-room thermostat controller. *)
VAR_GLOBAL
    Enable : BOOL := FALSE;
    TempTenths : DINT := DINT#50;
    FaultReset : BOOL := FALSE;

    RestartGuard : TON;
    MaxRunGuard : TON;

    CompressorOn : BOOL := FALSE;
    SensorFault : BOOL := FALSE;
    RunLockout : BOOL := FALSE;
    RestartBlocked : BOOL := FALSE;
    FaultCount : DINT := DINT#0;
    OffElapsed : TIME := T#0ms;
    RunElapsed : TIME := T#0ms;

    HadRun : BOOL := FALSE;
    PrevSensorFault : BOOL := FALSE;
END_VAR

PROGRAM OB_MAIN
    VAR CONSTANT
        MinOffDelay : TIME := T#3000ms;
        MaxRunTime : TIME := T#10000ms;
    END_VAR
    VAR
        FaultNow : BOOL := FALSE;
        WantCool : BOOL := FALSE;
        NeedDelay : BOOL := FALSE;
        NextLockout : BOOL := FALSE;
        NextComp : BOOL := FALSE;
    END_VAR
