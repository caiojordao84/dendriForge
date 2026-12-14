(* Main cyclic program body for ST-025 vision inspection cell. *)
PROGRAM OB_MAIN
    MotionActive := StepVisionCell(NowMs, RxByteValid, RxByte, RangeSampleValid, RangeSampleMm);
END_PROGRAM
