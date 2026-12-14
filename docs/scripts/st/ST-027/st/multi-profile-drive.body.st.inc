(* Main cyclic program body for ST-027 portable multi-profile controller. *)
PROGRAM OB_MAIN
    RawPwm := StepPortableDrive(ProfileId, NowMs, EnableCmd, DirReq, RawAdc, PwmChannel, FaultIn, ResetCmd);
END_PROGRAM
