(* Isolated PUBLIC / PRIVATE / PROTECTED method visibility boundary probe for ST-021. *)
FUNCTION_BLOCK TelemetryAuthGuard
    VAR_OUTPUT
        RequestCount : DINT := 0;
        LastStatus : DINT := 0;
    END_VAR
    VAR
        SafetyLocked : BOOL := FALSE;
        SetpointTenths : DINT := 250;
    END_VAR

    METHOD PRIVATE ValidateRange : BOOL
        VAR_INPUT
            Tenths : DINT;
        END_VAR
        ValidateRange := (Tenths >= 150) AND (Tenths <= 600);
    END_METHOD

    METHOD PROTECTED RecordStatus : DINT
        VAR_INPUT
            StatusCode : DINT;
        END_VAR
        THIS^.RequestCount := THIS^.RequestCount + 1;
        THIS^.LastStatus := StatusCode;
        RecordStatus := StatusCode;
    END_METHOD

    METHOD PUBLIC ApplySetpoint : DINT
        VAR_INPUT
            Tenths : DINT;
        END_VAR
        IF THIS^.SafetyLocked THEN
            ApplySetpoint := THIS^.RecordStatus(409);
            RETURN;
        END_IF;
        IF NOT THIS^.ValidateRange(Tenths) THEN
            ApplySetpoint := THIS^.RecordStatus(400);
            RETURN;
        END_IF;
        THIS^.SetpointTenths := Tenths;
        ApplySetpoint := THIS^.RecordStatus(200);
    END_METHOD
END_FUNCTION_BLOCK

PROGRAM OB_MAIN
    VAR
        Guard : TelemetryAuthGuard;
        Code : DINT := 0;
    END_VAR
    Code := Guard.ApplySetpoint(325);
END_PROGRAM
