    CASE Recipe OF
        2: (* RECIPE_DUAL_CLAMP *)
            IsLastStep := CurrentPhase = 3;
        ELSE
            IsLastStep := CurrentPhase = 4;
    END_CASE;
END_FUNCTION
