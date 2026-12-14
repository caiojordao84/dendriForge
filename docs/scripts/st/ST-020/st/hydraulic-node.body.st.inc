(* Main cyclic program body for ST-020 hydraulic sensor node. *)
PROGRAM OB_MAIN
    SampledThisScan := StepHydraulicCycle(NowMs, ResetCmd, RawTemp, RawPress, RawCurr);
END_PROGRAM
