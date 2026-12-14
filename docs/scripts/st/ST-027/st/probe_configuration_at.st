(* Isolated CONFIGURATION / RESOURCE / TASK / AT %I/%Q boundary probe for ST-027. *)
VAR_GLOBAL
    DriveEnablePin AT %IX0.0 : BOOL := FALSE;
    PwmOutStatus AT %QX0.0 : BOOL := FALSE;
END_VAR

PROGRAM DriveTaskMain
    PwmOutStatus := DriveEnablePin;
END_PROGRAM

CONFIGURATION DriveCfg
    RESOURCE TargetRes ON RP2040
        TASK Tick10ms(INTERVAL := T#10ms, PRIORITY := 1);
        PROGRAM MainInst WITH Tick10ms : DriveTaskMain;
    END_RESOURCE
END_CONFIGURATION
