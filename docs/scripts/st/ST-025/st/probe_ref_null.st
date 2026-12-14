(* Isolated REF_TO, REF(), ^, and NULL reference boundary probe for ST-025. *)
TYPE
    FramePtr : REF_TO DINT;
END_TYPE

VAR_GLOBAL
    TargetOffset : DINT := 34;
    AliasRef : FramePtr;
END_VAR

PROGRAM OB_MAIN
    VAR
        Sampled : DINT := 0;
    END_VAR
    AliasRef := NULL;
    AliasRef := REF(TargetOffset);
    Sampled := AliasRef^;
END_PROGRAM
