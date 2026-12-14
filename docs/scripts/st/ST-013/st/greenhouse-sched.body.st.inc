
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
