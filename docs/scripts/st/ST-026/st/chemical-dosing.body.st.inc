(* Main cyclic program body for ST-026 asynchronous chemical dosing station. *)
PROGRAM OB_MAIN
    ValveCmd := StepDosingCycle(NowMs, ManualCmd, ResetCmd, TankLow, RawAdc, I2cAck, ShtB0, ShtB1, ShtCrcT, ShtB3, ShtB4, ShtCrcH);
END_PROGRAM
