# Pure clock/calendar greenhouse irrigation logic for MPY-013 (MCU-agnostic).
# Demonstrates for..in range(), while, break, continue, midnight/month-end
# calendar wrap, and strict lock priorities (P1 > P2 > P3a > P3b > P4).

NUM_ZONES = 4
MINS_PER_DAY = 1440


def select_calendar_profile(month: int) -> tuple:
    """Return the start minute and zone duration for the season."""
    if month in (12, 1, 2):      # Winter: 12:00, 10 minutes per zone.
        return (12 * 60 + 0, 10)
    elif month in (3, 4, 5):     # Spring: 06:30, 20 minutes per zone.
        return (6 * 60 + 30, 20)
    elif month in (6, 7, 8):     # Summer: 23:40, 15 minutes per zone, crossing midnight.
        return (23 * 60 + 40, 15)
    elif month in (9, 10, 11):   # Autumn: 07:00, 15 minutes per zone.
        return (7 * 60 + 0, 15)
    return (7 * 60 + 0, 10)


def days_in_month(month: int, year: int = 0) -> int:
    if month == 2:
        leap_year = year and year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)
        return 29 if leap_year else 28
    if month in (4, 6, 9, 11):
        return 30
    return 31


class GreenhouseController:
    def __init__(self) -> None:
        self.start_min = 7 * 60
        self.zone_duration = 10
        self.total_duration = 40
        self.month_days = 31

        self.now_min = 0
        self.end_min_raw = 40
        self.end_min_wrap = 40
        self.elapsed_min = 0
        self.remaining_min = 0
        self.in_window = False

        self.window_cancelled = False
        self._window_key = None
        self.critical_fault = False
        self.system_ready = False
        self.any_zone_active = False

        self.slot_index = 0
        self.check_pass = 0

        self.main_pump = False
        self.zone_valves = [False, False, False, False]
        self.alarm_light = False
        self.blocked_light = False
        self.end_month = 1
        self.end_day = 1
        self.end_hour = 0
        self.end_minute = 0

    def compute_window(self, hour: int, minute: int) -> None:
        self.total_duration = self.zone_duration * NUM_ZONES
        self.now_min = hour * 60 + minute
        self.end_min_raw = self.start_min + self.total_duration
        self.end_min_wrap = self.end_min_raw % MINS_PER_DAY

        if self.end_min_raw <= MINS_PER_DAY:
            self.in_window = (self.now_min >= self.start_min) and (self.now_min < self.end_min_raw)
        else:
            self.in_window = (self.now_min >= self.start_min) or (self.now_min < self.end_min_wrap)

        if self.in_window:
            if self.now_min >= self.start_min:
                self.elapsed_min = self.now_min - self.start_min
            else:
                self.elapsed_min = MINS_PER_DAY - self.start_min + self.now_min
        else:
            self.elapsed_min = 0

    def compute_end_timestamp(self, month: int, day: int) -> tuple:
        self.end_hour = self.end_min_wrap // 60
        self.end_minute = self.end_min_wrap % 60
        self.end_day = day
        self.end_month = month

        if self.end_min_raw >= MINS_PER_DAY:
            if self.now_min >= self.start_min:
                self.end_day += 1
            if self.end_day > self.month_days:
                self.end_day = 1
                self.end_month += 1
                if self.end_month > 12:
                    self.end_month = 1

        return (self.end_month, self.end_day, self.end_hour, self.end_minute)

    def update_cancellation(self, cancel_pressed: bool) -> None:
        if not self.in_window:
            self.window_cancelled = False
        elif cancel_pressed:
            self.window_cancelled = True

    def safety_check(self, emergency_ok: bool, tank_low: bool) -> None:
        """Check the schedule guard using a single-iteration loop."""
        self.check_pass = 0
        self.system_ready = False

        while True:
            self.critical_fault = (not emergency_ok) or bool(tank_low)
            if not self.critical_fault:
                self.system_ready = True
            self.check_pass += 1
            if self.critical_fault or (self.check_pass >= 1):
                break

    def compute_slot(self) -> None:
        self.slot_index = 0
        self.remaining_min = self.elapsed_min

        while (self.remaining_min >= self.zone_duration) and (self.slot_index < NUM_ZONES):
            self.remaining_min -= self.zone_duration
            self.slot_index += 1

    def schedule_zones(self, frost: bool, rain: bool, zone_maint: tuple) -> None:
        for i in range(NUM_ZONES):
            self.zone_valves[i] = False

        self.any_zone_active = False
        self.alarm_light = self.critical_fault
        self.blocked_light = False

        if not self.in_window:
            return

        for i in range(NUM_ZONES):
            # P1: Abort the current window on a critical fault.
            if self.critical_fault:
                break

            # P2: Abort the current window when the operator cancels.
            if self.window_cancelled:
                self.blocked_light = True
                break

            # P3a: Block every zone during frost.
            if frost:
                self.blocked_light = True
                break

            # P3b: Skip the two outdoor zones during rain.
            if rain and (i >= 2):
                self.blocked_light = True
                continue

            # P4: Skip individual zones under maintenance.
            if zone_maint[i]:
                continue

            if self.system_ready and (i == self.slot_index):
                self.zone_valves[i] = True
                self.any_zone_active = True

    def step(
        self,
        month: int,
        day: int,
        hour: int,
        minute: int,
        emergency_ok: bool,
        tank_low: bool,
        cancel_pb: bool,
        rain: bool,
        frost: bool,
        zone_maint: tuple,
        year: int = 0,
    ) -> tuple:
        prev_month = month if day > 1 else (month - 2) % 12 + 1
        prev_year = year - 1 if month == 1 and day == 1 and year else year
        prev_day = day - 1 if day > 1 else days_in_month(prev_month, prev_year)
        prev_start, prev_duration = select_calendar_profile(prev_month)
        from_yesterday = hour * 60 + minute < prev_start + prev_duration * NUM_ZONES - MINS_PER_DAY

        if from_yesterday:
            self.start_min, self.zone_duration = prev_start, prev_duration
            window_key = (prev_year, prev_month, prev_day)
        else:
            self.start_min, self.zone_duration = select_calendar_profile(month)
            window_key = (year, month, day)
        self.month_days = days_in_month(month, year)

        self.compute_window(hour, minute)
        if self._window_key != window_key:
            self.window_cancelled = False
        self._window_key = window_key
        end_ts = self.compute_end_timestamp(month, day)
        self.update_cancellation(cancel_pb)
        self.safety_check(emergency_ok, tank_low)
        self.compute_slot()
        self.schedule_zones(frost, rain, zone_maint)

        self.main_pump = self.any_zone_active and (not self.critical_fault)
        return (
            self.main_pump,
            tuple(self.zone_valves),
            self.alarm_light,
            self.blocked_light,
            end_ts,
        )
