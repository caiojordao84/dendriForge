    (* Evaluate limit switches required for the active recipe step. *)
    StepTargetsMet := FALSE;
    CASE Recipe OF
        0: (* RECIPE_CROSS: A+ B+ A- B- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0);
                2:
                    StepTargetsMet := B1 AND (NOT B0);
                3:
                    StepTargetsMet := A0 AND (NOT A1);
                4:
                    StepTargetsMet := B0 AND (NOT B1);
            END_CASE;
        1: (* RECIPE_SEQUENTIAL: A+ A- B+ B- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0);
                2:
                    StepTargetsMet := A0 AND (NOT A1);
                3:
                    StepTargetsMet := B1 AND (NOT B0);
                4:
                    StepTargetsMet := B0 AND (NOT B1);
            END_CASE;
        2: (* RECIPE_DUAL_CLAMP: (A+ B+) A- B- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0) AND B1 AND (NOT B0);
                2:
                    StepTargetsMet := A0 AND (NOT A1);
                3:
                    StepTargetsMet := B0 AND (NOT B1);
            END_CASE;
        3: (* RECIPE_CLAMP_PRESS: A+ B+ B- A- *)
            CASE CurrentPhase OF
                1:
                    StepTargetsMet := A1 AND (NOT A0);
                2:
                    StepTargetsMet := B1 AND (NOT B0);
                3:
                    StepTargetsMet := B0 AND (NOT B1);
                4:
                    StepTargetsMet := A0 AND (NOT A1);
            END_CASE;
    END_CASE;
END_FUNCTION
