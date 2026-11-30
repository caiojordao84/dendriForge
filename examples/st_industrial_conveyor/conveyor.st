// Modular IEC 61131-3 ST industrial conveyor with nested NAMESPACE + OOP + SEL
USING std.iec.math;
USING project.Safety;
USING project.Drive;

NAMESPACE Safety
    VAR_GLOBAL CONSTANT
        MAX_LOAD : DINT := 500;
    END_VAR

    FUNCTION IsOverload : BOOL
        VAR_INPUT
            load : DINT;
        END_VAR
        IsOverload := SEL(load > MAX_LOAD, FALSE, TRUE);
    END_FUNCTION
END_NAMESPACE

NAMESPACE Drive
    INTERFACE IConveyor
        METHOD PUBLIC Command : BOOL
            VAR_INPUT
                run_req : BOOL;
                fault : BOOL;
            END_VAR
        END_METHOD
    END_INTERFACE

    FUNCTION_BLOCK BeltDrive IMPLEMENTS IConveyor
        VAR
            running : BOOL := FALSE;
        END_VAR

        METHOD PUBLIC Command : BOOL
            VAR_INPUT
                run_req : BOOL;
                fault : BOOL;
            END_VAR
            IF fault THEN
                THIS.running := FALSE;
            ELSE
                THIS.running := run_req;
            END_IF;
            Command := THIS.running;
        END_METHOD
    END_FUNCTION_BLOCK
END_NAMESPACE

VAR_GLOBAL
    StartBtn AT %IX0.0 : BOOL;
    BeltOut AT %QX0.0 : BOOL;
    AlarmOut AT %QX0.1 : BOOL;
    belt : BeltDrive;
    cur_load : DINT := 0;
    overload_flag : BOOL := FALSE;
    belt_cmd : BOOL := FALSE;
END_VAR

PROGRAM OB_MAIN
    overload_flag := IsOverload(load := cur_load);
    belt_cmd := belt.Command(run_req := StartBtn, fault := overload_flag);
    BeltOut := belt_cmd;
    AlarmOut := overload_flag;
END_PROGRAM
