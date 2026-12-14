(* Isolated OOP inheritance + SUPER^./THIS^. + VAR_IN_OUT boundary probe for ST-020. *)
FUNCTION_BLOCK HydraulicSensorBase
    VAR_INPUT
        RawMin : DINT := 0;
        RawMax : DINT := 1000;
        LowTh : DINT := 100;
        HighTh : DINT := 900;
    END_VAR
    VAR_OUTPUT
        AvgRaw : DINT := 0;
        Count : DINT := 0;
        LowAlarm : BOOL := FALSE;
        HighAlarm : BOOL := FALSE;
        Fault : BOOL := FALSE;
    END_VAR
    VAR
        Buf : ARRAY[0..3] OF DINT;
        Head : DINT := 0;
        Sum : DINT := 0;
    END_VAR

    METHOD PUBLIC Reset : DINT
        VAR_TEMP
            Idx : DINT;
        END_VAR
        FOR Idx := 0 TO 3 BY 1 DO
            THIS^.Buf[Idx] := 0;
        END_FOR;
        THIS^.Head := 0;
        THIS^.Sum := 0;
        THIS^.AvgRaw := 0;
        THIS^.Count := 0;
        THIS^.LowAlarm := FALSE;
        THIS^.HighAlarm := FALSE;
        THIS^.Fault := FALSE;
        Reset := 0;
    END_METHOD

    METHOD PUBLIC PushSample : DINT
        VAR_INPUT
            Sample : DINT;
        END_VAR
        IF (Sample < THIS^.RawMin) OR (Sample > THIS^.RawMax) THEN
            THIS^.Fault := TRUE;
            PushSample := THIS^.AvgRaw;
            RETURN;
        END_IF;
        THIS^.Fault := FALSE;
        IF THIS^.Count < 4 THEN
            THIS^.Sum := THIS^.Sum + Sample;
            THIS^.Count := THIS^.Count + 1;
        ELSE
            THIS^.Sum := THIS^.Sum - THIS^.Buf[THIS^.Head] + Sample;
        END_IF;
        THIS^.Buf[THIS^.Head] := Sample;
        THIS^.Head := (THIS^.Head + 1) MOD 4;
        THIS^.AvgRaw := THIS^.Sum / THIS^.Count;
        THIS^.LowAlarm := THIS^.AvgRaw <= THIS^.LowTh;
        THIS^.HighAlarm := THIS^.AvgRaw >= THIS^.HighTh;
        PushSample := THIS^.AvgRaw;
    END_METHOD
END_FUNCTION_BLOCK

FUNCTION_BLOCK ScaledHydraulicChannel EXTENDS HydraulicSensorBase
    VAR_INPUT
        ScaleNum : DINT := 1;
        ScaleDen : DINT := 10;
    END_VAR
    VAR_OUTPUT
        ScaledEng : DINT := 0;
    END_VAR

    METHOD PUBLIC Reset : DINT
        SUPER^.Reset();
        THIS^.ScaledEng := 0;
        Reset := 0;
    END_METHOD

    METHOD PUBLIC SampleScaled : DINT
        VAR_INPUT
            Sample : DINT;
        END_VAR
        VAR_TEMP
            RawAvg : DINT;
        END_VAR
        RawAvg := SUPER^.PushSample(Sample);
        IF THIS^.ScaleDen <> 0 THEN
            THIS^.ScaledEng := (RawAvg * THIS^.ScaleNum) / THIS^.ScaleDen;
        ELSE
            THIS^.ScaledEng := 0;
        END_IF;
        SampleScaled := THIS^.ScaledEng;
    END_METHOD
END_FUNCTION_BLOCK

FUNCTION TouchChannelRef : BOOL
    VAR_IN_OUT
        Node : ScaledHydraulicChannel;
    END_VAR
    Node.SampleScaled(420);
    TouchChannelRef := Node.Fault;
END_FUNCTION

PROGRAM OB_MAIN
    VAR
        OilTemp : ScaledHydraulicChannel;
        HadFault : BOOL := FALSE;
    END_VAR
    HadFault := TouchChannelRef(OilTemp);
END_PROGRAM
