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
