# Pure MCU-agnostic ultrasonic servo-scanning robot car controller (MPY-024).
# Exercises echo-timeout handling, integer distance conversion, 16-bit PWM duty
# scaling for H-bridge motors and 50 Hz servo, and non-blocking navigation timing.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

# Ultrasonic HC-SR04 parameters (round-trip ~58 us/cm, max valid range 400 cm)
US_TRIG_PRE_US = 2
US_TRIG_PULSE_US = 10
US_ECHO_TIMEOUT_US = 25_000
US_US_PER_CM = 58
MAX_DISTANCE_CM = 400
DIST_INVALID_CM = 0xFFFF
MIN_PING_MS = 65

# Servo PWM parameters (50 Hz: 20,000 us period, 500..2500 us for 0..180 deg)
SERVO_FREQ_HZ = 50
SERVO_PERIOD_US = 20_000
SERVO_MIN_US = 500
SERVO_MAX_US = 2500
SERVO_ANGLE_CENTER = 90
SERVO_ANGLE_LEFT = 150
SERVO_ANGLE_RIGHT = 30

# H-bridge PWM parameters (16-bit duty_u16 scale 0..65535)
MOTOR_PWM_FREQ_HZ = 1000
PWM_MAX_U16 = 65535
SPEED_STOP_PCT = 0
SPEED_CAUTIOUS_PCT = 35
SPEED_REVERSE_PCT = 50
SPEED_TURN_PCT = 60
SPEED_CRUISE_PCT = 75

# Navigation thresholds and phase durations (ms)
OBSTACLE_DIST_CM = 25
CLEAR_DIST_CM = 30
MAX_MISSED_READS = 3
SERVO_SETTLE_MS = 250
REVERSE_DURATION_MS = 300
TURN_DURATION_MS = 400

# Drive modes
DRIVE_STOP = 0
DRIVE_FORWARD = 1
DRIVE_REVERSE = 2
DRIVE_TURN_LEFT = 3
DRIVE_TURN_RIGHT = 4

# Navigation states
NAV_CRUISE = 0
NAV_SCAN_LEFT = 1
NAV_SCAN_RIGHT = 2
NAV_DECIDE = 3
NAV_REVERSE = 4
NAV_TURNING = 5


def ticks_diff_30(end: int, start: int) -> int:
    """Compute modular difference in MicroPython's 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def echo_us_to_cm(pulse_us: int) -> int:
    """Convert raw time_pulse_us() reading into integer cm, or DIST_INVALID_CM on timeout."""
    if (pulse_us <= 0) or (pulse_us > (MAX_DISTANCE_CM * US_US_PER_CM)):
        return DIST_INVALID_CM
    return pulse_us // US_US_PER_CM


def scale_pct_to_u16(pct: int) -> int:
    """Scale speed percentage [0..100] to 16-bit PWM duty_u16 [0..65535]."""
    if pct <= 0:
        return 0
    clamped = 100 if pct > 100 else pct
    return (clamped * PWM_MAX_U16 + 50) // 100


def angle_to_servo_us(angle_deg: int) -> int:
    """Map servo angle [0..180] deg linearly to pulse width [500..2500] us."""
    if angle_deg <= 0:
        clamped = 0
    elif angle_deg >= 180:
        clamped = 180
    else:
        clamped = angle_deg
    return SERVO_MIN_US + ((clamped * (SERVO_MAX_US - SERVO_MIN_US)) // 180)


def servo_us_to_duty_u16(pulse_us: int) -> int:
    """Convert servo pulse width in microseconds (at 50 Hz) to duty_u16."""
    if pulse_us <= SERVO_MIN_US:
        clamped = SERVO_MIN_US
    elif pulse_us >= SERVO_MAX_US:
        clamped = SERVO_MAX_US
    else:
        clamped = pulse_us
    return (clamped * PWM_MAX_U16 + (SERVO_PERIOD_US // 2)) // SERVO_PERIOD_US


def hbridge_pins_for_mode(mode: int) -> tuple:
    """Return H-bridge pin levels (l_in1, l_in2, r_in3, r_in4) for a drive mode."""
    if mode == DRIVE_FORWARD:
        return (1, 0, 1, 0)
    if mode == DRIVE_REVERSE:
        return (0, 1, 0, 1)
    if mode == DRIVE_TURN_LEFT:
        return (0, 1, 1, 0)
    if mode == DRIVE_TURN_RIGHT:
        return (1, 0, 0, 1)
    return (0, 0, 0, 0)


class UltrasonicRobotCar:
    def __init__(self, now_ms: int = 0) -> None:
        self.nav_state = NAV_CRUISE
        self.drive_mode = DRIVE_STOP
        self.servo_angle = SERVO_ANGLE_CENTER
        self.left_duty = 0
        self.right_duty = 0
        self.dist_center_cm = DIST_INVALID_CM
        self.dist_left_cm = DIST_INVALID_CM
        self.dist_right_cm = DIST_INVALID_CM
        self.missed_reads = 0
        self.state_enter_ms = now_ms
        self.last_ping_ms = (now_ms - MIN_PING_MS) & TICKS_MAX

    def _set_drive(self, mode: int, speed_pct: int) -> None:
        duty = 0 if mode == DRIVE_STOP else scale_pct_to_u16(speed_pct)
        self.drive_mode = mode
        self.left_duty = duty
        self.right_duty = duty

    def _enter_state(self, next_state: int, now_ms: int) -> None:
        self.nav_state = next_state
        self.state_enter_ms = now_ms

    def _start_scan(self, now_ms: int) -> None:
        self._set_drive(DRIVE_STOP, SPEED_STOP_PCT)
        self.servo_angle = SERVO_ANGLE_LEFT
        self._enter_state(NAV_SCAN_LEFT, now_ms)

    def _center_stop(self, now_ms: int) -> None:
        self._set_drive(DRIVE_STOP, SPEED_STOP_PCT)
        self.servo_angle = SERVO_ANGLE_CENTER
        self.missed_reads = 0
        self._enter_state(NAV_CRUISE, now_ms)

    def step(self, now_ms: int, measure_echo_us, ticks_diff_fn=ticks_diff_30) -> tuple:
        """Advance one non-blocking navigation step and return actuator targets."""
        elapsed_ms = ticks_diff_fn(now_ms, self.state_enter_ms)
        if elapsed_ms < 0:
            elapsed_ms = 0
        ping_elapsed_ms = ticks_diff_fn(now_ms, self.last_ping_ms)
        if ping_elapsed_ms < 0:
            ping_elapsed_ms = 0

        settled = elapsed_ms >= SERVO_SETTLE_MS
        can_ping = ping_elapsed_ms >= MIN_PING_MS
        pinged = False

        if self.nav_state == NAV_CRUISE:
            if settled and can_ping:
                self.last_ping_ms = now_ms
                pinged = True
                dist = echo_us_to_cm(measure_echo_us())
                self.dist_center_cm = dist
                if dist == DIST_INVALID_CM:
                    self.missed_reads += 1
                    if self.missed_reads >= MAX_MISSED_READS:
                        self._start_scan(now_ms)
                    elif self.drive_mode == DRIVE_FORWARD:
                        self._set_drive(DRIVE_FORWARD, SPEED_CAUTIOUS_PCT)
                    else:
                        self._set_drive(DRIVE_STOP, SPEED_STOP_PCT)
                elif dist < OBSTACLE_DIST_CM:
                    self.missed_reads = 0
                    self._start_scan(now_ms)
                else:
                    self.missed_reads = 0
                    self._set_drive(DRIVE_FORWARD, SPEED_CRUISE_PCT)

        elif self.nav_state == NAV_SCAN_LEFT:
            if settled and can_ping:
                self.last_ping_ms = now_ms
                pinged = True
                self.dist_left_cm = echo_us_to_cm(measure_echo_us())
                self.servo_angle = SERVO_ANGLE_RIGHT
                self._enter_state(NAV_SCAN_RIGHT, now_ms)

        elif self.nav_state == NAV_SCAN_RIGHT:
            if settled and can_ping:
                self.last_ping_ms = now_ms
                pinged = True
                self.dist_right_cm = echo_us_to_cm(measure_echo_us())
                self._enter_state(NAV_DECIDE, now_ms)

        elif self.nav_state == NAV_DECIDE:
            left_lost = self.dist_left_cm == DIST_INVALID_CM
            right_lost = self.dist_right_cm == DIST_INVALID_CM
            if left_lost and right_lost:
                # Stop safely when no side produces a valid echo.
                self._center_stop(now_ms)
            else:
                left = 0 if left_lost else self.dist_left_cm
                right = 0 if right_lost else self.dist_right_cm
                self.servo_angle = SERVO_ANGLE_CENTER
                if (left < CLEAR_DIST_CM) and (right < CLEAR_DIST_CM):
                    self._set_drive(DRIVE_REVERSE, SPEED_REVERSE_PCT)
                    self._enter_state(NAV_REVERSE, now_ms)
                else:
                    turn_mode = DRIVE_TURN_LEFT if (left >= right) else DRIVE_TURN_RIGHT
                    self._set_drive(turn_mode, SPEED_TURN_PCT)
                    self._enter_state(NAV_TURNING, now_ms)

        elif self.nav_state == NAV_REVERSE:
            if elapsed_ms >= REVERSE_DURATION_MS:
                self._center_stop(now_ms)

        elif self.nav_state == NAV_TURNING:
            if elapsed_ms >= TURN_DURATION_MS:
                self._center_stop(now_ms)

        return (
            self.nav_state,
            self.drive_mode,
            self.servo_angle,
            self.left_duty,
            self.right_duty,
            pinged,
        )
