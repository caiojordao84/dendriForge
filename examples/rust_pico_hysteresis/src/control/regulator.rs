// Hysteresis regulator trait + Function Block (100% portable asl-oop@1)
pub trait IRegulator {
    fn step(&mut self, pv: i32, sp: i32) -> bool;
}

pub struct HysteresisRegulator {
    pub output: bool,
    pub band: i32,
}

impl Default for HysteresisRegulator {
    fn default() -> Self {
        Self {
            output: false,
            band: 10,
        }
    }
}

impl IRegulator for HysteresisRegulator {
    fn step(&mut self, pv: i32, sp: i32) -> bool {
        if !self.output {
            self.output = if pv <= (sp - self.band) { true } else { false };
        } else {
            self.output = if pv >= (sp + self.band) { false } else { true };
        }
        return self.output;
    }
}
