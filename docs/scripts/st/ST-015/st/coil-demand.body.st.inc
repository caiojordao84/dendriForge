    // CoilSlot: 0 = A+, 1 = A-, 2 = B+, 3 = B-.
    CoilDemand := FALSE;
    CASE Recipe OF
        0: (* RECIPE_CROSS: A+ B+ A- B- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := CoilSlot = 0;
                2:
                    CoilDemand := CoilSlot = 2;
                3:
                    CoilDemand := CoilSlot = 1;
                4:
                    CoilDemand := CoilSlot = 3;
            END_CASE;
        1: (* RECIPE_SEQUENTIAL: A+ A- B+ B- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := CoilSlot = 0;
                2:
                    CoilDemand := CoilSlot = 1;
                3:
                    CoilDemand := CoilSlot = 2;
                4:
                    CoilDemand := CoilSlot = 3;
            END_CASE;
        2: (* RECIPE_DUAL_CLAMP: (A+ B+) A- B- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := (CoilSlot = 0) OR (CoilSlot = 2);
                2:
                    CoilDemand := CoilSlot = 1;
                3:
                    CoilDemand := CoilSlot = 3;
            END_CASE;
        3: (* RECIPE_CLAMP_PRESS: A+ B+ B- A- *)
            CASE CurrentPhase OF
                1:
                    CoilDemand := CoilSlot = 0;
                2:
                    CoilDemand := CoilSlot = 2;
                3:
                    CoilDemand := CoilSlot = 3;
                4:
                    CoilDemand := CoilSlot = 1;
            END_CASE;
    END_CASE;
END_FUNCTION
