#!/usr/bin/env python3
"""Host deterministic oracle for MPY-024 (Ultrasonic Robot Car with PWM & Servo)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-024"
CORE_SRC = CASE_DIR / "robot_car_core.py"
BOARD_SRC = CASE_DIR / "mpy-024-pico-ultrasonic-car.py"


def check_syntax_and_integer_arithmetic() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    # Verify integer conversion/scaling (zero true-division '/' or float literals in core)
    div_nodes = [n for n in ast.walk(core_tree) if isinstance(n, ast.Div)]
    float_consts = [
        n for n in ast.walk(core_tree) if isinstance(n, ast.Constant) and isinstance(n.value, float)
    ]
    assert not div_nodes, div_nodes
    assert not float_consts, float_consts
    assert "time_pulse_us(" in board_text and ".duty_u16(" in board_text


def check_pure_conversions() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import robot_car_core as rc
    finally:
        sys.path.pop(0)

    # Pulse width -> integer cm & invalid timeout handling
    assert rc.echo_us_to_cm(-2) == rc.DIST_INVALID_CM
    assert rc.echo_us_to_cm(-1) == rc.DIST_INVALID_CM
    assert rc.echo_us_to_cm(0) == rc.DIST_INVALID_CM
    assert rc.echo_us_to_cm(57) == 0
    assert rc.echo_us_to_cm(58) == 1
    assert rc.echo_us_to_cm(1160) == 20
    assert rc.echo_us_to_cm(23200) == 400
    assert rc.echo_us_to_cm(23201) == rc.DIST_INVALID_CM

    # PWM duty scaling & clamping
    assert rc.scale_pct_to_u16(-5) == 0
    assert rc.scale_pct_to_u16(0) == 0
    assert rc.scale_pct_to_u16(35) == 22937
    assert rc.scale_pct_to_u16(50) == 32768
    assert rc.scale_pct_to_u16(60) == 39321
    assert rc.scale_pct_to_u16(75) == 49151
    assert rc.scale_pct_to_u16(120) == 65535

    # Servo angle -> us -> duty_u16
    assert rc.angle_to_servo_us(0) == 500
    assert rc.angle_to_servo_us(30) == 833
    assert rc.angle_to_servo_us(90) == 1500
    assert rc.angle_to_servo_us(150) == 2166
    assert rc.angle_to_servo_us(180) == 2500
    assert rc.servo_us_to_duty_u16(1500) == 4915

    assert rc.hbridge_pins_for_mode(rc.DRIVE_FORWARD) == (1, 0, 1, 0)
    assert rc.hbridge_pins_for_mode(rc.DRIVE_REVERSE) == (0, 1, 0, 1)
    assert rc.hbridge_pins_for_mode(rc.DRIVE_TURN_LEFT) == (0, 1, 1, 0)
    assert rc.hbridge_pins_for_mode(rc.DRIVE_TURN_RIGHT) == (1, 0, 0, 1)
    assert rc.hbridge_pins_for_mode(rc.DRIVE_STOP) == (0, 0, 0, 0)


def assert_no_hbridge_shoot_through(sim: SimEnvironment, mod) -> None:
    """Replay every GPIO write event to confirm H-bridge legs never conduct together."""
    levels = {mod.PIN_L_IN1: 0, mod.PIN_L_IN2: 0, mod.PIN_R_IN3: 0, mod.PIN_R_IN4: 0}
    for idx, (t_ms, pid, lvl) in enumerate(sim.pin_events):
        if pid in levels:
            levels[pid] = lvl
            assert not (levels[mod.PIN_L_IN1] and levels[mod.PIN_L_IN2]), (idx, t_ms, levels)
            assert not (levels[mod.PIN_R_IN3] and levels[mod.PIN_R_IN4]), (idx, t_ms, levels)


def check_pico_navigation_and_rollover() -> None:
    import robot_car_core as rc

    start = TICKS_MAX - 200
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_024")
    mod.setup()

    assert sim.get_pin_mode(mod.PIN_US_TRIG) == SimPin.OUT
    assert sim.get_pin_mode(mod.PIN_US_ECHO) == SimPin.IN
    assert sim.get_pwm_freq(mod.PIN_SERVO) == 50
    assert sim.get_pwm_freq(mod.PIN_L_PWM) == 1000
    assert sim.get_pwm_freq(mod.PIN_R_PWM) == 1000

    # 1. Timeout / lost echo (-2) keeps robot stopped; after 3 misses scans then stops safely
    sim.set_pulse_us(mod.PIN_US_ECHO, -2)
    sim.advance_ms(rc.SERVO_SETTLE_MS - 1)
    _, mode, _, _, _, pinged = mod.loop()
    assert pinged is False and mode == rc.DRIVE_STOP

    for _ in range(2):
        sim.advance_ms(rc.SERVO_SETTLE_MS)
        state, mode, _, l_duty, r_duty, pinged = mod.loop()
        assert pinged is True and state == rc.NAV_CRUISE and mode == rc.DRIVE_STOP and l_duty == 0 and r_duty == 0

    sim.advance_ms(rc.MIN_PING_MS)
    state, mode, angle, _, _, pinged = mod.loop()
    assert pinged is True and state == rc.NAV_SCAN_LEFT and mode == rc.DRIVE_STOP and angle == 150

    # Left & right scans also time out (-1) -> must return cleanly to safe stop (never drive blind)
    sim.set_pulse_us(mod.PIN_US_ECHO, -1)
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[0] == rc.NAV_SCAN_RIGHT
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[0] == rc.NAV_DECIDE
    state, mode, angle, l_duty, r_duty, _ = mod.loop()
    assert (state, mode, angle, l_duty, r_duty) == (rc.NAV_CRUISE, rc.DRIVE_STOP, 90, 0, 0)

    # 2. Valid clear path (5800 us -> 100 cm) drives forward at 75% (49151) with >= 65 ms spacing
    sim.set_pulse_us(mod.PIN_US_ECHO, 5800)
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    state, mode, _, l_duty, r_duty, pinged = mod.loop()
    assert pinged is True and state == rc.NAV_CRUISE and mode == rc.DRIVE_FORWARD
    assert l_duty == 49151 and r_duty == 49151
    assert (sim.get_pin(mod.PIN_L_IN1), sim.get_pin(mod.PIN_L_IN2)) == (1, 0)
    assert (sim.get_pin(mod.PIN_R_IN3), sim.get_pin(mod.PIN_R_IN4)) == (1, 0)

    # Verify ping spacing enforcement (MIN_PING_MS = 65 ms)
    prev_pings = len(sim.time_pulse_events)
    sim.advance_ms(rc.MIN_PING_MS - 1)
    assert mod.loop()[5] is False and len(sim.time_pulse_events) == prev_pings

    # 3. Single missed echo while moving forward drops speed to cautious 35% (22937), recovers at 100 cm
    sim.set_pulse_us(mod.PIN_US_ECHO, -2)
    sim.advance_ms(1)
    state, mode, _, l_duty, _, pinged = mod.loop()
    assert pinged is True and state == rc.NAV_CRUISE and mode == rc.DRIVE_FORWARD and l_duty == 22937

    sim.set_pulse_us(mod.PIN_US_ECHO, 5800)
    sim.advance_ms(rc.MIN_PING_MS)
    _, mode, _, l_duty, _, _ = mod.loop()
    assert mode == rc.DRIVE_FORWARD and l_duty == 49151

    # 4. Obstacle < 25 cm (1160 us -> 20 cm): scan left (60 cm) vs right (15 cm) -> turn left 60%
    sim.queue_pulse_us(mod.PIN_US_ECHO, (1160, 3480, 870))  # 20 cm center, 60 cm left, 15 cm right
    sim.advance_ms(rc.MIN_PING_MS)
    state, mode, angle, l_duty, r_duty, _ = mod.loop()
    assert (state, mode, angle, l_duty, r_duty) == (rc.NAV_SCAN_LEFT, rc.DRIVE_STOP, 150, 0, 0)

    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[:3] == (rc.NAV_SCAN_RIGHT, rc.DRIVE_STOP, 30)
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[0] == rc.NAV_DECIDE

    state, mode, angle, l_duty, r_duty, _ = mod.loop()
    assert (state, mode, angle, l_duty, r_duty) == (rc.NAV_TURNING, rc.DRIVE_TURN_LEFT, 90, 39321, 39321)
    assert (sim.get_pin(mod.PIN_L_IN1), sim.get_pin(mod.PIN_L_IN2)) == (0, 1)
    assert (sim.get_pin(mod.PIN_R_IN3), sim.get_pin(mod.PIN_R_IN4)) == (1, 0)

    sim.advance_ms(rc.TURN_DURATION_MS)
    state, mode, angle, l_duty, r_duty, _ = mod.loop()
    assert (state, mode, angle, l_duty, r_duty) == (rc.NAV_CRUISE, rc.DRIVE_STOP, 90, 0, 0)

    # 5. Boxed-in obstacle (both left 15 cm and right 12 cm < 30 cm) -> reverse maneuver 50% for 300 ms
    sim.queue_pulse_us(mod.PIN_US_ECHO, (1160, 870, 696))
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[0] == rc.NAV_SCAN_LEFT
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[0] == rc.NAV_SCAN_RIGHT
    sim.advance_ms(rc.SERVO_SETTLE_MS)
    assert mod.loop()[0] == rc.NAV_DECIDE

    state, mode, angle, l_duty, r_duty, _ = mod.loop()
    assert (state, mode, angle, l_duty, r_duty) == (rc.NAV_REVERSE, rc.DRIVE_REVERSE, 90, 32768, 32768)
    assert (sim.get_pin(mod.PIN_L_IN1), sim.get_pin(mod.PIN_L_IN2)) == (0, 1)
    assert (sim.get_pin(mod.PIN_R_IN3), sim.get_pin(mod.PIN_R_IN4)) == (0, 1)

    sim.advance_ms(rc.REVERSE_DURATION_MS)
    state, mode, angle, l_duty, r_duty, _ = mod.loop()
    assert (state, mode, angle, l_duty, r_duty) == (rc.NAV_CRUISE, rc.DRIVE_STOP, 90, 0, 0)

    # Verify ultrasonic trigger pulses (2 us pre-low, 10 us pulse), zero blocking ms sleeps, no shoot-through
    assert len(sim.sleep_us_log) == 2 * len(sim.time_pulse_events)
    assert all(
        sim.sleep_us_log[i] == 2 and sim.sleep_us_log[i + 1] == 10
        for i in range(0, len(sim.sleep_us_log), 2)
    )
    assert sim.sleep_ms_calls == 0
    assert_no_hbridge_shoot_through(sim, mod)


def run() -> None:
    check_syntax_and_integer_arithmetic()
    check_pure_conversions()
    check_pico_navigation_and_rollover()


if __name__ == "__main__":
    run()
