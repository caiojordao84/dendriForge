# Pure port grain-silo level controller for MPY-017 (MCU-agnostic, MicroPython 1.29.0).
# Demonstrates typed function annotations, default parameter values, contradictory
# sensor detection, hysteresis deadband retention, safety purge, and horn muting.

STATE_IDLE = "IDLE"
STATE_FILLING = "FILLING"
STATE_SAFETY_PURGE = "SAFETY_PURGE"
STATE_SENSOR_FAULT = "SENSOR_FAULT"


def detect_sensor_fault(l_low: bool, l_high: bool, l_crit: bool) -> bool:
    """Detect physically inconsistent level switch combinations."""
    return (l_high and (not l_low)) or (l_crit and (not l_high))


def compute_silo_outputs(
    state: str,
    horn_muted: bool = False,
    enable_purge: bool = True,
    crit_alarm: bool = False,
) -> tuple[bool, bool, bool, bool]:
    """Return the feed, purge and alarm outputs for the current state."""
    if state == STATE_SENSOR_FAULT:
        return (False, False, not horn_muted, True)
    if state == STATE_SAFETY_PURGE:
        return (False, enable_purge, not horn_muted, True)
    if state == STATE_FILLING:
        return (True, False, False, False)
    alarm_light = crit_alarm
    alarm_horn = (not horn_muted) if crit_alarm else False
    return (False, False, alarm_horn, alarm_light)


class SiloController:
    def __init__(self) -> None:
        self.state: str = STATE_IDLE
        self.horn_muted: bool = False
        self.prev_mute_pb: bool = False
        self.crit_alarm: bool = False

    def reset(self) -> None:
        self.state = STATE_IDLE
        self.horn_muted = False
        self.prev_mute_pb = False
        self.crit_alarm = False

    def step_silo(
        self,
        l_low: bool,
        l_high: bool,
        l_crit: bool,
        mute_pb: bool = False,
        reset_pb: bool = False,
        enable_purge: bool = True,
    ) -> tuple[str, bool, bool, bool, bool]:
        """Advance the controller and return (state, feed, purge, horn, light)."""
        mute_edge: bool = bool(mute_pb) and (not self.prev_mute_pb)
        self.prev_mute_pb = bool(mute_pb)

        fault_now: bool = detect_sensor_fault(l_low, l_high, l_crit)

        if fault_now:
            if self.state != STATE_SENSOR_FAULT:
                self.horn_muted = False
            self.state = STATE_SENSOR_FAULT
            self.crit_alarm = False
            if mute_edge:
                self.horn_muted = True
            feed, purge, horn, light = compute_silo_outputs(
                self.state, self.horn_muted, enable_purge, self.crit_alarm
            )
            return (self.state, feed, purge, horn, light)

        if self.state == STATE_SENSOR_FAULT:
            if not reset_pb:
                if mute_edge:
                    self.horn_muted = True
                feed, purge, horn, light = compute_silo_outputs(
                    self.state, self.horn_muted, enable_purge, self.crit_alarm
                )
                return (self.state, feed, purge, horn, light)
            self.state = STATE_IDLE
            self.horn_muted = False
            self.crit_alarm = False

        if self.state == STATE_SAFETY_PURGE:
            if (not l_crit) and (not l_high):
                self.state = STATE_IDLE
                self.horn_muted = False
                self.crit_alarm = False
        elif l_crit:
            if not self.crit_alarm:
                self.horn_muted = False
            self.crit_alarm = True
            self.state = STATE_SAFETY_PURGE if enable_purge else STATE_IDLE
        else:
            self.crit_alarm = False
            self.horn_muted = False
            if (not l_low) and (not l_high):
                self.state = STATE_FILLING
            elif l_low and l_high:
                self.state = STATE_IDLE
            # Retain the previous state within the hysteresis band.

        if ((self.state == STATE_SAFETY_PURGE) or self.crit_alarm) and mute_edge:
            self.horn_muted = True

        feed, purge, horn, light = compute_silo_outputs(
            self.state, self.horn_muted, enable_purge, self.crit_alarm
        )
        return (self.state, feed, purge, horn, light)


_default_controller = SiloController()


def reset_default_silo() -> None:
    _default_controller.reset()


def step_silo(
    l_low: bool,
    l_high: bool,
    l_crit: bool,
    mute_pb: bool = False,
    reset_pb: bool = False,
    enable_purge: bool = True,
) -> tuple[str, bool, bool, bool, bool]:
    """Run one scan on the default controller."""
    return _default_controller.step_silo(
        l_low,
        l_high,
        l_crit,
        mute_pb=mute_pb,
        reset_pb=reset_pb,
        enable_purge=enable_purge,
    )
