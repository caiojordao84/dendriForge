    Frame := PackFrame(Enabled := Send, Destination := Dest, Alignment := Align, Text := LabelText, Channel := ChannelVal);
    Sent := Send;
    OutDest := NormDest(Send, Dest);
    Truncated := TruncOnSend(Send, LabelText, ChannelVal);
    Payload := Frame;
    ByteLen := Utf8Bytes(Frame);
    FirstByte := HeaderByte(Send, Dest);
    LastByte := TailByte(Send);
END_PROGRAM
