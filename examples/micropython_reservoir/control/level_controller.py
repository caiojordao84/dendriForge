class LevelController:
    """Pure hysteresis valve and alarm logic (100% portable ASL OOP)."""
    def __init__(self, min_level, hysteresis, crit_low, crit_high):
        self.min_level = min_level
        self.hyst = hysteresis
        self.crit_low = crit_low
        self.crit_high = crit_high

    def valve_command(self, valve_open, level, setpoint):
        """Return the desired valve state (True = open)."""
        if not valve_open:
            return True if level <= self.min_level else False
        return False if level >= (setpoint - self.hyst) else True

    def alarm_command(self, level, setpoint):
        return level < self.crit_low or level > (setpoint + self.crit_high)
