    (* Saturation flags describe the attempted step, rather than the position alone. *)
    StepStatus := UINT#0;
    IF NOT Rebase THEN
        IF Reverse THEN
            IF Current = Lower THEN
                StepStatus := LowerFlag;
            END_IF;
        ELSE
            StepStatus := WORD_TO_UINT(SHL(DirectionOne, UINT#2));
            IF Current = Upper THEN
                StepStatus := StepStatus + UpperFlag;
            END_IF;
        END_IF;
    END_IF;
END_FUNCTION
