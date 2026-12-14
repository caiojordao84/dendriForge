(* Logical I/O for a cyclic PLC task. *)
VAR_GLOBAL
    ChannelA : BOOL := FALSE;
    ChannelB : BOOL := FALSE;
    LoadPosition : BOOL := FALSE;
    Preset : DINT := DINT#0;
    Publish : BOOL := FALSE;

    Position : DINT := DINT#0;
    Status : UINT := UINT#0;
    FrameReady : BOOL := FALSE;
    Tx0 : BYTE;
    Tx1 : BYTE;
    Tx2 : BYTE;
    Tx3 : BYTE;
    Tx4 : BYTE;
    Tx5 : BYTE;

    Armed : BOOL := FALSE;
END_VAR

PROGRAM OB_MAIN
    VAR
        Rising : BOOL;
    END_VAR
