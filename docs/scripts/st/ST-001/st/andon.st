(* Logical I/O. Map these variables in the PLC application. *)
VAR_GLOBAL
    AlarmRequest : BOOL := FALSE;
    ActiveHigh : BOOL := TRUE;
    Now : TIME := T#0ms;
    OnTime : TIME := T#500ms;
    OffTime : TIME := T#500ms;
    LampOn : BOOL := FALSE;
    LampLevel : BOOL := FALSE;
    PhaseStart : TIME := T#0ms;
    WasRunning : BOOL := FALSE;
END_VAR

PROGRAM OB_MAIN
    VAR
        Ready : BOOL;
        Toggle : BOOL;
    END_VAR

    VAR CONSTANT
        ZeroTime : TIME := T#0ms;
    END_VAR
    (* Both configured intervals must be positive. *)
    Ready := AlarmRequest AND (OnTime > ZeroTime) AND (OffTime > ZeroTime);

    Toggle := Ready AND WasRunning AND
        (((NOT LampOn) AND ((Now - PhaseStart) >= OffTime)) OR
         (LampOn AND ((Now - PhaseStart) >= OnTime)));

    // Start the full dark interval on enable and rebase on each observed edge.
    IF (Ready AND NOT WasRunning) OR Toggle THEN
        PhaseStart := Now;
    END_IF;

    /* With active-low wiring, FALSE energizes the lamp. */
    LampOn := Ready AND (LampOn XOR Toggle);
    LampLevel := LampOn = ActiveHigh;
    WasRunning := Ready;
END_PROGRAM
