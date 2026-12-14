"""Board-independent two-point ADC calibration, PWM scaling, and reduced ratio math."""

BOARD_PICO = "PICO"
BOARD_ESP32 = "ESP32"

RANGE_OK = 0
RANGE_UNDER = 1
RANGE_OVER = 2

# Float literals covering leading-dot (.5), trailing-dot (1.), and e/E exponents.
V_REF = 3.3e0
V_CAL_MIN = .5
V_CAL_MAX = 3.0
NORM_MIN = 0.0
NORM_MAX = 1.

ADC_MAX_PICO = 6.5535E4
ADC_MAX_ESP32 = 4.095e3
PWM_MAX_REAL = 6.5535E4
PWM_MAX_INT = 65_535
PWM_FREQ_HZ = 2.5e3
SAMPLE_PERIOD_MS = 20


def reduce_ratio(num: int, den: int) -> tuple:
    """Return an irreducible fraction (num, den) using the Euclidean GCD."""
    if den <= 0:
        raise ValueError("Denominator must be positive")
    if num <= 0:
        return (0, 1)

    a = int(num)
    b = int(den)
    while b:
        a, b = b, a % b
    return (num // a, den // a)


class ExhaustCalibrator:
    def __init__(self, board_profile: str, now_ms: int = 0):
        if board_profile == BOARD_PICO:
            self._adc_max = ADC_MAX_PICO
        elif board_profile == BOARD_ESP32:
            self._adc_max = ADC_MAX_ESP32
        else:
            raise ValueError("Unsupported board profile")

        self._board = board_profile
        self._last_sample_ms = now_ms
        self._voltage_in = 0.0
        self._norm_value = NORM_MIN
        self._duty_u16 = 0
        self._range_state = RANGE_UNDER
        self._ratio_num = 0
        self._ratio_den = 1

    def evaluate(self, raw_adc: int) -> tuple:
        """Convert raw ADC counts to voltage, clamped norm [0..1], duty_u16, and ratio."""
        voltage_in = (raw_adc / self._adc_max) * V_REF
        norm_raw = (voltage_in - V_CAL_MIN) / (V_CAL_MAX - V_CAL_MIN)

        if voltage_in < V_CAL_MIN:
            norm_value = NORM_MIN
            range_state = RANGE_UNDER
        elif voltage_in > V_CAL_MAX:
            norm_value = NORM_MAX
            range_state = RANGE_OVER
        else:
            norm_value = norm_raw
            range_state = RANGE_OK

        duty_u16 = int((norm_value * PWM_MAX_REAL) + .5)
        if duty_u16 < 0:
            duty_u16 = 0
        elif duty_u16 > PWM_MAX_INT:
            duty_u16 = PWM_MAX_INT

        ratio_num, ratio_den = reduce_ratio(duty_u16, PWM_MAX_INT)

        self._voltage_in = voltage_in
        self._norm_value = norm_value
        self._duty_u16 = duty_u16
        self._range_state = range_state
        self._ratio_num = ratio_num
        self._ratio_den = ratio_den
        return self.get_state()

    def step(self, now_ms: int, raw_adc: int, ticks_diff):
        """Sample non-blockingly at SAMPLE_PERIOD_MS intervals."""
        if ticks_diff(now_ms, self._last_sample_ms) < SAMPLE_PERIOD_MS:
            return None
        self._last_sample_ms = now_ms
        return self.evaluate(raw_adc)

    def get_state(self) -> tuple:
        """Return (voltage_in, norm_value, duty_u16, range_state, ratio_num, ratio_den)."""
        return (
            self._voltage_in,
            self._norm_value,
            self._duty_u16,
            self._range_state,
            self._ratio_num,
            self._ratio_den,
        )
