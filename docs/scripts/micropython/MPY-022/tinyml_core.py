# Pure quantized 2-layer TinyML inference engine for MPY-022 (MCU-agnostic, MicroPython 1.29.0).
# Uses immutable tuple static tables, pure signed integer arithmetic (zero float, zero /),
# symmetric Round-Half-Away-From-Zero rescaling, and bit-exact parity with CPP-022.

INPUT_SIZE = 8
HIDDEN_SIZE = 6
OUTPUT_SIZE = 4

SCALE_SHIFT_1 = 7
SCALE_SHIFT_2 = 7

CLASS_NORMAL = 0
CLASS_ANOMALY_1 = 1
CLASS_ANOMALY_2 = 2
CLASS_NOISE = 3

CLASS_NAMES = ("NORMAL", "ANOMALY_1", "ANOMALY_2", "NOISE")

# Immutable int8 / int32 weight & bias tables matching CPP-022 bit-for-bit
W1: tuple = (
    (60, 50, 40, 30, -20, -20, -20, -20),
    (-10, -10, 10, 10, 80, 70, -15, -15),
    (-10, -10, -10, -10, 10, 10, 85, 80),
    (-30, -30, -25, -25, -25, -25, -25, -25),
    (20, 20, 50, 40, 40, 30, -30, -30),
    (-25, -25, -20, -10, 30, 40, 60, 60),
)
B1: tuple = (0, 0, 0, 6400, 0, 0)

W2: tuple = (
    (90, -50, -60, -20, 45, -45),
    (-35, 95, -40, -30, 30, 25),
    (-45, -35, 100, -30, -25, 55),
    (-40, -40, -40, 110, -20, -30),
)
B2: tuple = (0, 0, 0, 0)

# Immutable Golden Vectors: (input_x8, expected_logits4, expected_class, expected_alert)
GV_NORMAL: tuple = (
    (90, 80, 70, 60, 5, 5, 0, 0),
    (101, -10, -53, -46),
    CLASS_NORMAL,
    False,
)
GV_ANOMALY_1: tuple = (
    (40, 35, 30, 25, 100, 95, 15, 10),
    (-31, 99, -15, -68),
    CLASS_ANOMALY_1,
    True,
)
GV_ANOMALY_2: tuple = (
    (35, 30, 20, 15, 30, 35, 110, 105),
    (-99, -12, 127, -67),
    CLASS_ANOMALY_2,
    True,
)
GV_NOISE: tuple = (
    (4, -3, 2, -2, 3, -4, 2, -1),
    (-8, -12, -11, 42),
    CLASS_NOISE,
    False,
)

GOLDEN_VECTORS: tuple = (GV_NORMAL, GV_ANOMALY_1, GV_ANOMALY_2, GV_NOISE)


def requantize_round(acc: int, shift: int) -> int:
    """Rescale a signed accumulator, rounding ties away from zero."""
    half = 1 << (shift - 1)
    div = 1 << shift
    if acc >= 0:
        return (acc + half) // div
    return -((-acc + half) // div)


def clamp_relu_i8(val: int) -> int:
    """Apply ReLU and clip the result to [0, 127]."""
    if val <= 0:
        return 0
    if val >= 127:
        return 127
    return val


def clamp_i8(val: int) -> int:
    """Clip the result to the signed 8-bit range [-128, 127]."""
    if val <= -128:
        return -128
    if val >= 127:
        return 127
    return val


def is_anomaly_class(cls: int) -> bool:
    return cls in (CLASS_ANOMALY_1, CLASS_ANOMALY_2)


def classify(logits: tuple) -> int:
    """Return the index of the largest value, keeping the lowest index on ties."""
    if len(logits) != OUTPUT_SIZE:
        raise ValueError("logits must have length 4")
    best_idx = 0
    best_val = logits[0]
    for idx in range(1, OUTPUT_SIZE):
        if logits[idx] > best_val:
            best_val = logits[idx]
            best_idx = idx
    return best_idx


class InferenceResult:
    def __init__(self, logits: tuple, predicted: int) -> None:
        self.logits = logits
        self.predicted = predicted
        self.label = CLASS_NAMES[predicted]
        self.alert_active = is_anomaly_class(predicted)

    def to_status_dict(self) -> dict:
        """Return the fields used by the MPY-021 /status endpoint."""
        return {
            "acoustic_class": self.predicted,
            "acoustic_label": self.label,
            "logits": list(self.logits),
            "alert_active": self.alert_active,
        }


def run_inference(x: tuple) -> InferenceResult:
    """Run 8-to-6-to-4 inference with integer arithmetic and hidden-layer ReLU."""
    if len(x) != INPUT_SIZE:
        raise ValueError("feature vector must have length 8")

    hidden_list = [0] * HIDDEN_SIZE
    for j in range(HIDDEN_SIZE):
        acc = B1[j]
        w_row = W1[j]
        for i in range(INPUT_SIZE):
            acc += w_row[i] * x[i]
        hidden_list[j] = clamp_relu_i8(requantize_round(acc, SCALE_SHIFT_1))

    out_list = [0] * OUTPUT_SIZE
    for k in range(OUTPUT_SIZE):
        acc = B2[k]
        w_row = W2[k]
        for j in range(HIDDEN_SIZE):
            acc += w_row[j] * hidden_list[j]
        out_list[k] = clamp_i8(requantize_round(acc, SCALE_SHIFT_2))

    logits = tuple(out_list)
    predicted = classify(logits)
    return InferenceResult(logits, predicted)
