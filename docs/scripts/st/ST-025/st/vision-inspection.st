(* Dual-MCU vision inspection and distance EMA motion controller for ST-025. *)
VAR_GLOBAL
    NowMs : DINT := 0;
    RxByteValid : BOOL := FALSE;
    RxByte : BYTE := BYTE#16#00;
    RangeSampleValid : BOOL := FALSE;
    RangeSampleMm : DINT := 0;

    CameraLinked : BOOL := FALSE;
    LastSeq : DINT := 0;
    ValidFrames : DINT := 0;
    ObsValid : BOOL := FALSE;
    ObsOffset : DINT := 0;
    LastCameraMs : DINT := 0;
    CrcErrors : DINT := 0;
    StaleSeqCount : DINT := 0;

    RawDistMm : DINT := 0;
    EmaQ8 : DINT := 0;
    FilteredDistMm : DINT := 0;
    LastRangeMs : DINT := 0;

    MotionActive : BOOL := FALSE;
    LinkLostLight : BOOL := TRUE;
    BasePwm : DINT := 0;
    LeftPwm : DINT := 0;
    RightPwm : DINT := 0;

    RxLen : DINT := 0;
    RxBuf : ARRAY[0..5] OF BYTE;
END_VAR

(* Compute elapsed milliseconds since timestamp RefMs. *)
FUNCTION CalcElapsedMs : DINT
    VAR_INPUT
        CurMs : DINT;
        RefMs : DINT;
    END_VAR
    CalcElapsedMs := CurMs - RefMs;
END_FUNCTION

(* Copy a typed DINT value for Ladder transitions. *)
FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val;
END_FUNCTION

(* Bitwise 8-bit XOR over DINT operands without dialect-specific bit builtins. *)
FUNCTION XorDint8 : DINT
    VAR_INPUT
        A : DINT;
        B : DINT;
    END_VAR
    VAR_TEMP
        Pow2 : DINT;
        BitIdx : DINT;
        Acc : DINT;
    END_VAR
    Pow2 := 1;
    Acc := 0;
    FOR BitIdx := 0 TO 7 BY 1 DO
        IF ((A / Pow2) MOD 2) <> ((B / Pow2) MOD 2) THEN
            Acc := Acc + Pow2;
        END_IF;
        Pow2 := Pow2 * 2;
    END_FOR;
    XorDint8 := Acc;
END_FUNCTION

(* CRC-8 (poly 0x07, init 0x00) over the 3-byte vision observation payload [Seq, Valid, EncOff]. *)
FUNCTION ComputeVisionCrc8 : DINT
    VAR_INPUT
        B1 : BYTE;
        B2 : BYTE;
        B3 : BYTE;
    END_VAR
    VAR_TEMP
        Crc : DINT;
        Idx : DINT;
        BitIdx : DINT;
        CurByte : DINT;
    END_VAR
    Crc := 0;
    FOR Idx := 1 TO 3 BY 1 DO
        IF Idx = 1 THEN
            CurByte := BYTE_TO_DINT(B1);
        ELSIF Idx = 2 THEN
            CurByte := BYTE_TO_DINT(B2);
        ELSE
            CurByte := BYTE_TO_DINT(B3);
        END_IF;
        Crc := XorDint8(Crc, CurByte);
        FOR BitIdx := 0 TO 7 BY 1 DO
            IF (Crc / 128) <> 0 THEN
                Crc := XorDint8((Crc * 2) MOD 256, 7);
            ELSE
                Crc := (Crc * 2) MOD 256;
            END_IF;
        END_FOR;
    END_FOR;
    ComputeVisionCrc8 := Crc;
END_FUNCTION

(* Push one UART byte into the 6-byte 0xA5 vision decoder; return TRUE when a valid frame updates state. *)
FUNCTION PushVisionByte : BOOL
    VAR_INPUT
        ByteIn : BYTE;
        CurMs : DINT;
    END_VAR
    VAR_TEMP
        BVal : DINT;
        SeqVal : DINT;
        ValidVal : DINT;
        EncOff : DINT;
        HiNib : DINT;
        LoNib : DINT;
        CalcCrc : DINT;
        Forward : DINT;
    END_VAR
    BVal := BYTE_TO_DINT(ByteIn);
    IF RxLen = 0 THEN
        IF BVal = 165 THEN
            RxBuf[0] := ByteIn;
            RxLen := 1;
        END_IF;
        PushVisionByte := FALSE;
        RETURN;
    END_IF;

    (* Resynchronize immediately if 0xA5 arrives mid-frame (payload bytes are always <= 127). *)
    IF BVal = 165 THEN
        RxBuf[0] := ByteIn;
        RxLen := 1;
        PushVisionByte := FALSE;
        RETURN;
    END_IF;

    RxBuf[RxLen] := ByteIn;
    RxLen := RxLen + 1;
    IF RxLen < 6 THEN
        PushVisionByte := FALSE;
        RETURN;
    END_IF;

    RxLen := 0;
    SeqVal := BYTE_TO_DINT(RxBuf[1]);
    ValidVal := BYTE_TO_DINT(RxBuf[2]);
    EncOff := BYTE_TO_DINT(RxBuf[3]);
    HiNib := BYTE_TO_DINT(RxBuf[4]);
    LoNib := BYTE_TO_DINT(RxBuf[5]);
    IF (SeqVal > 127) OR (ValidVal > 1) OR (EncOff > 126) OR (HiNib > 15) OR (LoNib > 15) THEN
        CrcErrors := CrcErrors + 1;
        PushVisionByte := FALSE;
        RETURN;
    END_IF;

    CalcCrc := ComputeVisionCrc8(RxBuf[1], RxBuf[2], RxBuf[3]);
    IF ((HiNib * 16) + LoNib) <> CalcCrc THEN
        CrcErrors := CrcErrors + 1;
        PushVisionByte := FALSE;
        RETURN;
    END_IF;

    Forward := (SeqVal + 128 - LastSeq) MOD 128;
    IF CameraLinked AND ((Forward = 0) OR (Forward >= 64)) THEN
        StaleSeqCount := StaleSeqCount + 1;
        PushVisionByte := FALSE;
        RETURN;
    END_IF;

    CameraLinked := TRUE;
    LastSeq := SeqVal;
    LastCameraMs := CurMs;
    ObsValid := ValidVal = 1;
    ObsOffset := EncOff - 63;
    IF NOT ObsValid THEN
        ValidFrames := 0;
    ELSIF ValidFrames < 2 THEN
        ValidFrames := ValidFrames + 1;
    END_IF;
    PushVisionByte := TRUE;
END_FUNCTION

(* Update Q8 fixed-point distance EMA on a fresh range measurement and return FilteredDistMm. *)
FUNCTION UpdateRangeEma : DINT
    VAR_INPUT
        SampleMm : DINT;
        CurMs : DINT;
    END_VAR
    VAR_TEMP
        SampleQ8 : DINT;
    END_VAR
    IF (SampleMm < 20) OR (SampleMm > 4000) THEN
        RawDistMm := 0;
        EmaQ8 := 0;
        FilteredDistMm := 0;
        UpdateRangeEma := 0;
        RETURN;
    END_IF;
    SampleQ8 := SampleMm * 256;
    IF RawDistMm = 0 THEN
        EmaQ8 := SampleQ8;
    ELSE
        EmaQ8 := (3 * EmaQ8 + SampleQ8) / 4;
    END_IF;
    RawDistMm := SampleMm;
    LastRangeMs := CurMs;
    FilteredDistMm := (EmaQ8 + 128) / 256;
    UpdateRangeEma := FilteredDistMm;
END_FUNCTION

(* Compute clamped wheel PWM = Base + SideSign * (ObsOffset / 2). *)
FUNCTION ComputeWheelPwm : DINT
    VAR_INPUT
        Base : DINT;
        Offset : DINT;
        SideSign : DINT;
    END_VAR
    VAR_TEMP
        Turn : DINT;
        Val : DINT;
    END_VAR
    IF Base <= 0 THEN
        ComputeWheelPwm := 0;
        RETURN;
    END_IF;
    Turn := Offset / 2;
    Val := Base + (SideSign * Turn);
    IF Val < 0 THEN
        Val := 0;
    ELSIF Val > 255 THEN
        Val := 255;
    END_IF;
    ComputeWheelPwm := Val;
END_FUNCTION

(* Step one deterministic vision inspection and motion scan; returns MotionActive. *)
FUNCTION StepVisionCell : BOOL
    VAR_INPUT
        CurMs : DINT;
        RxValidIn : BOOL;
        RxByteIn : BYTE;
        RangeValidIn : BOOL;
        RangeMmIn : DINT;
    END_VAR
    VAR_TEMP
        DummyRx : BOOL;
        DummyDist : DINT;
    END_VAR
    NowMs := CurMs;
    RxByteValid := RxValidIn;
    RxByte := RxByteIn;
    RangeSampleValid := RangeValidIn;
    RangeSampleMm := RangeMmIn;

    IF CameraLinked AND ((CurMs - LastCameraMs) >= 300) THEN
        CameraLinked := FALSE;
        ValidFrames := 0;
        RxLen := 0;
    END_IF;
    IF (RawDistMm > 0) AND ((CurMs - LastRangeMs) >= 150) THEN
        RawDistMm := 0;
        EmaQ8 := 0;
        FilteredDistMm := 0;
    END_IF;

    IF RxValidIn THEN
        DummyRx := PushVisionByte(RxByteIn, CurMs);
    END_IF;
    IF RangeValidIn THEN
        DummyDist := UpdateRangeEma(RangeMmIn, CurMs);
    END_IF;

    MotionActive := CameraLinked AND (ValidFrames >= 2) AND (RawDistMm > 250);
    IF NOT MotionActive THEN
        BasePwm := 0;
        LeftPwm := 0;
        RightPwm := 0;
    ELSE
        IF (RawDistMm <= 450) OR (FilteredDistMm <= 450) THEN
            BasePwm := 64;
        ELSE
            BasePwm := 120;
        END_IF;
        LeftPwm := ComputeWheelPwm(BasePwm, ObsOffset, 1);
        RightPwm := ComputeWheelPwm(BasePwm, ObsOffset, -1);
    END_IF;
    LinkLostLight := NOT CameraLinked;
    StepVisionCell := MotionActive;
END_FUNCTION
(* Main cyclic program body for ST-025 vision inspection cell. *)
PROGRAM OB_MAIN
    MotionActive := StepVisionCell(NowMs, RxByteValid, RxByte, RangeSampleValid, RangeSampleMm);
END_PROGRAM
