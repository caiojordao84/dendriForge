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
