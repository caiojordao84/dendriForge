(* Signed integer inference inputs, retained state, and exact static tables. *)
VAR_GLOBAL CONSTANT
    SCALE_SHIFT_1 : DINT := 7;
    SCALE_SHIFT_2 : DINT := 7;
END_VAR
VAR_GLOBAL
    Feature0 : DINT := 0;
    Feature1 : DINT := 0;
    Feature2 : DINT := 0;
    Feature3 : DINT := 0;
    Feature4 : DINT := 0;
    Feature5 : DINT := 0;
    Feature6 : DINT := 0;
    Feature7 : DINT := 0;
    RoundProbeInput : DINT := 0;
    ProbeLogit0 : DINT := 0;
    ProbeLogit1 : DINT := 0;
    ProbeLogit2 : DINT := 0;
    ProbeLogit3 : DINT := 0;
    InferenceEnable : BOOL := TRUE;
    Logit0 : DINT := 0;
    Logit1 : DINT := 0;
    Logit2 : DINT := 0;
    Logit3 : DINT := 0;
    PredClass : DINT := 0;
    ClassBit0 : BOOL := FALSE;
    ClassBit1 : BOOL := FALSE;
    AlertLed : BOOL := FALSE;
    InferenceCount : DINT := 0;
    RoundProbeResult : DINT := 0;
    ProbeClass : DINT := 0;
    W1 : ARRAY[0..47] OF DINT;
    B1 : ARRAY[0..5] OF DINT;
    W2 : ARRAY[0..23] OF DINT;
    B2 : ARRAY[0..3] OF DINT;
    FeatureVec : ARRAY[0..7] OF DINT;
    Hidden : ARRAY[0..5] OF DINT;
    Logits : ARRAY[0..3] OF DINT;
    TablesReady : BOOL := FALSE;
END_VAR

(* Round signed accumulators to nearest with half ties away from zero. *)
FUNCTION RequantizeRound : DINT
    VAR_INPUT
        Acc : DINT;
        Shift : DINT;
    END_VAR
    VAR_TEMP
        Half : DINT;
        Divisor : DINT;
        I : DINT;
    END_VAR
    Half := 1;
    FOR I := 1 TO Shift - 1 BY 1 DO Half := Half * 2; END_FOR;
    Divisor := Half * 2;
    IF Acc >= 0 THEN RequantizeRound := (Acc + Half) / Divisor; RETURN; END_IF;
    RequantizeRound := -(((-Acc) + Half) / Divisor); RETURN;
END_FUNCTION
FUNCTION Classify4 : DINT
    VAR_INPUT
        Y0 : DINT;
        Y1 : DINT;
        Y2 : DINT;
        Y3 : DINT;
    END_VAR
    VAR_TEMP
        Best : DINT;
        Idx : DINT;
    END_VAR
    Best := Y0; Idx := 0;
    IF Y1 > Best THEN Best := Y1; Idx := 1; END_IF;
    IF Y2 > Best THEN Best := Y2; Idx := 2; END_IF;
    IF Y3 > Best THEN Idx := 3; END_IF;
    Classify4 := Idx; RETURN;
END_FUNCTION
FUNCTION NextCount : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    NextCount := Val + 1; RETURN;
END_FUNCTION
FUNCTION CopyDint : DINT
    VAR_INPUT
        Val : DINT;
    END_VAR
    CopyDint := Val; RETURN;
END_FUNCTION
(* Compute the exact 8 to 6 ReLU to 4 quantized network. *)
FUNCTION ComputeNetwork : DINT
    VAR_TEMP
        J : DINT;
        I : DINT;
        K : DINT;
        Acc : DINT;
        Q : DINT;
    END_VAR
    IF NOT TablesReady THEN
        W1[0] := 60;
        W1[1] := 50;
        W1[2] := 40;
        W1[3] := 30;
        W1[4] := -20;
        W1[5] := -20;
        W1[6] := -20;
        W1[7] := -20;
        W1[8] := -10;
        W1[9] := -10;
        W1[10] := 10;
        W1[11] := 10;
        W1[12] := 80;
        W1[13] := 70;
        W1[14] := -15;
        W1[15] := -15;
        W1[16] := -10;
        W1[17] := -10;
        W1[18] := -10;
        W1[19] := -10;
        W1[20] := 10;
        W1[21] := 10;
        W1[22] := 85;
        W1[23] := 80;
        W1[24] := -30;
        W1[25] := -30;
        W1[26] := -25;
        W1[27] := -25;
        W1[28] := -25;
        W1[29] := -25;
        W1[30] := -25;
        W1[31] := -25;
        W1[32] := 20;
        W1[33] := 20;
        W1[34] := 50;
        W1[35] := 40;
        W1[36] := 40;
        W1[37] := 30;
        W1[38] := -30;
        W1[39] := -30;
        W1[40] := -25;
        W1[41] := -25;
        W1[42] := -20;
        W1[43] := -10;
        W1[44] := 30;
        W1[45] := 40;
        W1[46] := 60;
        W1[47] := 60;
        B1[0] := 0;
        B1[1] := 0;
        B1[2] := 0;
        B1[3] := 6400;
        B1[4] := 0;
        B1[5] := 0;
        W2[0] := 90;
        W2[1] := -50;
        W2[2] := -60;
        W2[3] := -20;
        W2[4] := 45;
        W2[5] := -45;
        W2[6] := -35;
        W2[7] := 95;
        W2[8] := -40;
        W2[9] := -30;
        W2[10] := 30;
        W2[11] := 25;
        W2[12] := -45;
        W2[13] := -35;
        W2[14] := 100;
        W2[15] := -30;
        W2[16] := -25;
        W2[17] := 55;
        W2[18] := -40;
        W2[19] := -40;
        W2[20] := -40;
        W2[21] := 110;
        W2[22] := -20;
        W2[23] := -30;
        B2[0] := 0;
        B2[1] := 0;
        B2[2] := 0;
        B2[3] := 0;
        TablesReady := TRUE;
    END_IF;
    FeatureVec[0] := Feature0;
    FeatureVec[1] := Feature1;
    FeatureVec[2] := Feature2;
    FeatureVec[3] := Feature3;
    FeatureVec[4] := Feature4;
    FeatureVec[5] := Feature5;
    FeatureVec[6] := Feature6;
    FeatureVec[7] := Feature7;
    FOR J := 0 TO 5 BY 1 DO
        Acc := B1[J];
        FOR I := 0 TO 7 BY 1 DO
            Acc := Acc + W1[J * 8 + I] * FeatureVec[I];
        END_FOR;
        Q := RequantizeRound(Acc, SCALE_SHIFT_1);
        IF Q < 0 THEN Q := 0; END_IF;
        IF Q > 127 THEN Q := 127; END_IF;
        Hidden[J] := Q;
    END_FOR;
    FOR K := 0 TO 3 BY 1 DO
        Acc := B2[K];
        FOR J := 0 TO 5 BY 1 DO
            Acc := Acc + W2[K * 6 + J] * Hidden[J];
        END_FOR;
        Q := RequantizeRound(Acc, SCALE_SHIFT_2);
        IF Q < -128 THEN Q := -128; END_IF;
        IF Q > 127 THEN Q := 127; END_IF;
        Logits[K] := Q;
    END_FOR;
    Logit0 := Logits[0]; Logit1 := Logits[1];
    Logit2 := Logits[2]; Logit3 := Logits[3];
    ComputeNetwork := Classify4(Logit0, Logit1, Logit2, Logit3); RETURN;
END_FUNCTION
FUNCTION StepInference : DINT
    IF InferenceEnable THEN
        PredClass := ComputeNetwork();
        InferenceCount := NextCount(InferenceCount);
    END_IF;
    ClassBit0 := (PredClass MOD 2) = 1;
    ClassBit1 := PredClass >= 2;
    AlertLed := (PredClass = 1) OR (PredClass = 2);
    RoundProbeResult := RequantizeRound(RoundProbeInput, SCALE_SHIFT_1);
    ProbeClass := Classify4(ProbeLogit0, ProbeLogit1, ProbeLogit2, ProbeLogit3);
    StepInference := PredClass; RETURN;
END_FUNCTION

PROGRAM OB_MAIN
    VAR_TEMP Dummy : DINT; END_VAR
    Dummy := StepInference();
END_PROGRAM
