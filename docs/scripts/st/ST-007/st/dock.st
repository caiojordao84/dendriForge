(* Instrument the admission check so a rejected request is observable too. *)
VAR_GLOBAL
    GuardCalls : INT := INT#0;
END_VAR

FUNCTION CheckClear : BOOL
    VAR_INPUT
        Busy : BOOL;
    END_VAR
    GuardCalls := GuardCalls + INT#1;
    CheckClear := NOT Busy;
END_FUNCTION

(* Logical inputs, lamps and cross-scan state for a single shared lane. *)
VAR_GLOBAL
    Now : TIME := T#0ms;
    ReqIn : BOOL := FALSE;
    ReqOut : BOOL := FALSE;
    Occupied : BOOL := FALSE;

    InGreen : BOOL := FALSE;
    OutGreen : BOOL := FALSE;
    InRed : BOOL := TRUE;
    OutRed : BOOL := TRUE;
    WaitIn : BOOL := FALSE;
    WaitOut : BOOL := FALSE;

    PrevIn : BOOL := FALSE;
    PrevOut : BOOL := FALSE;
    PreferOut : BOOL := FALSE;
    PhaseStart : TIME := T#0ms;
    Phase : INT := INT#0;
END_VAR

PROGRAM OB_MAIN
    VAR CONSTANT
        Clearance : TIME := T#250ms;
        MinGreen : TIME := T#1s;
        FullGreen : TIME := T#3s;
    END_VAR
    VAR
        WantIn : BOOL;
        WantOut : BOOL;
        PickOut : BOOL;
        Elapsed : TIME;
    END_VAR
    (* Capture both edges before arbitration. A held button cannot requeue. *)
    WantIn := WaitIn OR (ReqIn AND NOT PrevIn);
    WantOut := WaitOut OR (ReqOut AND NOT PrevOut);
    PrevIn := ReqIn;
    PrevOut := ReqOut;
    GuardCalls := INT#0;
    Elapsed := Now - PhaseStart;

    CASE Phase OF
        INT#1:  (* Both red. Only sample occupancy for an eligible request. *)
            IF (Elapsed >= Clearance) AND (WantIn OR WantOut) THEN
                IF CheckClear(Occupied) THEN
                    IF WantIn XOR WantOut THEN
                        PickOut := WantOut;
                    ELSE
                        PickOut := PreferOut;
                    END_IF;
                    IF PickOut THEN
                        Phase := INT#3;
                    ELSE
                        Phase := INT#2;
                    END_IF;
                    PhaseStart := Now;
                    PreferOut := NOT PickOut;
                END_IF;
            END_IF;
        INT#2:  (* Inbound green. A waiting outbound truck may shorten it. *)
            IF (Elapsed >= FullGreen) OR (WantOut AND (Elapsed >= MinGreen)) THEN
                Phase := INT#1;
                PhaseStart := Now;
            END_IF;
        INT#3:  (* Outbound green. Never skip the following clearance interval. *)
            IF (Elapsed >= FullGreen) OR (WantIn AND (Elapsed >= MinGreen)) THEN
                Phase := INT#1;
                PhaseStart := Now;
            END_IF;
    ELSE
        (* Boot or unknown phase. Start a full clearance at this scan's timestamp. *)
        Phase := INT#1;
        PhaseStart := Now;
    END_CASE;

    (* Decode a single phase, then consume only requests served by this scan. *)
    InGreen := Phase = INT#2;
    OutGreen := Phase = INT#3;
    InRed := NOT InGreen;
    OutRed := NOT OutGreen;
    WaitIn := WantIn AND InRed;
    WaitOut := WantOut AND OutRed;
END_PROGRAM
