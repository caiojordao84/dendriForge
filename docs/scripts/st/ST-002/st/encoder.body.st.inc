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
