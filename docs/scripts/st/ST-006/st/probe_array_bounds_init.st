(* Boundary probe: 1-based array bounds and array literal initializer. *)
VAR_GLOBAL
    DigitMasksOneBased : ARRAY[1..10] OF BYTE := [
        BYTE#16#3F, BYTE#16#06, BYTE#16#5B, BYTE#16#4F, BYTE#16#66,
        BYTE#16#6D, BYTE#16#7D, BYTE#16#07, BYTE#16#7F, BYTE#16#6F
    ];
END_VAR

PROGRAM OB_MAIN
    VAR
        SampleMask : BYTE;
    END_VAR
    SampleMask := DigitMasksOneBased[1];
END_PROGRAM
