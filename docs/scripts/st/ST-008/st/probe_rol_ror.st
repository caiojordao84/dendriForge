(* Boundary probe: standard IEC circular bit rotation ROL and ROR. *)
PROGRAM OB_MAIN
    VAR
        Mask : BYTE := BYTE#16#81;
        LeftRot : BYTE;
        RightRot : BYTE;
    END_VAR
    LeftRot := ROL(Mask, UDINT#1);
    RightRot := ROR(Mask, UDINT#1);
END_PROGRAM
