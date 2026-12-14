# MPY-007: Two-way traffic lights with pedestrian requests and PWM signals.
# Board: Raspberry Pi Pico (RP2040).
# Inputs: active-low buttons on GP14/GP15 and ADCs on GP26–GP28.
# Outputs: ten LEDs on GP2–GP11 and two PWM buzzers on GP16/GP17.

from micropython import const
from machine import ADC, PWM, Pin
import time

from traffic_core import (
    ALL_RED_MS as _CORE_ALL_RED_MS,
    CROSS_NONE,
    CROSS_PED1,
    CROSS_PED2,
    MAX_GREEN_MS as _CORE_MAX_GREEN_MS,
    MIN_GREEN_MS as _CORE_MIN_GREEN_MS,
    TrafficController,
)

# Pin order matches bits 0–9 in the traffic_core masks.
LED_PIN_NUMS = (2, 3, 4, 5, 6, 7, 8, 9, 10, 11)
NUM_LED_PINS = const(10)

PIN_BTN_PED1 = const(14)
PIN_BTN_PED2 = const(15)

PIN_BUZZER_PED1 = const(16)
PIN_BUZZER_PED2 = const(17)
BUZZER_FREQ_PED1_HZ = const(1000)
BUZZER_FREQ_PED2_HZ = const(1200)
BUZZER_DUTY_ON = const(32768)
BUZZER_DUTY_OFF = const(0)

PIN_ADC_GREEN = const(26)
PIN_ADC_YELLOW = const(27)
PIN_ADC_BUZZER = const(28)

assert _CORE_MIN_GREEN_MS == 1000
assert _CORE_MAX_GREEN_MS == 5000
assert _CORE_ALL_RED_MS == 250

_led_pins = ()
_btn_ped1 = None
_btn_ped2 = None
_adc_green = None
_adc_yellow = None
_adc_buzzer = None
_buzzer_ped1 = None
_buzzer_ped2 = None
_ctrl = None
_active_buzzer = CROSS_NONE


def _set_buzzer(next_crossing: int, force: bool = False) -> None:
    global _active_buzzer
    if (not force) and (_active_buzzer == next_crossing):
        return

    if force or (_active_buzzer == CROSS_PED1):
        _buzzer_ped1.duty_u16(BUZZER_DUTY_OFF)
    if force or (_active_buzzer == CROSS_PED2):
        _buzzer_ped2.duty_u16(BUZZER_DUTY_OFF)

    _active_buzzer = next_crossing
    if next_crossing == CROSS_PED1:
        _buzzer_ped1.freq(BUZZER_FREQ_PED1_HZ)
        _buzzer_ped1.duty_u16(BUZZER_DUTY_ON)
    elif next_crossing == CROSS_PED2:
        _buzzer_ped2.freq(BUZZER_FREQ_PED2_HZ)
        _buzzer_ped2.duty_u16(BUZZER_DUTY_ON)


def _apply_outputs(falling: int, rising: int, buzzer_crossing: int, force_buzzer: bool = False) -> None:
    # Turn off the previous indications before enabling new ones.
    for i in range(NUM_LED_PINS):
        if (falling & (1 << i)) != 0:
            _led_pins[i].value(0)
    for i in range(NUM_LED_PINS):
        if (rising & (1 << i)) != 0:
            _led_pins[i].value(1)
    _set_buzzer(buzzer_crossing, force=force_buzzer)


def get_controller():
    return _ctrl


def sync_outputs() -> None:
    """Apply the controller state to the LEDs and buzzers."""
    if _ctrl is None:
        return
    current_hw = 0
    for i in range(NUM_LED_PINS):
        if _led_pins[i].value() != 0:
            current_hw |= 1 << i
    target = _ctrl.current_mask
    falling = current_hw & (~target & ((1 << NUM_LED_PINS) - 1))
    rising = target & (~current_hw & ((1 << NUM_LED_PINS) - 1))
    _apply_outputs(falling, rising, _ctrl.active_buzzer)


def setup() -> tuple:
    """Initialize GPIO, ADC and PWM, then enter the all-red phase."""
    global _led_pins, _btn_ped1, _btn_ped2, _adc_green, _adc_yellow, _adc_buzzer
    global _buzzer_ped1, _buzzer_ped2, _ctrl, _active_buzzer

    _led_pins = tuple(Pin(p, Pin.OUT, value=0) for p in LED_PIN_NUMS)
    _btn_ped1 = Pin(PIN_BTN_PED1, Pin.IN, Pin.PULL_UP)
    _btn_ped2 = Pin(PIN_BTN_PED2, Pin.IN, Pin.PULL_UP)
    _adc_green = ADC(Pin(PIN_ADC_GREEN))
    _adc_yellow = ADC(Pin(PIN_ADC_YELLOW))
    _adc_buzzer = ADC(Pin(PIN_ADC_BUZZER))
    _buzzer_ped1 = PWM(Pin(PIN_BUZZER_PED1), freq=BUZZER_FREQ_PED1_HZ, duty_u16=BUZZER_DUTY_OFF)
    _buzzer_ped2 = PWM(Pin(PIN_BUZZER_PED2), freq=BUZZER_FREQ_PED2_HZ, duty_u16=BUZZER_DUTY_OFF)
    _active_buzzer = CROSS_NONE

    _ctrl = TrafficController(now_ms=time.ticks_ms())
    mask, falling, rising, buzzer_crossing, fault = _ctrl.reset(time.ticks_ms())
    _apply_outputs(falling, rising, buzzer_crossing, force_buzzer=True)
    return (mask, buzzer_crossing, fault)


def loop() -> tuple:
    """Advance the traffic-light controller by one scan."""
    if _ctrl is None:
        return (0, CROSS_NONE, False)
    if _ctrl.fault:
        sync_outputs()
        return (_ctrl.current_mask, CROSS_NONE, True)

    ped1_pressed = _btn_ped1.value() == 0
    ped2_pressed = _btn_ped2.value() == 0
    mask, falling, rising, buzzer_crossing, fault = _ctrl.step(
        time.ticks_ms(),
        ped1_pressed,
        ped2_pressed,
        _adc_green.read_u16(),
        _adc_yellow.read_u16(),
        _adc_buzzer.read_u16(),
        time.ticks_diff,
    )
    _apply_outputs(falling, rising, buzzer_crossing)
    return (mask, buzzer_crossing, fault)
