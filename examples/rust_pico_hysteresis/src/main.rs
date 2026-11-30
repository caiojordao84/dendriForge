// Modular Raspberry Pi Pico thermal hysteresis controller (Rust -> MicroPython / IEC ST / C++)
use dendri_hal::prelude::*;
use crate::config::*;
use crate::control::regulator::*;

pub struct Program {
    pub heater: PinOut,
    pub alarm: PinOut,
    pub reg: HysteresisRegulator,
    pub pv: i32,
    pub heater_cmd: bool,
}

impl Program {
    pub fn new() -> Self {
        Self {
            heater: PinOut::new(PinId::Gp15),
            alarm: PinOut::new(PinId::Gp16),
            reg: HysteresisRegulator::default(),
            pv: 85,
            heater_cmd: false,
        }
    }

    pub fn loop_tick(&mut self) {
        self.heater_cmd = self.reg.step(self.pv, SETPOINT);
        self.heater.write(self.heater_cmd);
        self.alarm.write(self.pv > ALARM_LIMIT);
    }
}
