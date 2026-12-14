INTERFACE IActuator
    METHOD ScaleCommand : DINT
        VAR_INPUT
            Command : DINT;
        END_VAR
    END_METHOD
END_INTERFACE

FUNCTION_BLOCK Valve IMPLEMENTS IActuator
    METHOD ScaleCommand : DINT
        VAR_INPUT
            Command : DINT;
        END_VAR
        ScaleCommand := Command * 2;
    END_METHOD
END_FUNCTION_BLOCK

FUNCTION_BLOCK Drive IMPLEMENTS IActuator
    METHOD ScaleCommand : DINT
        VAR_INPUT
            Command : DINT;
        END_VAR
        ScaleCommand := Command + 5;
    END_METHOD
END_FUNCTION_BLOCK

FUNCTION EvaluateCommand : DINT
    VAR_IN_OUT
        Device : IActuator;
    END_VAR
    VAR_INPUT
        Command : DINT;
    END_VAR
    EvaluateCommand := Device.ScaleCommand(Command);
END_FUNCTION

VAR_GLOBAL
    ValveResult : DINT;
    DriveResult : DINT;
END_VAR

PROGRAM OB_MAIN
    VAR
        TestValve : Valve;
        TestDrive : Drive;
    END_VAR
    ValveResult := EvaluateCommand(TestValve, 20);
    DriveResult := EvaluateCommand(TestDrive, 20);
END_PROGRAM
