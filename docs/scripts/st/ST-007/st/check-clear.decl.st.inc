(* Instrument the admission check so a rejected request is observable too. *)
VAR_GLOBAL
    GuardCalls : INT := INT#0;
END_VAR

FUNCTION CheckClear : BOOL
    VAR_INPUT
        Busy : BOOL;
    END_VAR
