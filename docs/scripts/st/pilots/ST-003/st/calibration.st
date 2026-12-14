USING std.iec.math;

(* Pressure transmitter, 4 to 20 mA in microamps, and two drive profiles. *)
VAR_GLOBAL
    Raw : DINT;
    Compact : BOOL;
    Enable : BOOL;

    UnderRange : BOOL;
    OverRange : BOOL;
    PressureBar : REAL;
    FrequencyHz : LREAL;
    DriveCode : DINT;
END_VAR

PROGRAM OB_MAIN
    VAR
        ClampedRaw : DINT;
        Span : DINT;
        OffsetCounts : DINT;
        Fraction : LREAL;
    END_VAR
    (* Check the original reading. Saturation would hide both range faults. *)
    UnderRange := Raw < DINT#4000;
    OverRange := Raw > DINT#20000;
    ClampedRaw := LIMIT(DINT#4000, Raw, DINT#20000);

    (* Select the output span before using it, even on a live profile change. *)
    IF Compact THEN
        Span := 4095;
    ELSE
        Span := 27648;
    END_IF;

    (* The pressure display stays active while the drive is disabled. *)
    OffsetCounts := ClampedRaw - DINT#4000;
    Fraction := DINT_TO_LREAL(OffsetCounts) / LREAL#1.6E+4;
    PressureBar := LREAL_TO_REAL(Fraction * LREAL#1.0E+1);

    IF Enable THEN
        FrequencyHz := Fraction * LREAL#5.0E+1;
        (* Add half the input span to round ties up before integer division. *)
        DriveCode := (OffsetCounts * Span + DINT#8000) / DINT#16000;
    ELSE
        FrequencyHz := 0.0;
        DriveCode := 0;
    END_IF;
END_PROGRAM
