    IF Candidate < Lower THEN
        LimitPosition := Lower;
    ELSIF Candidate > Upper THEN
        LimitPosition := Upper;
    ELSE
        LimitPosition := Candidate;
    END_IF;
END_FUNCTION
