USING std.iec.string;

FUNCTION Utf8Bytes : DINT
VAR_INPUT S : STRING[255]; END_VAR
VAR_TEMP I : DINT; CodePoint : DINT; Total : DINT; END_VAR
    Total := 0;
    FOR I := 0 TO STR_LEN(S) - 1 DO
        CodePoint := STR_ORD(STR_CHAR_AT(S, I));
        IF CodePoint < 128 THEN Total := Total + 1;
        ELSIF CodePoint < 2048 THEN Total := Total + 2;
        ELSIF CodePoint < 65536 THEN Total := Total + 3;
        ELSE Total := Total + 4;
        END_IF;
    END_FOR;
    Utf8Bytes := Total;
END_FUNCTION

FUNCTION RawLabel : STRING[255]
VAR_INPUT Text : STRING[32]; Channel : DINT; END_VAR
    RawLabel := STR_CONCAT(STR_CONCAT('CH', INT_TO_STR_PAD(Channel, 2)), STR_CONCAT(':', Text));
END_FUNCTION

FUNCTION FitLabel : STRING[32]
VAR_INPUT Text : STRING[32]; Channel : DINT; Alignment : DINT; END_VAR
VAR_TEMP Raw : STRING[255]; Ch : STRING[4]; Fitted : STRING[32]; I : DINT; N : DINT; Width : DINT; Pad : DINT; END_VAR
    Raw := RawLabel(Text, Channel);
    Fitted := '';
    Width := 0;
    N := STR_LEN(Raw);
    FOR I := 0 TO N - 1 DO
        Ch := STR_CHAR_AT(Raw, I);
        IF Width + Utf8Bytes(Ch) > 16 THEN EXIT; END_IF;
        Fitted := STR_CONCAT(Fitted, Ch);
        Width := Width + Utf8Bytes(Ch);
    END_FOR;
    Pad := 0;
    IF Alignment = 1 THEN Pad := (16 - Width) / 2;
    ELSIF Alignment = 2 THEN Pad := 16 - Width;
    END_IF;
    FOR I := 1 TO Pad DO Fitted := STR_CONCAT(' ', Fitted); END_FOR;
    FitLabel := Fitted;
END_FUNCTION

FUNCTION IsTruncated : BOOL
VAR_INPUT Text : STRING[32]; Channel : DINT; END_VAR
    IsTruncated := Utf8Bytes(RawLabel(Text, Channel)) > 16;
END_FUNCTION

FUNCTION PackFrame : STRING[32]
VAR_INPUT Enabled : BOOL; Destination : DINT; Alignment : DINT; Text : STRING[32]; Channel : DINT; END_VAR
VAR_TEMP Header : STRING[2]; END_VAR
    PackFrame := '';
    IF Enabled THEN
        Header := 'O:';
        IF Destination = 1 THEN Header := 'P:'; END_IF;
        PackFrame := STR_CONCAT(STR_CONCAT(Header, FitLabel(Text, Channel, Alignment)), '$R$N');
    END_IF;
END_FUNCTION

FUNCTION NormDest : DINT
VAR_INPUT Enabled : BOOL; Destination : DINT; END_VAR
    NormDest := 0;
    IF Enabled AND (Destination = 1) THEN NormDest := 1; END_IF;
END_FUNCTION

FUNCTION TruncOnSend : BOOL
VAR_INPUT Enabled : BOOL; Text : STRING[32]; Channel : DINT; END_VAR
    TruncOnSend := Enabled AND IsTruncated(Text, Channel);
END_FUNCTION

FUNCTION HeaderByte : BYTE
VAR_INPUT Enabled : BOOL; Destination : DINT; END_VAR
    HeaderByte := BYTE#16#00;
    IF Enabled THEN
        HeaderByte := BYTE#16#4F;
        IF Destination = 1 THEN HeaderByte := BYTE#16#50; END_IF;
    END_IF;
END_FUNCTION

FUNCTION TailByte : BYTE
VAR_INPUT Enabled : BOOL; END_VAR
    TailByte := BYTE#16#00;
    IF Enabled THEN TailByte := BYTE#16#0A; END_IF;
END_FUNCTION

VAR_GLOBAL
    Send : BOOL := FALSE;
    Dest : DINT := DINT#0;
    Align : DINT := DINT#0;
    LabelText : STRING[32] := '';
    ChannelVal : DINT := DINT#0;
    Sent : BOOL := FALSE;
    OutDest : DINT := DINT#0;
    Truncated : BOOL := FALSE;
    Payload : STRING[32] := '';
    ByteLen : DINT := DINT#0;
    FirstByte : BYTE := BYTE#16#00;
    LastByte : BYTE := BYTE#16#00;
END_VAR

PROGRAM OB_MAIN
VAR_TEMP Frame : STRING[32]; END_VAR
    Frame := PackFrame(Enabled := Send, Destination := Dest, Alignment := Align, Text := LabelText, Channel := ChannelVal);
    Sent := Send;
    OutDest := NormDest(Send, Dest);
    Truncated := TruncOnSend(Send, LabelText, ChannelVal);
    Payload := Frame;
    ByteLen := Utf8Bytes(Frame);
    FirstByte := HeaderByte(Send, Dest);
    LastByte := TailByte(Send);
END_PROGRAM
