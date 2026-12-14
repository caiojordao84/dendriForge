(* HTTP/1.1 telemetry server declarations, parsers, and route handlers for ST-021. *)
USING std.iec.string;

VAR_GLOBAL
    NowMs : DINT := 0;
    TempTenths : DINT := 245;
    PressTenths : DINT := 32;
    ExtFault : BOOL := FALSE;
    RxChunkValid : BOOL := FALSE;
    RxChunk : STRING[128] := '';

    PumpEnabled : BOOL := FALSE;
    PumpOutput : BOOL := FALSE;
    SetpointTenths : DINT := 250;
    SafetyLockout : BOOL := FALSE;
    RequestCount : DINT := 0;
    ResponseReady : BOOL := FALSE;
    HttpStatus : DINT := 0;
    BodyLen : DINT := 0;
    HttpErrorLight : BOOL := FALSE;
    ResponseHead : STRING[160] := '';
    ResponseBody : STRING[255] := '';

    TcpRxBuf : STRING[255] := '';
    RxOverflow : BOOL := FALSE;
END_VAR

(* Copy a typed DINT value for Ladder state updates. *)
FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val;
END_FUNCTION

(* Compare two strings byte-by-byte without fixed-capacity padding mismatch. *)
FUNCTION StrEquals : BOOL
    VAR_INPUT
        A : STRING[255];
        B : STRING[255];
    END_VAR
    VAR_TEMP
        LenA : DINT;
        Idx : DINT;
    END_VAR
    LenA := STR_LEN(A);
    IF LenA <> STR_LEN(B) THEN
        StrEquals := FALSE;
        RETURN;
    END_IF;
    FOR Idx := 0 TO LenA - 1 BY 1 DO
        IF STR_ORD(STR_CHAR_AT(A, Idx)) <> STR_ORD(STR_CHAR_AT(B, Idx)) THEN
            StrEquals := FALSE;
            RETURN;
        END_IF;
    END_FOR;
    StrEquals := TRUE;
END_FUNCTION

(* Check if an ASCII code point is a decimal digit. *)
FUNCTION IsDigitOrd : BOOL
    VAR_INPUT
        Code : DINT;
    END_VAR
    IsDigitOrd := (Code >= 48) AND (Code <= 57);
END_FUNCTION

(* Check if an ASCII code point is horizontal whitespace or CR/LF. *)
FUNCTION IsSpaceOrd : BOOL
    VAR_INPUT
        Code : DINT;
    END_VAR
    IsSpaceOrd := (Code = 32) OR (Code = 9) OR (Code = 13) OR (Code = 10);
END_FUNCTION

(* Return tolower ASCII code for uppercase letters. *)
FUNCTION ToLowerOrd : DINT
    VAR_INPUT
        Code : DINT;
    END_VAR
    IF (Code >= 65) AND (Code <= 90) THEN
        ToLowerOrd := Code + 32;
    ELSE
        ToLowerOrd := Code;
    END_IF;
END_FUNCTION

(* Extract substring [StartIdx .. StartIdx + Count) bounded to string length. *)
FUNCTION SubStr : STRING[255]
    VAR_INPUT
        S : STRING[255];
        StartIdx : DINT;
        Count : DINT;
    END_VAR
    VAR_TEMP
        Total : DINT;
        EndIdx : DINT;
        Idx : DINT;
        Acc : STRING[255];
    END_VAR
    Total := STR_LEN(S);
    IF (StartIdx < 0) OR (Count <= 0) OR (StartIdx >= Total) THEN
        SubStr := '';
        RETURN;
    END_IF;
    EndIdx := StartIdx + Count;
    IF EndIdx > Total THEN
        EndIdx := Total;
    END_IF;
    Acc := '';
    FOR Idx := StartIdx TO EndIdx - 1 BY 1 DO
        Acc := STR_CONCAT(Acc, STR_CHAR_AT(S, Idx));
    END_FOR;
    SubStr := Acc;
END_FUNCTION

(* Trim leading and trailing ASCII whitespace and CR/LF characters. *)
FUNCTION TrimAscii : STRING[255]
    VAR_INPUT
        S : STRING[255];
    END_VAR
    VAR_TEMP
        Total : DINT;
        LeftIdx : DINT;
        RightIdx : DINT;
    END_VAR
    Total := STR_LEN(S);
    LeftIdx := 0;
    WHILE (LeftIdx < Total) AND IsSpaceOrd(STR_ORD(STR_CHAR_AT(S, LeftIdx))) DO
        LeftIdx := LeftIdx + 1;
    END_WHILE;
    RightIdx := Total - 1;
    WHILE (RightIdx >= LeftIdx) AND IsSpaceOrd(STR_ORD(STR_CHAR_AT(S, RightIdx))) DO
        RightIdx := RightIdx - 1;
    END_WHILE;
    IF RightIdx < LeftIdx THEN
        TrimAscii := '';
        RETURN;
    END_IF;
    TrimAscii := SubStr(S, LeftIdx, RightIdx - LeftIdx + 1);
END_FUNCTION

(* Find first CRLF sequence starting at FromIdx, or -1 if absent. *)
FUNCTION FindCrLf : DINT
    VAR_INPUT
        S : STRING[255];
        FromIdx : DINT;
    END_VAR
    VAR_TEMP
        Total : DINT;
        Idx : DINT;
        StartPos : DINT;
    END_VAR
    Total := STR_LEN(S);
    StartPos := FromIdx;
    IF StartPos < 0 THEN
        StartPos := 0;
    END_IF;
    IF Total < 2 THEN
        FindCrLf := -1;
        RETURN;
    END_IF;
    FOR Idx := StartPos TO Total - 2 BY 1 DO
        IF (STR_ORD(STR_CHAR_AT(S, Idx)) = 13) AND (STR_ORD(STR_CHAR_AT(S, Idx + 1)) = 10) THEN
            FindCrLf := Idx;
            RETURN;
        END_IF;
    END_FOR;
    FindCrLf := -1;
END_FUNCTION

(* Find header terminator CRLFCRLF starting at 0, or -1 if headers are incomplete. *)
FUNCTION FindHdrEnd : DINT
    VAR_INPUT
        S : STRING[255];
    END_VAR
    VAR_TEMP
        Total : DINT;
        Idx : DINT;
    END_VAR
    Total := STR_LEN(S);
    IF Total < 4 THEN
        FindHdrEnd := -1;
        RETURN;
    END_IF;
    FOR Idx := 0 TO Total - 4 BY 1 DO
        IF (STR_ORD(STR_CHAR_AT(S, Idx)) = 13)
            AND (STR_ORD(STR_CHAR_AT(S, Idx + 1)) = 10)
            AND (STR_ORD(STR_CHAR_AT(S, Idx + 2)) = 13)
            AND (STR_ORD(STR_CHAR_AT(S, Idx + 3)) = 10) THEN
            FindHdrEnd := Idx;
            RETURN;
        END_IF;
    END_FOR;
    FindHdrEnd := -1;
END_FUNCTION

(* Find single ASCII character code starting at FromIdx, or -1 if absent. *)
FUNCTION FindCharCode : DINT
    VAR_INPUT
        S : STRING[255];
        Code : DINT;
        FromIdx : DINT;
    END_VAR
    VAR_TEMP
        Total : DINT;
        Idx : DINT;
        StartPos : DINT;
    END_VAR
    Total := STR_LEN(S);
    StartPos := FromIdx;
    IF StartPos < 0 THEN
        StartPos := 0;
    END_IF;
    FOR Idx := StartPos TO Total - 1 BY 1 DO
        IF STR_ORD(STR_CHAR_AT(S, Idx)) = Code THEN
            FindCharCode := Idx;
            RETURN;
        END_IF;
    END_FOR;
    FindCharCode := -1;
END_FUNCTION

(* Format signed DINT as decimal ASCII string. *)
FUNCTION DintToAscii : STRING[32]
    VAR_INPUT
        Val : DINT;
    END_VAR
    VAR_TEMP
        Work : DINT;
        Neg : BOOL;
        Digit : DINT;
        Acc : STRING[32];
    END_VAR
    IF Val = 0 THEN
        DintToAscii := '0';
        RETURN;
    END_IF;
    Neg := Val < 0;
    Work := Val;
    IF Neg THEN
        Work := -Work;
    END_IF;
    Acc := '';
    WHILE Work > 0 DO
        Digit := Work MOD 10;
        Acc := STR_CONCAT(STR_CHAR_AT('0123456789', Digit), Acc);
        Work := Work / 10;
    END_WHILE;
    IF Neg THEN
        Acc := STR_CONCAT('-', Acc);
    END_IF;
    DintToAscii := Acc;
END_FUNCTION

(* Format tenths integer as fixed-point string with one decimal digit, e.g. 245 -> '24.5'. *)
FUNCTION FormatTenths : STRING[32]
    VAR_INPUT
        Val : DINT;
    END_VAR
    VAR_TEMP
        Work : DINT;
        Whole : DINT;
        Frac : DINT;
        OutStr : STRING[32];
    END_VAR
    OutStr := '';
    Work := Val;
    IF Work < 0 THEN
        OutStr := '-';
        Work := -Work;
    END_IF;
    Whole := Work / 10;
    Frac := Work MOD 10;
    OutStr := STR_CONCAT(OutStr, DintToAscii(Whole));
    OutStr := STR_CONCAT(OutStr, '.');
    OutStr := STR_CONCAT(OutStr, DintToAscii(Frac));
    FormatTenths := OutStr;
END_FUNCTION

(* Format BOOL as lowercase JSON literal. *)
FUNCTION BoolToJson : STRING[8]
    VAR_INPUT
        Val : BOOL;
    END_VAR
    IF Val THEN
        BoolToJson := 'true';
    ELSE
        BoolToJson := 'false';
    END_IF;
END_FUNCTION

(* Parse non-negative ASCII decimal integer, returning -1 on invalid input. *)
FUNCTION ParseDecInt : DINT
    VAR_INPUT
        S : STRING[64];
    END_VAR
    VAR_TEMP
        Trimmed : STRING[64];
        Total : DINT;
        Idx : DINT;
        Code : DINT;
        Acc : DINT;
    END_VAR
    Trimmed := TrimAscii(S);
    Total := STR_LEN(Trimmed);
    IF (Total <= 0) OR (Total > 6) THEN
        ParseDecInt := -1;
        RETURN;
    END_IF;
    Acc := 0;
    FOR Idx := 0 TO Total - 1 BY 1 DO
        Code := STR_ORD(STR_CHAR_AT(Trimmed, Idx));
        IF NOT IsDigitOrd(Code) THEN
            ParseDecInt := -1;
            RETURN;
        END_IF;
        Acc := (Acc * 10) + (Code - 48);
    END_FOR;
    ParseDecInt := Acc;
END_FUNCTION

(* Parse positive decimal or single-decimal setpoint into tenths, or -1 if malformed. *)
FUNCTION ParseTenths : DINT
    VAR_INPUT
        S : STRING[64];
    END_VAR
    VAR_TEMP
        Trimmed : STRING[64];
        Total : DINT;
        Idx : DINT;
        Code : DINT;
        DotSeen : BOOL;
        FracCount : DINT;
        IntCount : DINT;
        Acc : DINT;
    END_VAR
    Trimmed := TrimAscii(S);
    Total := STR_LEN(Trimmed);
    IF (Total <= 0) OR (Total > 8) THEN
        ParseTenths := -1;
        RETURN;
    END_IF;
    DotSeen := FALSE;
    FracCount := 0;
    IntCount := 0;
    Acc := 0;
    FOR Idx := 0 TO Total - 1 BY 1 DO
        Code := STR_ORD(STR_CHAR_AT(Trimmed, Idx));
        IF Code = 46 THEN
            IF DotSeen OR (IntCount = 0) THEN
                ParseTenths := -1;
                RETURN;
            END_IF;
            DotSeen := TRUE;
        ELSIF IsDigitOrd(Code) THEN
            IF NOT DotSeen THEN
                IntCount := IntCount + 1;
                Acc := (Acc * 10) + (Code - 48);
            ELSE
                FracCount := FracCount + 1;
                IF FracCount > 1 THEN
                    ParseTenths := -1;
                    RETURN;
                END_IF;
                Acc := (Acc * 10) + (Code - 48);
            END_IF;
        ELSE
            ParseTenths := -1;
            RETURN;
        END_IF;
    END_FOR;
    IF DotSeen AND (FracCount = 0) THEN
        ParseTenths := -1;
        RETURN;
    END_IF;
    IF NOT DotSeen THEN
        Acc := Acc * 10;
    END_IF;
    ParseTenths := Acc;
END_FUNCTION

(* Case-insensitive prefix check for 'content-length:' header line. *)
FUNCTION IsContentLenHeader : BOOL
    VAR_INPUT
        Line : STRING[128];
    END_VAR
    VAR_TEMP
        Target : STRING[16];
        Idx : DINT;
    END_VAR
    IF STR_LEN(Line) < 15 THEN
        IsContentLenHeader := FALSE;
        RETURN;
    END_IF;
    Target := 'content-length:';
    FOR Idx := 0 TO 14 BY 1 DO
        IF ToLowerOrd(STR_ORD(STR_CHAR_AT(Line, Idx))) <> STR_ORD(STR_CHAR_AT(Target, Idx)) THEN
            IsContentLenHeader := FALSE;
            RETURN;
        END_IF;
    END_FOR;
    IsContentLenHeader := TRUE;
END_FUNCTION

(* Scan header section for Content-Length (-1 = absent, -2 = invalid). *)
FUNCTION ExtractContentLength : DINT
    VAR_INPUT
        HdrBlock : STRING[255];
        FirstLineEnd : DINT;
    END_VAR
    VAR_TEMP
        Cursor : DINT;
        NextCr : DINT;
        HdrLen : DINT;
        Line : STRING[128];
        Parsed : DINT;
        LineEnd : DINT;
    END_VAR
    HdrLen := STR_LEN(HdrBlock);
    Cursor := FirstLineEnd + 2;
    WHILE Cursor < HdrLen DO
        NextCr := FindCrLf(HdrBlock, Cursor);
        IF NextCr < 0 THEN
            LineEnd := HdrLen;
        ELSE
            LineEnd := NextCr;
        END_IF;
        Line := SubStr(HdrBlock, Cursor, LineEnd - Cursor);
        IF IsContentLenHeader(Line) THEN
            Parsed := ParseDecInt(SubStr(Line, 15, STR_LEN(Line) - 15));
            IF Parsed < 0 THEN
                ExtractContentLength := -2;
                RETURN;
            END_IF;
            ExtractContentLength := Parsed;
            RETURN;
        END_IF;
        Cursor := LineEnd + 2;
    END_WHILE;
    ExtractContentLength := -1;
END_FUNCTION

(* Map HTTP status code to standard reason phrase. *)
FUNCTION StatusReason : STRING[32]
    VAR_INPUT
        Code : DINT;
    END_VAR
    CASE Code OF
        200: StatusReason := '200 OK';
        400: StatusReason := '400 Bad Request';
        404: StatusReason := '404 Not Found';
        405: StatusReason := '405 Method Not Allowed';
        409: StatusReason := '409 Conflict';
    ELSE
        StatusReason := '500 Internal Error';
    END_CASE;
END_FUNCTION

(* Populate ResponseStatus, ResponseBody, BodyLen, and exact HTTP/1.1 ResponseHead. *)
FUNCTION EmitHttpResponse : DINT
    VAR_INPUT
        Code : DINT;
        Body : STRING[255];
        AllowHdr : STRING[16];
    END_VAR
    VAR_TEMP
        Head : STRING[160];
        LenVal : DINT;
    END_VAR
    LenVal := STR_LEN(Body);
    HttpStatus := Code;
    ResponseBody := Body;
    BodyLen := LenVal;
    ResponseReady := TRUE;
    Head := STR_CONCAT('HTTP/1.1 ', StatusReason(Code));
    Head := STR_CONCAT(Head, '$R$NContent-Type: application/json$R$NContent-Length: ');
    Head := STR_CONCAT(Head, DintToAscii(LenVal));
    Head := STR_CONCAT(Head, '$R$NCache-Control: no-store$R$N');
    IF STR_LEN(AllowHdr) > 0 THEN
        Head := STR_CONCAT(Head, 'Allow: ');
        Head := STR_CONCAT(Head, AllowHdr);
        Head := STR_CONCAT(Head, '$R$N');
    END_IF;
    Head := STR_CONCAT(Head, '$R$N');
    ResponseHead := Head;
    EmitHttpResponse := Code;
END_FUNCTION

(* Build GET /api/telemetry JSON payload. *)
FUNCTION BuildTelemetryJson : STRING[255]
    VAR_INPUT
        UptimeMs : DINT;
    END_VAR
    VAR_TEMP
        Json : STRING[255];
    END_VAR
    Json := '{"temperature_c":';
    Json := STR_CONCAT(Json, FormatTenths(TempTenths));
    Json := STR_CONCAT(Json, ',"pressure_bar":');
    Json := STR_CONCAT(Json, FormatTenths(PressTenths));
    Json := STR_CONCAT(Json, ',"setpoint_c":');
    Json := STR_CONCAT(Json, FormatTenths(SetpointTenths));
    Json := STR_CONCAT(Json, ',"pump_enabled":');
    Json := STR_CONCAT(Json, BoolToJson(PumpEnabled));
    Json := STR_CONCAT(Json, ',"safety_lockout":');
    Json := STR_CONCAT(Json, BoolToJson(SafetyLockout));
    Json := STR_CONCAT(Json, ',"uptime_ms":');
    Json := STR_CONCAT(Json, DintToAscii(UptimeMs));
    Json := STR_CONCAT(Json, ',"request_count":');
    Json := STR_CONCAT(Json, DintToAscii(RequestCount));
    Json := STR_CONCAT(Json, '}');
    BuildTelemetryJson := Json;
END_FUNCTION

(* Clear transient HTTP outputs on idle/buffering scans. *)
FUNCTION ClearResponseOutputs : DINT
    ResponseReady := FALSE;
    HttpStatus := 0;
    BodyLen := 0;
    ResponseHead := '';
    ResponseBody := '';
    ClearResponseOutputs := 0;
END_FUNCTION

(* Append an incoming TCP chunk into the persistent HTTP receive buffer. *)
FUNCTION AppendTcpChunk : DINT
    VAR_INPUT
        Chunk : STRING[128];
    END_VAR
    IF (STR_LEN(TcpRxBuf) + STR_LEN(Chunk)) > 255 THEN
        RxOverflow := TRUE;
    ELSE
        TcpRxBuf := STR_CONCAT(TcpRxBuf, Chunk);
    END_IF;
    AppendTcpChunk := STR_LEN(TcpRxBuf);
END_FUNCTION

(* Return current buffered TCP payload length. *)
FUNCTION GetTcpBufLen : DINT
    GetTcpBufLen := STR_LEN(TcpRxBuf);
END_FUNCTION

(* Parse and dispatch one complete HTTP/1.1 request if buffered, returning 0 while buffering. *)
FUNCTION ProcessHttpBuffer : DINT
    VAR_INPUT
        CurMs : DINT;
    END_VAR
    VAR_TEMP
        HdrEnd : DINT;
        LineEnd : DINT;
        ReqLine : STRING[128];
        Sp1 : DINT;
        Sp2 : DINT;
        Sp3 : DINT;
        HttpMethod : STRING[16];
        Path : STRING[64];
        Version : STRING[16];
        ContentLen : DINT;
        BodyStart : DINT;
        AvailBody : DINT;
        Body : STRING[128];
        ParsedSp : DINT;
        JsonBody : STRING[255];
        Dummy : DINT;
    END_VAR
    IF RxOverflow THEN
        TcpRxBuf := '';
        RxOverflow := FALSE;
        RequestCount := RequestCount + 1;
        ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"bad_request"}', '');
        RETURN;
    END_IF;

    HdrEnd := FindHdrEnd(TcpRxBuf);
    IF HdrEnd < 0 THEN
        Dummy := ClearResponseOutputs();
        ProcessHttpBuffer := 0;
        RETURN;
    END_IF;

    LineEnd := FindCrLf(TcpRxBuf, 0);
    IF (LineEnd < 0) OR (LineEnd > HdrEnd) THEN
        LineEnd := HdrEnd;
    END_IF;
    ReqLine := SubStr(TcpRxBuf, 0, LineEnd);
    Sp1 := FindCharCode(ReqLine, 32, 0);
    Sp2 := -1;
    IF Sp1 >= 0 THEN
        Sp2 := FindCharCode(ReqLine, 32, Sp1 + 1);
    END_IF;
    Sp3 := -1;
    IF Sp2 >= 0 THEN
        Sp3 := FindCharCode(ReqLine, 32, Sp2 + 1);
    END_IF;

    IF (Sp1 <= 0) OR (Sp2 <= Sp1 + 1) OR (Sp3 >= 0) THEN
        TcpRxBuf := '';
        RequestCount := RequestCount + 1;
        ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"bad_request"}', '');
        RETURN;
    END_IF;

    HttpMethod := SubStr(ReqLine, 0, Sp1);
    Path := SubStr(ReqLine, Sp1 + 1, Sp2 - Sp1 - 1);
    Version := SubStr(ReqLine, Sp2 + 1, STR_LEN(ReqLine) - Sp2 - 1);
    IF (NOT StrEquals(Version, 'HTTP/1.1')) AND (NOT StrEquals(Version, 'HTTP/1.0')) THEN
        TcpRxBuf := '';
        RequestCount := RequestCount + 1;
        ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"bad_request"}', '');
        RETURN;
    END_IF;

    ContentLen := ExtractContentLength(SubStr(TcpRxBuf, 0, HdrEnd), LineEnd);
    IF ContentLen = -2 THEN
        TcpRxBuf := '';
        RequestCount := RequestCount + 1;
        ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"bad_request"}', '');
        RETURN;
    END_IF;
    IF ContentLen < 0 THEN
        ContentLen := 0;
    END_IF;

    BodyStart := HdrEnd + 4;
    AvailBody := STR_LEN(TcpRxBuf) - BodyStart;
    IF AvailBody < ContentLen THEN
        Dummy := ClearResponseOutputs();
        ProcessHttpBuffer := 0;
        RETURN;
    END_IF;

    Body := TrimAscii(SubStr(TcpRxBuf, BodyStart, ContentLen));
    TcpRxBuf := SubStr(TcpRxBuf, BodyStart + ContentLen, STR_LEN(TcpRxBuf) - (BodyStart + ContentLen));
    RequestCount := RequestCount + 1;

    IF StrEquals(Path, '/api/telemetry') THEN
        IF NOT StrEquals(HttpMethod, 'GET') THEN
            ProcessHttpBuffer := EmitHttpResponse(405, '{"error":"method_not_allowed"}', 'GET');
            RETURN;
        END_IF;
        JsonBody := BuildTelemetryJson(CurMs);
        ProcessHttpBuffer := EmitHttpResponse(200, JsonBody, '');
        RETURN;
    END_IF;

    IF StrEquals(Path, '/api/pump') THEN
        IF NOT StrEquals(HttpMethod, 'POST') THEN
            ProcessHttpBuffer := EmitHttpResponse(405, '{"error":"method_not_allowed"}', 'POST');
            RETURN;
        END_IF;
        IF StrEquals(Body, 'on') OR StrEquals(Body, 'state=on') THEN
            IF SafetyLockout THEN
                PumpEnabled := FALSE;
                ProcessHttpBuffer := EmitHttpResponse(409, '{"error":"safety_lockout"}', '');
                RETURN;
            END_IF;
            PumpEnabled := TRUE;
            ProcessHttpBuffer := EmitHttpResponse(200, '{"pump_enabled":true}', '');
            RETURN;
        ELSIF StrEquals(Body, 'off') OR StrEquals(Body, 'state=off') THEN
            PumpEnabled := FALSE;
            ProcessHttpBuffer := EmitHttpResponse(200, '{"pump_enabled":false}', '');
            RETURN;
        ELSE
            ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"invalid_pump_cmd"}', '');
            RETURN;
        END_IF;
    END_IF;

    IF StrEquals(Path, '/api/setpoint') THEN
        IF NOT StrEquals(HttpMethod, 'POST') THEN
            ProcessHttpBuffer := EmitHttpResponse(405, '{"error":"method_not_allowed"}', 'POST');
            RETURN;
        END_IF;
        ParsedSp := ParseTenths(Body);
        IF (ParsedSp < 150) OR (ParsedSp > 600) THEN
            ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"invalid_setpoint"}', '');
            RETURN;
        END_IF;
        SetpointTenths := ParsedSp;
        JsonBody := STR_CONCAT('{"setpoint_c":', STR_CONCAT(FormatTenths(SetpointTenths), '}'));
        ProcessHttpBuffer := EmitHttpResponse(200, JsonBody, '');
        RETURN;
    END_IF;

    IF StrEquals(Path, '/api/reset') THEN
        IF NOT StrEquals(HttpMethod, 'POST') THEN
            ProcessHttpBuffer := EmitHttpResponse(405, '{"error":"method_not_allowed"}', 'POST');
            RETURN;
        END_IF;
        IF STR_LEN(Body) > 0 THEN
            ProcessHttpBuffer := EmitHttpResponse(400, '{"error":"bad_request"}', '');
            RETURN;
        END_IF;
        IF (TempTenths >= 850) OR ExtFault THEN
            PumpEnabled := FALSE;
            ProcessHttpBuffer := EmitHttpResponse(409, '{"error":"fault_active"}', '');
            RETURN;
        END_IF;
        SafetyLockout := FALSE;
        PumpEnabled := FALSE;
        ProcessHttpBuffer := EmitHttpResponse(200, '{"safety_lockout":false,"pump_enabled":false}', '');
        RETURN;
    END_IF;

    ProcessHttpBuffer := EmitHttpResponse(404, '{"error":"not_found"}', '');
END_FUNCTION

(* Step one cyclic scan of the HTTP/1.1 telemetry server and safety interlocks. *)
FUNCTION StepHttpTelemetry : DINT
    VAR_INPUT
        CurMs : DINT;
        TempIn : DINT;
        PressIn : DINT;
        ExtFaultIn : BOOL;
        RxValidIn : BOOL;
        RxChunkIn : STRING[128];
    END_VAR
    VAR_TEMP
        Dummy : DINT;
    END_VAR
    TempTenths := TempIn;
    PressTenths := PressIn;
    ExtFault := ExtFaultIn;

    IF (TempTenths >= 850) OR ExtFault THEN
        SafetyLockout := TRUE;
    END_IF;
    IF SafetyLockout THEN
        PumpEnabled := FALSE;
    END_IF;

    IF RxValidIn THEN
        Dummy := AppendTcpChunk(RxChunkIn);
    END_IF;

    IF (GetTcpBufLen() > 0) OR RxOverflow THEN
        HttpStatus := ProcessHttpBuffer(CurMs);
    ELSE
        Dummy := ClearResponseOutputs();
        HttpStatus := 0;
    END_IF;

    PumpOutput := PumpEnabled AND NOT SafetyLockout;
    HttpErrorLight := ResponseReady AND (HttpStatus >= 400);
    StepHttpTelemetry := HttpStatus;
END_FUNCTION
(* Main cyclic program body for ST-021 HTTP/1.1 telemetry and pump control server. *)
PROGRAM OB_MAIN
    HttpStatus := StepHttpTelemetry(NowMs, TempTenths, PressTenths, ExtFault, RxChunkValid, RxChunk);
END_PROGRAM
