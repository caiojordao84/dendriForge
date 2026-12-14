    IF Reverse THEN
        StepPosition := LimitPosition(Current - INT_TO_DINT(CountStep));
    ELSE
        StepPosition := LimitPosition(Current + INT_TO_DINT(CountStep));
    END_IF;
END_FUNCTION
