USING std.iec.math;

FUNCTION ProfileAdcMax : LREAL
    VAR_INPUT
        BoardKind : DINT;
    END_VAR
    VAR CONSTANT
        MaxPico : LREAL := 6.5535E4;
        MaxEsp32 : LREAL := 4.095e3;
        MaxUno : LREAL := 1.023e3;
    END_VAR
    VAR
        Result : LREAL := 4.095e3;
    END_VAR
    CASE BoardKind OF
        0: Result := MaxPico;
        1: Result := MaxEsp32;
        2: Result := MaxUno;
    ELSE
        Result := MaxEsp32;
    END_CASE;
    ProfileAdcMax := Result;
END_FUNCTION

FUNCTION ProfileOutMax : DINT
    VAR_INPUT
        BoardKind : DINT;
    END_VAR
    VAR
        Result : DINT := 65535;
    END_VAR
    CASE BoardKind OF
        0: Result := 65535;
        1: Result := 65535;
        2: Result := 255;
    ELSE
        Result := 65535;
    END_CASE;
    ProfileOutMax := Result;
END_FUNCTION

FUNCTION RoundHalfUp : DINT
    VAR_INPUT
        Val : REAL;
    END_VAR
    VAR CONSTANT
        Half : REAL := 5.0e-1;
    END_VAR
    VAR
        Shifted : REAL;
        Floored : DINT;
    END_VAR
    Shifted := Val + Half;
    Floored := REAL_TO_DINT(Shifted);
    IF DINT_TO_REAL(Floored) > Shifted THEN
        Floored := Floored - 1;
    END_IF;
    RoundHalfUp := Floored;
END_FUNCTION

FUNCTION GcdDint : DINT
    VAR_INPUT
        A : DINT;
        B : DINT;
    END_VAR
    VAR
        X : DINT;
        Y : DINT;
        Rem : DINT;
        Result : DINT := 1;
    END_VAR
    X := A;
    Y := B;
    IF X > 0 THEN
        WHILE Y <> 0 DO
            Rem := X MOD Y;
            X := Y;
            Y := Rem;
        END_WHILE;
        Result := X;
    END_IF;
    GcdDint := Result;
END_FUNCTION

FUNCTION CalcVoltageV : LREAL
    VAR_INPUT
        BoardKind : DINT;
        Raw : DINT;
    END_VAR
    VAR CONSTANT
        VRef : LREAL := 3.3e0;
    END_VAR
    CalcVoltageV := DINT_TO_LREAL(Raw) * VRef / ProfileAdcMax(BoardKind);
END_FUNCTION

FUNCTION CalcUnderRange : BOOL
    VAR_INPUT
        En : BOOL;
        BoardKind : DINT;
        Raw : DINT;
    END_VAR
    VAR CONSTANT
        VCalMin : LREAL := 0.5e0;
    END_VAR
    CalcUnderRange := En AND (CalcVoltageV(BoardKind, Raw) < VCalMin);
END_FUNCTION

FUNCTION CalcOverRange : BOOL
    VAR_INPUT
        En : BOOL;
        BoardKind : DINT;
        Raw : DINT;
    END_VAR
    VAR CONSTANT
        VCalMax : LREAL := 3.0e0;
    END_VAR
    CalcOverRange := En AND (CalcVoltageV(BoardKind, Raw) > VCalMax);
END_FUNCTION

FUNCTION CalcVoltageMv : DINT
    VAR_INPUT
        En : BOOL;
        BoardKind : DINT;
        Raw : DINT;
    END_VAR
    VAR CONSTANT
        MvScale : LREAL := 1.0e3;
    END_VAR
    VAR
        Result : DINT := 0;
    END_VAR
    IF En THEN
        Result := LIMIT(0, RoundHalfUp(LREAL_TO_REAL(CalcVoltageV(BoardKind, Raw) * MvScale)), 5000);
    END_IF;
    CalcVoltageMv := Result;
END_FUNCTION

FUNCTION CalcDutyOut : DINT
    VAR_INPUT
        En : BOOL;
        BoardKind : DINT;
        Raw : DINT;
    END_VAR
    VAR CONSTANT
        VCalMin : LREAL := 0.5e0;
        VCalSpan : LREAL := 2.5e0;
        NormLo : REAL := 0.0;
        NormHi : REAL := 1.0E+0;
    END_VAR
    VAR
        NormL : LREAL;
        Norm : REAL;
        Result : DINT := 0;
    END_VAR
    IF En THEN
        NormL := (CalcVoltageV(BoardKind, Raw) - VCalMin) / VCalSpan;
        Norm := LIMIT(NormLo, LREAL_TO_REAL(NormL), NormHi);
        Result := RoundHalfUp(Norm * DINT_TO_REAL(ProfileOutMax(BoardKind)));
    END_IF;
    CalcDutyOut := Result;
END_FUNCTION

FUNCTION CalcRatioNum : DINT
    VAR_INPUT
        En : BOOL;
        DutyCount : DINT;
        MaxOut : DINT;
    END_VAR
    VAR
        Result : DINT := 0;
    END_VAR
    IF En AND (DutyCount > 0) THEN
        Result := DutyCount / GcdDint(DutyCount, MaxOut);
    END_IF;
    CalcRatioNum := Result;
END_FUNCTION

FUNCTION CalcRatioDen : DINT
    VAR_INPUT
        En : BOOL;
        DutyCount : DINT;
        MaxOut : DINT;
    END_VAR
    VAR
        Result : DINT := 1;
    END_VAR
    IF En AND (DutyCount > 0) THEN
        Result := MaxOut / GcdDint(DutyCount, MaxOut);
    END_IF;
    CalcRatioDen := Result;
END_FUNCTION

(* Logical I/O for ST-003 analog transmitter and VFD scaling controller. *)
VAR_GLOBAL
    Enable : BOOL := FALSE;
    Profile : DINT := DINT#0;
    RawAdc : DINT := DINT#0;

    OutputEnabled : BOOL := FALSE;
    UnderRange : BOOL := FALSE;
    OverRange : BOOL := FALSE;
    VoltageMv : DINT := DINT#0;
    OutMax : DINT := DINT#65535;
    DutyOut : DINT := DINT#0;
    RatioNum : DINT := DINT#0;
    RatioDen : DINT := DINT#1;
END_VAR

PROGRAM OB_MAIN
    VAR
        LocalOutMax : DINT := DINT#65535;
        LocalDuty : DINT := DINT#0;
    END_VAR
    (* Two-point live-zero scaling across Pico, ESP32 and Uno hardware profiles. *)
    LocalOutMax := ProfileOutMax(Profile);
    LocalDuty := CalcDutyOut(Enable, Profile, RawAdc);

    // Gate outputs to safe zeros when Enable is FALSE; otherwise emit scaled values.
    OutputEnabled := Enable;
    OutMax := LocalOutMax;
    UnderRange := CalcUnderRange(Enable, Profile, RawAdc);
    OverRange := CalcOverRange(Enable, Profile, RawAdc);
    VoltageMv := CalcVoltageMv(Enable, Profile, RawAdc);
    DutyOut := LocalDuty;
    RatioNum := CalcRatioNum(Enable, LocalDuty, LocalOutMax);
    RatioDen := CalcRatioDen(Enable, LocalDuty, LocalOutMax);
END_PROGRAM
