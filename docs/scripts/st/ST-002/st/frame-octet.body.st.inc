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
