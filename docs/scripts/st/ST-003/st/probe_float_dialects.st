(* Boundary probe: shorthand floats (.5, 1.) and inline typed LIMIT arguments. *)
PROGRAM OB_MAIN
    VAR
        Norm : REAL := .5;
        MaxNorm : REAL := 1.;
    END_VAR
    Norm := LIMIT(REAL#0.0, Norm, REAL#1.0);
    IF Norm > MaxNorm THEN
        Norm := MaxNorm;
    END_IF;
END_PROGRAM
