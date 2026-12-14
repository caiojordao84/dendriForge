PROGRAM OB_MAIN
    VAR_TEMP
        GoodResponse : BOOL;
        Failed : BOOL;
        SendRead : BOOL;
        SendWrite : BOOL;
        SafeDose : DINT;
        SafeBatch : DINT;
    END_VAR
    TxReady := FALSE;
    Failed := FALSE;
    SendRead := FALSE;
    SendWrite := FALSE;

    IF NOT LinkCarrier THEN
        IF LinkState <> 0 THEN
            DisconnectedAtMs := NowMs;
        END_IF;
        LinkState := 0;
        PendingFunction := 0;
        SyncComplete := FALSE;
        ConsecutiveFailures := 0;
        CmdWord := 0;
        PLCStatus := 0;
        ActualDose := 0;
        BottleCount := 0;
        PLCHeartbeat := 0;
        PLCRunning := FALSE;
        EmergencyActive := FALSE;
        PLCFault := FALSE;
    ELSIF LinkState = 0 THEN
        IF (NowMs - DisconnectedAtMs) >= 2000 THEN
            LinkState := 1;
            ConsecutiveFailures := 0;
            SyncComplete := FALSE;
            NextWrite := FALSE;
            SendRead := TRUE;
        END_IF;
    ELSE
        IF ResponseReady THEN
            IF PendingFunction = 0 THEN
                StaleFrames := StaleFrames + 1;
            ELSE
                GoodResponse := MatchMbap(ResponseTxID, ResponseProtocolID, ResponseUnitID, ExpectedTxID);
                IF NOT GoodResponse THEN
                    StaleFrames := StaleFrames + 1;
                ELSIF (PendingFunction = 3) AND (ResponseFunction = 3) AND (ResponseByteCount = 8) AND (ResponseLength = 11) THEN
                    PLCStatus := ResponseStatus;
                    ActualDose := ResponseActualDose;
                    BottleCount := ResponseBottleCount;
                    PLCHeartbeat := ResponseHeartbeat;
                    PLCRunning := (PLCStatus MOD 2) <> 0;
                    EmergencyActive := ((PLCStatus / 2) MOD 2) <> 0;
                    PLCFault := ((PLCStatus / 8) MOD 2) <> 0;
                    PendingFunction := 0;
                    ConsecutiveFailures := 0;
                    LinkState := 2;
                    SyncComplete := TRUE;
                    NextWrite := TRUE;
                ELSIF (PendingFunction = 16) AND (ResponseFunction = 16) AND
                      (ResponseStartAddress = 0) AND (ResponseQuantity = 3) AND (ResponseLength = 6) THEN
                    PendingFunction := 0;
                    ConsecutiveFailures := 0;
                    NextWrite := FALSE;
                ELSE
                    Failed := TRUE;
                END_IF;
            END_IF;
        END_IF;
        IF (PendingFunction <> 0) AND ((NowMs - RequestStartedMs) >= 1000) THEN
            Failed := TRUE;
        END_IF;
        IF Failed THEN
            PendingFunction := 0;
            ConsecutiveFailures := ConsecutiveFailures + 1;
            IF ConsecutiveFailures >= 3 THEN
                LinkState := 0;
                DisconnectedAtMs := NowMs;
                SyncComplete := FALSE;
                CmdWord := 0;
                PLCStatus := 0;
                ActualDose := 0;
                BottleCount := 0;
                PLCHeartbeat := 0;
                PLCRunning := FALSE;
                EmergencyActive := FALSE;
                PLCFault := FALSE;
            END_IF;
        END_IF;
        IF (LinkState <> 0) AND (PendingFunction = 0) AND (NOT Failed) AND
           ((NowMs - LastPollMs) >= 200) THEN
            IF LinkState = 1 THEN
                SendRead := TRUE;
            ELSIF NextWrite THEN
                SendWrite := TRUE;
            ELSE
                SendRead := TRUE;
            END_IF;
        END_IF;
    END_IF;

    IF SendRead OR SendWrite THEN
        TxID := NextTransaction(TxID);
        ExpectedTxID := TxID;
        RequestStartedMs := NowMs;
        LastPollMs := NowMs;
        TxReady := TRUE;
        TxFrame[0] := DINT_TO_BYTE(TxID / 256);
        TxFrame[1] := DINT_TO_BYTE(TxID MOD 256);
        TxFrame[2] := 0;
        TxFrame[3] := 0;
        TxFrame[6] := DINT_TO_BYTE(UnitID);
        IF SendRead THEN
            PendingFunction := 3;
            TxFrameLength := 12;
            TxFrame[4] := 0;
            TxFrame[5] := 6;
            TxFrame[7] := 3;
            TxFrame[8] := 0;
            TxFrame[9] := 16;
            TxFrame[10] := 0;
            TxFrame[11] := 4;
        ELSE
            PendingFunction := 16;
            TxFrameLength := 19;
            TxFrame[4] := 0;
            TxFrame[5] := 13;
            TxFrame[7] := 16;
            TxFrame[8] := 0;
            TxFrame[9] := 0;
            TxFrame[10] := 0;
            TxFrame[11] := 3;
            TxFrame[12] := 6;
            HeartbeatBit := NOT HeartbeatBit;
            CmdWord := 0;
            IF RunSwitch AND (NOT EmergencyActive) THEN
                CmdWord := 1;
            END_IF;
            IF ResetPB THEN
                CmdWord := CmdWord + 2;
            END_IF;
            IF HeartbeatBit THEN
                CmdWord := CmdWord + 4;
            END_IF;
            SafeDose := DoseSetpoint;
            IF SafeDose < 100 THEN SafeDose := 100; END_IF;
            IF SafeDose > 5000 THEN SafeDose := 5000; END_IF;
            SafeBatch := BatchTarget;
            IF SafeBatch < 1 THEN SafeBatch := 1; END_IF;
            IF SafeBatch > 1000 THEN SafeBatch := 1000; END_IF;
            TxFrame[13] := DINT_TO_BYTE(CmdWord / 256);
            TxFrame[14] := DINT_TO_BYTE(CmdWord MOD 256);
            TxFrame[15] := DINT_TO_BYTE(SafeDose / 256);
            TxFrame[16] := DINT_TO_BYTE(SafeDose MOD 256);
            TxFrame[17] := DINT_TO_BYTE(SafeBatch / 256);
            TxFrame[18] := DINT_TO_BYTE(SafeBatch MOD 256);
        END_IF;
    END_IF;
    LinkLossAlarm := LinkState <> 2;
    SyncOKLight := (LinkState = 2) AND SyncComplete;
    CellRunLight := SyncOKLight AND PLCRunning AND (NOT EmergencyActive);
    PLCFaultLight := EmergencyActive OR PLCFault;
END_PROGRAM
