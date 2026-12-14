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
