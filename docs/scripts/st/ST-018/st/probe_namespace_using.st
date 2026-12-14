(* Isolated namespace and selective import portability probe. *)
NAMESPACE CellProtocol
    FUNCTION ProbeTransaction : DINT
        VAR_INPUT Current : DINT; END_VAR
        IF Current >= 65535 THEN
            ProbeTransaction := 1;
        ELSE
            ProbeTransaction := Current + 1;
        END_IF;
    END_FUNCTION
END_NAMESPACE
USING CellProtocol;
PROGRAM ProbeNamespaceUsing
    VAR Result : DINT; END_VAR
    Result := ProbeTransaction(65535);
END_PROGRAM
