//! Runtime definitions for IEC operations missing from Python. Emit only the
//! definitions referenced by the program. The importer recognizes the exact
//! definitions, so a user's class with the same name is still a normal class.

pub(crate) const BLOCKS: &[(&str, &str)] = &[
    (
        "TON",
        "class TON:
    def __init__(self, scan_us):
        self.scan_us = scan_us
        self.PT = self.ET = 0
        self.IN = self.Q = False

    def __call__(self, IN=False, PT=None):
        self.IN = IN
        if PT is not None:
            self.PT = PT
        self.ET = min(self.ET + self.scan_us, max(0, self.PT)) if IN else 0
        self.Q = IN and self.ET >= self.PT
",
    ),
    (
        "TOF",
        "class TOF:
    def __init__(self, scan_us):
        self.scan_us = scan_us
        self.PT = self.ET = 0
        self.IN = self.Q = self._seen = False

    def __call__(self, IN=False, PT=None):
        self.IN = IN
        if PT is not None:
            self.PT = PT
        self._seen = self._seen or IN
        self.ET = min(self.ET + self.scan_us, max(0, self.PT)) if self._seen and not IN else 0
        self.Q = IN or (self._seen and self.ET < self.PT)
",
    ),
    (
        "TP",
        "class TP:
    def __init__(self, scan_us):
        self.scan_us = scan_us
        self.PT = self.ET = 0
        self.IN = self.Q = False

    def __call__(self, IN=False, PT=None):
        if PT is not None:
            self.PT = PT
        if self.Q:
            self.ET = min(self.ET + self.scan_us, self.PT)
            self.Q = self.ET < self.PT
        elif IN and not self.IN and self.PT > 0:
            self.Q = True
            self.ET = 0
        if not IN and not self.Q:
            self.ET = 0
        self.IN = IN
",
    ),
    (
        "CTU",
        "class CTU:
    def __init__(self):
        self.CU = self.Q = False
        self.PV = self.CV = 0

    def __call__(self, CU=False, R=False, PV=None):
        if PV is not None:
            self.PV = PV
        if R:
            self.CV = 0
        elif CU and not self.CU:
            self.CV = (self.CV + 1 + 0x80000000) % 0x100000000 - 0x80000000
        self.CU = CU
        self.Q = self.CV >= self.PV
",
    ),
    (
        "CTD",
        "class CTD:
    def __init__(self):
        self.CD = False
        self.Q = True
        self.PV = self.CV = 0

    def __call__(self, CD=False, LD=False, PV=None):
        if PV is not None:
            self.PV = PV
        if LD:
            self.CV = self.PV
        elif CD and not self.CD:
            self.CV = (self.CV - 1 + 0x80000000) % 0x100000000 - 0x80000000
        self.CD = CD
        self.Q = self.CV <= 0
",
    ),
    (
        "CTUD",
        "class CTUD:
    def __init__(self):
        self.CU = self.CD = False
        self.QU = self.QD = True
        self.PV = self.CV = 0

    def __call__(self, CU=False, CD=False, R=False, LD=False, PV=None):
        if PV is not None:
            self.PV = PV
        if R:
            self.CV = 0
        elif LD:
            self.CV = self.PV
        else:
            delta = int(CU and not self.CU) - int(CD and not self.CD)
            self.CV = (self.CV + delta + 0x80000000) % 0x100000000 - 0x80000000
        self.CU = CU
        self.CD = CD
        self.QU = self.CV >= self.PV
        self.QD = self.CV <= 0
",
    ),
    (
        "R_TRIG",
        "class R_TRIG:
    def __init__(self):
        self.CLK = self.Q = False

    def __call__(self, CLK=False):
        self.Q = CLK and not self.CLK
        self.CLK = CLK
",
    ),
    (
        "F_TRIG",
        "class F_TRIG:
    def __init__(self):
        self.CLK = self.Q = False

    def __call__(self, CLK=False):
        self.Q = self.CLK and not CLK
        self.CLK = CLK
",
    ),
    (
        "SR",
        "class SR:
    def __init__(self):
        self.Q1 = False

    def __call__(self, S1=False, R=False):
        self.Q1 = S1 or (not R and self.Q1)
",
    ),
    (
        "RS",
        "class RS:
    def __init__(self):
        self.Q1 = False

    def __call__(self, S=False, R1=False):
        self.Q1 = not R1 and (S or self.Q1)
",
    ),
];

pub(crate) const FUNCTIONS: &[(&str, &str)] = &[
    (
        "str_char_at",
        "def str_char_at(text, index):\n    return text[index] if 0 <= index < len(text) else \"\"\n",
    ),
    (
        "LIMIT",
        "def LIMIT(low, value, high):\n    return max(low, min(value, high))\n",
    ),
    (
        "DINT_TO_LREAL",
        "def DINT_TO_LREAL(value):\n    return float(value)\n",
    ),
    (
        "LREAL_TO_REAL",
        "def LREAL_TO_REAL(value):\n    return float(value)\n",
    ),
    (
        "DINT_TO_BYTE",
        "def DINT_TO_BYTE(value):\n    return value & 255\n",
    ),
    (
        "UINT_TO_BYTE",
        "def UINT_TO_BYTE(value):\n    return value & 255\n",
    ),
    (
        "WORD_TO_BYTE",
        "def WORD_TO_BYTE(value):\n    return value & 255\n",
    ),
    (
        "DINT_TO_UINT",
        "def DINT_TO_UINT(value):\n    return value & 65535\n",
    ),
    (
        "WORD_TO_UINT",
        "def WORD_TO_UINT(value):\n    return value & 65535\n",
    ),
    (
        "UINT_TO_WORD",
        "def UINT_TO_WORD(value):\n    return value & 65535\n",
    ),
    (
        "BYTE_TO_WORD",
        "def BYTE_TO_WORD(value):\n    return value & 255\n",
    ),
    (
        "BYTE_TO_UINT",
        "def BYTE_TO_UINT(value):\n    return value & 255\n",
    ),
    (
        "BYTE_TO_DINT",
        "def BYTE_TO_DINT(value):\n    return value & 255\n",
    ),
    (
        "UINT_TO_DINT",
        "def UINT_TO_DINT(value):\n    return value & 65535\n",
    ),
];
