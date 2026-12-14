    CASE SelectCode OF
        0: (* RECIPE_CROSS *)
            DecodeRecipe := 0;
        1: (* RECIPE_SEQUENTIAL *)
            DecodeRecipe := 1;
        2: (* RECIPE_DUAL_CLAMP *)
            DecodeRecipe := 2;
        3: (* RECIPE_CLAMP_PRESS *)
            DecodeRecipe := 3;
        ELSE
            DecodeRecipe := 0;
    END_CASE;
END_FUNCTION
