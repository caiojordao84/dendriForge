(* Isolated object-oriented interface and override portability probe. *)
INTERFACE IElevatorSafety
    METHOD CanMove : BOOL
    END_METHOD
END_INTERFACE
FUNCTION_BLOCK FreightSafety IMPLEMENTS IElevatorSafety
    METHOD PUBLIC CanMove : BOOL
        CanMove := TRUE;
    END_METHOD
END_FUNCTION_BLOCK
FUNCTION_BLOCK GuardedFreightSafety EXTENDS FreightSafety
    METHOD PUBLIC OVERRIDE FINAL CanMove : BOOL
        CanMove := FALSE;
    END_METHOD
END_FUNCTION_BLOCK
