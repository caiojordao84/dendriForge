FUNCTION LimitPosition : DINT
    VAR_INPUT
        Candidate : DINT;
    END_VAR
    VAR CONSTANT
        Lower : DINT := DINT#-10_000;
        Upper : DINT := DINT#10_000;
    END_VAR
    IF Candidate < Lower THEN
        LimitPosition := Lower;
    ELSIF Candidate > Upper THEN
        LimitPosition := Upper;
    ELSE
        LimitPosition := Candidate;
    END_IF;
END_FUNCTION

FUNCTION StepPosition : DINT
    VAR_INPUT
        Current : DINT;
        Reverse : BOOL;
    END_VAR
    VAR CONSTANT
        CountStep : INT := INT#2#1;
    END_VAR
    IF Reverse THEN
        StepPosition := LimitPosition(Current - INT_TO_DINT(CountStep));
    ELSE
        StepPosition := LimitPosition(Current + INT_TO_DINT(CountStep));
    END_IF;
END_FUNCTION

FUNCTION StepStatus : UINT
    VAR_INPUT
        Current : DINT;
        Reverse : BOOL;
        Rebase : BOOL;
    END_VAR
    VAR CONSTANT
        Lower : DINT := DINT#-10_000;
        Upper : DINT := DINT#10_000;
        UpperFlag : UINT := UINT#2#001;
        LowerFlag : UINT := UINT#2#010;
        DirectionOne : WORD := WORD#2#1;
    END_VAR
    (* Saturation flags describe the attempted step, rather than the position alone. *)
    StepStatus := UINT#0;
    IF NOT Rebase THEN
        IF Reverse THEN
            IF Current = Lower THEN
                StepStatus := LowerFlag;
            END_IF;
        ELSE
            StepStatus := WORD_TO_UINT(SHL(DirectionOne, UINT#2));
            IF Current = Upper THEN
                StepStatus := StepStatus + UpperFlag;
            END_IF;
        END_IF;
    END_IF;
END_FUNCTION

FUNCTION FrameOctet : BYTE
    VAR_INPUT
        SamplePosition : DINT;
        SampleStatus : UINT;
        Slot : INT;
    END_VAR
    VAR
        Raw : UINT;
        HighByte : BYTE;
        LowByte : BYTE;
        FlagByte : BYTE;
    END_VAR
    VAR CONSTANT
        Sync0 : BYTE := BYTE#16#AA;
        Sync1 : BYTE := BYTE#16#55;
        OctetSpan : UINT := UINT#8#400;
        StatusSpan : UINT := UINT#8#10;
    END_VAR
    (* Normalize a signed position to its unsigned two's-complement representation. *)
    Raw := DINT_TO_UINT((SamplePosition + DINT#65_536) MOD DINT#65_536);
    HighByte := WORD_TO_BYTE(SHR(UINT_TO_WORD(Raw), UINT#8));
    LowByte := UINT_TO_BYTE(Raw MOD OctetSpan);
    FlagByte := UINT_TO_BYTE(SampleStatus MOD StatusSpan);

    CASE Slot OF
        INT#0: FrameOctet := Sync0;
        INT#1: FrameOctet := Sync1;
        INT#2: FrameOctet := HighByte;
        INT#3: FrameOctet := LowByte;
        INT#4: FrameOctet := FlagByte;
        INT#5: FrameOctet := BIT_XOR(BIT_XOR(BIT_XOR(BIT_XOR(Sync0, Sync1), HighByte), LowByte), FlagByte);
    ELSE
        FrameOctet := BYTE#16#00;
    END_CASE;
END_FUNCTION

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
    // Arm only after sampling A low. A preset wins over an edge on the same scan.
    Rising := ChannelA AND Armed AND NOT LoadPosition;
    IF LoadPosition THEN
        Status := StepStatus(Position, ChannelB, TRUE);
        Position := LimitPosition(Preset);
    ELSIF Rising THEN
        Status := StepStatus(Position, ChannelB, FALSE);
        Position := StepPosition(Position, ChannelB);
    END_IF;
    Armed := NOT ChannelA;

    // Publish the post-update sample in wire order and hold it between requests.
    FrameReady := Publish;
    IF FrameReady THEN
        Tx0 := FrameOctet(Position, Status, INT#0);
        Tx1 := FrameOctet(Position, Status, INT#1);
        Tx2 := FrameOctet(Position, Status, INT#2);
        Tx3 := FrameOctet(Position, Status, INT#3);
        Tx4 := FrameOctet(Position, Status, INT#4);
        Tx5 := FrameOctet(Position, Status, INT#5);
    END_IF;
END_PROGRAM
