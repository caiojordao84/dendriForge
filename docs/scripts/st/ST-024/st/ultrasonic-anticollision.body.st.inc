(* Main cyclic program body for ST-024 ultrasonic anticollision controller. *)
PROGRAM OB_MAIN
    ModeState := StepAnticollision(Variant, NowMs, EmergencyOk, ResetCmd, EchoUs);
END_PROGRAM
