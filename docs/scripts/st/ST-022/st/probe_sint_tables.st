(* Isolated dialect probe for constant signed 8-bit lookup tables. *)
VAR_GLOBAL CONSTANT
    ProbeWeights : ARRAY[0..3] OF SINT := [SINT#-128, SINT#-1, SINT#0, SINT#127];
END_VAR
PROGRAM OB_MAIN
    VAR ProbeValue : SINT; END_VAR
    ProbeValue := ProbeWeights[0];
END_PROGRAM
