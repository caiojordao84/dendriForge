"""Small stdlib-only builders for editable PLCopen and draw.io ST bank diagrams."""

import xml.etree.ElementTree as ET

NS = "http://www.plcopen.org/xml/tc6_0201"
ET.register_namespace("", NS)
ET.register_namespace("xhtml", "http://www.w3.org/1999/xhtml")


def _p(tag):
    return f"{{{NS}}}{tag}"


def _sub(parent, tag, **attrs):
    return ET.SubElement(parent, _p(tag), {key: str(value) for key, value in attrs.items()})


def _ref(parent, source, port=None):
    connection = _sub(parent, "connection", refLocalId=source)
    if port:
        connection.set("formalParameter", port)
    return connection


class FbdBuilder:
    """Build a PLCopen 2.01 project with column based, non-overlapping nodes."""

    def __init__(self, name="OB_MAIN", title="ST bank FBD"):
        self.root = ET.Element(_p("project"))
        _sub(self.root, "fileHeader", companyName="dendriForge", productName=title,
             productVersion="1", creationDateTime="2026-12-13T00:00:00Z")
        header = _sub(self.root, "contentHeader", name=title, language="en")
        coord = _sub(header, "coordinateInfo")
        for view in ("fbd", "ld", "sfc"):
            _sub(_sub(coord, view), "scaling", x=10, y=10)
        types = _sub(self.root, "types")
        _sub(types, "dataTypes")
        self.pous = _sub(types, "pous")
        self.pou = _sub(self.pous, "pou", name=name, pouType="program")
        self.local_vars = _sub(_sub(self.pou, "interface"), "localVars")
        self.fbd = _sub(_sub(self.pou, "body"), "FBD")
        _sub(_sub(self.root, "instances"), "configurations")
        self.next_id = 1
        self.columns = {}

    def _node(self, kind, column, width, height, **attrs):
        key = str(self.next_id)
        self.next_id += 1
        row = self.columns.get(column, 0)
        self.columns[column] = row + 1
        node = _sub(self.fbd, kind, localId=key, width=width, height=height,
                    executionOrderId=key, **attrs)
        _sub(node, "position", x=30 + column * 220, y=40 + row * 100)
        return key, node

    def variable(self, name, typ="BOOL", initial="FALSE"):
        var = _sub(self.local_vars, "variable", name=name)
        _sub(_sub(var, "type"), typ)
        _sub(_sub(var, "initialValue"), "simpleValue", value=initial)
        return self

    def source(self, expression):
        key, node = self._node("inVariable", 0, 130, 24)
        _sub(_sub(node, "connectionPointOut"), "relPosition", x=130, y=12)
        _sub(node, "expression").text = expression
        return key

    def block(self, kind, inputs, outputs=("OUT",), instance=None, column=1):
        attrs = {"typeName": kind}
        if instance:
            attrs["instanceName"] = instance
        key, node = self._node("block", column, 140, max(50, 25 * max(len(inputs), len(outputs))), **attrs)
        in_vars = _sub(node, "inputVariables")
        for i, (name, ref) in enumerate(inputs.items()):
            port = _sub(in_vars, "variable", formalParameter=name)
            point = _sub(port, "connectionPointIn")
            _sub(point, "relPosition", x=0, y=20 + i * 22)
            _ref(point, *(ref if isinstance(ref, tuple) else (ref, None)))
        _sub(node, "inOutVariables")
        out_vars = _sub(node, "outputVariables")
        for i, name in enumerate(outputs):
            point = _sub(_sub(out_vars, "variable", formalParameter=name), "connectionPointOut")
            _sub(point, "relPosition", x=140, y=20 + i * 22)
        return key

    def sink(self, name, source, port=None, column=2):
        key, node = self._node("outVariable", column, 130, 24)
        point = _sub(node, "connectionPointIn")
        _sub(point, "relPosition", x=0, y=12)
        _ref(point, source, port)
        _sub(node, "expression").text = name
        return key

    def function(self, name, return_type, inputs, body, local_vars=None, constants=None):
        pou = _sub(self.pous, "pou", name=name, pouType="function")
        interface = _sub(pou, "interface")
        _sub(_sub(interface, "returnType"), return_type)
        section = _sub(interface, "inputVars")
        for variable, typ in inputs.items():
            _sub(_sub(_sub(section, "variable", name=variable), "type"), typ)
        if local_vars:
            local_sec = _sub(interface, "localVars")
            for variable, (typ, initial) in local_vars.items():
                var_el = _sub(local_sec, "variable", name=variable)
                _sub(_sub(var_el, "type"), typ)
                if initial is not None:
                    _sub(_sub(var_el, "initialValue"), "simpleValue", value=initial)
        if constants:
            const_sec = _sub(interface, "localVars", constant="true")
            for variable, (typ, initial) in constants.items():
                var_el = _sub(const_sec, "variable", name=variable)
                _sub(_sub(var_el, "type"), typ)
                _sub(_sub(var_el, "initialValue"), "simpleValue", value=initial)
        ET.SubElement(_sub(_sub(pou, "body"), "ST"),
                      "{http://www.w3.org/1999/xhtml}p").text = body
        return self

    def write(self, path):
        ET.ElementTree(self.root).write(path, encoding="utf-8", xml_declaration=True)
        return path


class DrawioBuilder:
    """Build uncompressed draw.io CFC or GRAFCET diagrams."""

    def __init__(self, name="ST bank", diagram_id="st-bank"):
        self.root = ET.Element("mxfile", host="app.diagrams.net")
        diagram = ET.SubElement(self.root, "diagram", id=diagram_id, name=name)
        model = ET.SubElement(diagram, "mxGraphModel", grid="1", gridSize="10", page="1")
        self.graph = ET.SubElement(model, "root")
        ET.SubElement(self.graph, "mxCell", id="0")
        ET.SubElement(self.graph, "mxCell", id="1", parent="0")
        self.next_id = 1
        self.order = 1
        self.columns = {}

    def _object(self, kind, label="", column=0, **attrs):
        key = f"n{self.next_id}"
        self.next_id += 1
        node = ET.SubElement(self.graph, "object", id=key, label=label, kind=kind,
                             **{k: str(v) for k, v in attrs.items() if v is not None})
        row = self.columns.get(column, 0)
        self.columns[column] = row + 1
        cell = ET.SubElement(node, "mxCell", vertex="1", parent="1",
                             style="whiteSpace=wrap;html=0;rounded=0;")
        ET.SubElement(cell, "mxGeometry", {"as": "geometry", "x": str(30 + column * 220),
                                            "y": str(40 + row * 90), "width": "140", "height": "50"})
        return key

    def _edge(self, kind, source, target, **attrs):
        key = f"e{self.next_id}"
        self.next_id += 1
        node = ET.SubElement(self.graph, "object", id=key, label="", kind=kind,
                             **{k: str(v) for k, v in attrs.items() if v is not None})
        cell = ET.SubElement(node, "mxCell", edge="1", parent="1", source=source,
                             target=target, style="endArrow=none;dashed=1;" if kind == "feedback" else "endArrow=none;")
        ET.SubElement(cell, "mxGeometry", {"as": "geometry", "relative": "1"})
        return key

    def source(self, variable, initial="0"):
        return self._object("source", variable, 0, variable=variable, initial=initial)

    def block(self, operator, instance=None, outputs=None):
        order = self.order
        self.order += 1
        return self._object("block", operator, 1, operator=operator, order=order,
                            instance=instance, outputs=",".join(outputs) if outputs else None)

    def sink(self, variable):
        order = self.order
        self.order += 1
        return self._object("sink", variable, 2, variable=variable, order=order)

    def wire(self, source, target, port="IN", out_port=None):
        return self._edge("wire", source, target, port=port, outPort=out_port)

    def feedback(self, sink, source):
        return self._edge("feedback", sink, source)

    def step(self, name, initial=False, on_entry="", on_scan="", on_exit=""):
        key = self._object("step", name, 0, initial="1" if initial else "0")
        if on_entry or on_scan or on_exit:
            action = self._object("action", f"{name} action", 1, onEntry=on_entry,
                                  onScan=on_scan, onExit=on_exit)
            self._edge("actionLink", key, action)
        return key

    def transition(self, receptivity, sources, targets):
        key = self._object("transition", receptivity, 0, receptivity=receptivity)
        for source in sources:
            self._edge("sequence", source, key)
        for target in targets:
            self._edge("sequence", key, target)
        return key

    def write(self, path):
        ET.ElementTree(self.root).write(path, encoding="utf-8", xml_declaration=True)
        return path
