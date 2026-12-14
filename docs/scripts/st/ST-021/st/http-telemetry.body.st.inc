(* Main cyclic program body for ST-021 HTTP/1.1 telemetry and pump control server. *)
PROGRAM OB_MAIN
    HttpStatus := StepHttpTelemetry(NowMs, TempTenths, PressTenths, ExtFault, RxChunkValid, RxChunk);
END_PROGRAM
