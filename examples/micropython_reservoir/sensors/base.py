class LevelSensor:
    """Contract: read_level_cm() -> current level in cm."""
    def read_level_cm(self):
        raise NotImplementedError


class SetpointSource:
    """Contract: read_setpoint_cm() -> target level in cm."""
    def read_setpoint_cm(self):
        raise NotImplementedError
