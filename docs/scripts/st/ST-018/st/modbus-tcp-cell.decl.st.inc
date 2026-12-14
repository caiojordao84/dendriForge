(* Fixed TCP endpoint and Modbus unit for the PLC server. *)
VAR_GLOBAL CONSTANT
    PlcIpOctet0 : DINT := 192;
    PlcIpOctet1 : DINT := 168;
    PlcIpOctet2 : DINT := 1;
    PlcIpOctet3 : DINT := 10;
    PlcTcpPort : DINT := 502;
    UnitID : DINT := 1;
END_VAR

(* Logical Modbus TCP client I/O and persistent scan state. *)
VAR_GLOBAL
    LinkCarrier : BOOL := FALSE;
    RunSwitch : BOOL := FALSE;
    ResetPB : BOOL := FALSE;
    NowMs : DINT := 0;
    DoseSetpoint : DINT := 500;
    BatchTarget : DINT := 100;
    ResponseReady : BOOL := FALSE;
    ResponseTxID : DINT := 0;
    ResponseProtocolID : DINT := 0;
    ResponseUnitID : DINT := 1;
    ResponseFunction : DINT := 0;
    ResponseByteCount : DINT := 0;
    ResponseLength : DINT := 0;
    ResponseStartAddress : DINT := 0;
    ResponseQuantity : DINT := 0;
    ResponseStatus : DINT := 0;
    ResponseActualDose : DINT := 0;
    ResponseBottleCount : DINT := 0;
    ResponseHeartbeat : DINT := 0;

    LinkState : DINT := 0;
    TxID : DINT := 0;
    ExpectedTxID : DINT := 0;
    PendingFunction : DINT := 0;
    ConsecutiveFailures : DINT := 0;
    StaleFrames : DINT := 0;
    RequestStartedMs : DINT := 0;
    LastPollMs : DINT := -200;
    DisconnectedAtMs : DINT := -2000;
    NextWrite : BOOL := FALSE;
    HeartbeatBit : BOOL := FALSE;
    SyncComplete : BOOL := FALSE;
    TxReady : BOOL := FALSE;
    TxFrameLength : DINT := 0;
    TxFrame : ARRAY[0..18] OF BYTE;
    CmdWord : DINT := 0;
    PLCStatus : DINT := 0;
    ActualDose : DINT := 0;
    BottleCount : DINT := 0;
    PLCHeartbeat : DINT := 0;
    EmergencyActive : BOOL := FALSE;
    PLCRunning : BOOL := FALSE;
    PLCFault : BOOL := FALSE;
    LinkLossAlarm : BOOL := TRUE;
    SyncOKLight : BOOL := FALSE;
    CellRunLight : BOOL := FALSE;
    PLCFaultLight : BOOL := FALSE;
END_VAR

(* Transaction zero is never emitted on the wire. *)
FUNCTION NextTransaction : DINT
    VAR_INPUT Current : DINT; END_VAR
    IF Current >= 65535 THEN
        NextTransaction := 1;
    ELSE
        NextTransaction := Current + 1;
    END_IF;
END_FUNCTION

(* Validate a seven-byte MBAP envelope and the pending transaction. *)
FUNCTION MatchMbap : BOOL
    VAR_INPUT
        ReceivedTx : DINT;
        ReceivedProtocol : DINT;
        ReceivedUnit : DINT;
        WaitingTx : DINT;
    END_VAR
    MatchMbap := (ReceivedTx = WaitingTx) AND (ReceivedProtocol = 0) AND (ReceivedUnit = UnitID);
END_FUNCTION
