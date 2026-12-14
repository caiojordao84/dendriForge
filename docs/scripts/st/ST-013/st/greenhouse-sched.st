(* Calendar inputs are local civil time; safety contacts are true when healthy. *)
VAR_GLOBAL
    Year : DINT := 2026;
    Month : DINT := 1;
    Day : DINT := 1;
    Hour : DINT := 0;
    Minute : DINT := 0;
    EmergencyOk : BOOL := TRUE;
    TankEmpty : BOOL := FALSE;
    CancelCmd : BOOL := FALSE;
    TempTenths : DINT := 200;
    RainDetected : BOOL := FALSE;
    MaintZ0 : BOOL := FALSE;
    MaintZ1 : BOOL := FALSE;
    MaintZ2 : BOOL := FALSE;
    MaintZ3 : BOOL := FALSE;
    CancelWindowKey : DINT := 0;
    WindowKey : DINT := 0;
    ActiveSlot : DINT := -1;
    ActiveZone : DINT := -1;
    Valve0 : BOOL := FALSE;
    Valve1 : BOOL := FALSE;
    Valve2 : BOOL := FALSE;
    Valve3 : BOOL := FALSE;
    PumpOn : BOOL := FALSE;
    AlarmLight : BOOL := FALSE;
    BlockedLight : BOOL := FALSE;
END_VAR

FUNCTION DaysInMonth : DINT
    VAR_INPUT Y : DINT; M : DINT; END_VAR
    CASE M OF
        1, 3, 5, 7, 8, 10, 12: DaysInMonth := 31;
        4, 6, 9, 11: DaysInMonth := 30;
        2:
            IF ((Y MOD 4 = 0) AND (Y MOD 100 <> 0)) OR (Y MOD 400 = 0) THEN
                DaysInMonth := 29;
            ELSE
                DaysInMonth := 28;
            END_IF;
        ELSE DaysInMonth := 0;
    END_CASE;
END_FUNCTION

FUNCTION ScheduleKey : DINT
    VAR_INPUT Y : DINT; M : DINT; D : DINT; H : DINT; Min : DINT; END_VAR
    VAR PrevY : DINT; PrevM : DINT; PrevD : DINT; NowMin : DINT; StartMin : DINT; Duration : DINT; END_VAR

    ScheduleKey := 0;
    IF (Y < 1970) OR (M < 1) OR (M > 12) OR (D < 1) OR (D > DaysInMonth(Y, M))
        OR (H < 0) OR (H > 23) OR (Min < 0) OR (Min > 59) THEN
        RETURN;
    END_IF;
    NowMin := H * 60 + Min;
    CASE M OF
        12, 1, 2: StartMin := 720; Duration := 10;
        3, 4, 5: StartMin := 390; Duration := 20;
        6, 7, 8: StartMin := 1420; Duration := 15;
        9, 10, 11: StartMin := 420; Duration := 15;
    END_CASE;
    IF (NowMin >= StartMin) AND (NowMin < StartMin + 4 * Duration) THEN
        ScheduleKey := Y * 10000 + M * 100 + D;
        RETURN;
    END_IF;
    (* The previous civil date owns the window after midnight. *)
    IF NowMin < 40 THEN
        PrevY := Y;
        PrevM := M;
        PrevD := D - 1;
        IF PrevD = 0 THEN
            PrevM := M - 1;
            IF PrevM = 0 THEN
                PrevM := 12;
                PrevY := Y - 1;
            END_IF;
            PrevD := DaysInMonth(PrevY, PrevM);
        END_IF;
        IF (PrevM >= 6) AND (PrevM <= 8) THEN
            ScheduleKey := PrevY * 10000 + PrevM * 100 + PrevD;
        END_IF;
    END_IF;
END_FUNCTION

FUNCTION ScheduleSlot : DINT
    VAR_INPUT KeyVal : DINT; H : DINT; Min : DINT; END_VAR
    VAR StartMonth : DINT; StartMin : DINT; Duration : DINT; Remaining : DINT; Slot : DINT; END_VAR

    ScheduleSlot := -1;
    IF KeyVal = 0 THEN RETURN; END_IF;
    StartMonth := (KeyVal MOD 10000) / 100;
    CASE StartMonth OF
        12, 1, 2: StartMin := 720; Duration := 10;
        3, 4, 5: StartMin := 390; Duration := 20;
        6, 7, 8: StartMin := 1420; Duration := 15;
        9, 10, 11: StartMin := 420; Duration := 15;
        ELSE RETURN;
    END_CASE;
    Remaining := H * 60 + Min - StartMin;
    IF Remaining < 0 THEN Remaining := Remaining + 1440; END_IF;
    Slot := 0;
    WHILE (Remaining >= Duration) AND (Slot < 4) DO
        Remaining := Remaining - Duration;
        Slot := Slot + 1;
    END_WHILE;
    IF Slot < 4 THEN ScheduleSlot := Slot; END_IF;
END_FUNCTION

FUNCTION NextCancelKey : DINT
    VAR_INPUT KeyVal : DINT; Command : BOOL; Previous : DINT; END_VAR

    NextCancelKey := 0;
    IF KeyVal <> 0 THEN
        IF Command OR (Previous = KeyVal) THEN NextCancelKey := KeyVal; END_IF;
    END_IF;
END_FUNCTION

FUNCTION SelectZone : DINT
    VAR_INPUT Slot : DINT; EmergOk : BOOL; Empty : BOOL; Cancelled : BOOL; Temp : DINT; Rain : BOOL; M0 : BOOL; M1 : BOOL; M2 : BOOL; M3 : BOOL;
        Cmd0 : BOOL; Cmd1 : BOOL; Cmd2 : BOOL; Cmd3 : BOOL; CmdPump : BOOL; END_VAR
    VAR I : DINT; VerifyCount : DINT; Safe : BOOL; END_VAR

    SelectZone := -1;
    VerifyCount := 0;
    REPEAT
        Safe := EmergOk AND (NOT Empty) AND (NOT Cmd0) AND (NOT Cmd1)
            AND (NOT Cmd2) AND (NOT Cmd3) AND (NOT CmdPump);
        VerifyCount := VerifyCount + 1;
    UNTIL Safe OR (VerifyCount >= 1) END_REPEAT;
    IF (Slot < 0) OR (Slot > 3) THEN RETURN; END_IF;
    FOR I := 0 TO 3 BY 1 DO
        IF NOT Safe THEN EXIT; END_IF;
        IF Cancelled THEN EXIT; END_IF;
        IF Temp < 20 THEN EXIT; END_IF;
        IF I <> Slot THEN CONTINUE; END_IF;
        IF Rain AND (I >= 2) THEN CONTINUE; END_IF;
        IF ((I = 0) AND M0) OR ((I = 1) AND M1) OR ((I = 2) AND M2) OR ((I = 3) AND M3) THEN
            CONTINUE;
        END_IF;
        SelectZone := I;
    END_FOR;
END_FUNCTION

FUNCTION ValveForZone : BOOL
    VAR_INPUT Selected : DINT; Number : DINT; END_VAR

    ValveForZone := Selected = Number;
END_FUNCTION

FUNCTION IsBlocked : BOOL
    VAR_INPUT Slot : DINT; EmergOk : BOOL; Empty : BOOL; Cancelled : BOOL; Temp : DINT; Rain : BOOL; END_VAR

    IsBlocked := (Slot >= 0) AND EmergOk AND (NOT Empty) AND (Cancelled OR (Temp < 20) OR Rain);
END_FUNCTION

FUNCTION IsCancelled : BOOL
    VAR_INPUT KeyVal : DINT; Latched : DINT; END_VAR
    IsCancelled := (KeyVal <> 0) AND (Latched = KeyVal);
END_FUNCTION

FUNCTION PumpForZone : BOOL
    VAR_INPUT Selected : DINT; END_VAR
    PumpForZone := Selected >= 0;
END_FUNCTION

FUNCTION CriticalAlarm : BOOL
    VAR_INPUT EmergOk : BOOL; Empty : BOOL; END_VAR
    CriticalAlarm := (NOT EmergOk) OR Empty;
END_FUNCTION

PROGRAM OB_MAIN

    WindowKey := ScheduleKey(Year, Month, Day, Hour, Minute);
    ActiveSlot := ScheduleSlot(WindowKey, Hour, Minute);
    CancelWindowKey := NextCancelKey(WindowKey, CancelCmd, CancelWindowKey);
    (* Break before make: clear all commands before verifying and selecting a zone. *)
    PumpOn := FALSE;
    Valve0 := FALSE;
    Valve1 := FALSE;
    Valve2 := FALSE;
    Valve3 := FALSE;
    ActiveZone := SelectZone(ActiveSlot, EmergencyOk, TankEmpty,
        IsCancelled(WindowKey, CancelWindowKey), TempTenths, RainDetected,
        MaintZ0, MaintZ1, MaintZ2, MaintZ3,
        Valve0, Valve1, Valve2, Valve3, PumpOn);
    Valve0 := ValveForZone(ActiveZone, 0);
    Valve1 := ValveForZone(ActiveZone, 1);
    Valve2 := ValveForZone(ActiveZone, 2);
    Valve3 := ValveForZone(ActiveZone, 3);
    PumpOn := PumpForZone(ActiveZone);
    AlarmLight := CriticalAlarm(EmergencyOk, TankEmpty);
    BlockedLight := IsBlocked(ActiveSlot, EmergencyOk, TankEmpty,
        IsCancelled(WindowKey, CancelWindowKey), TempTenths, RainDetected);
END_PROGRAM
