//! The motor that raises and lowers the torch: speeds up and slows down on its way to the target, at most one step per call.

use crate::{Order, TICK_US};
use num_traits::ToPrimitive;

const ACCEL: f32 = 400.0; // mm/sn²
const DT: f32 = TICK_US as f32 / 1e6;

#[derive(Default)]
pub struct Axis {
    /// Steps taken since the top; down is negative.
    steps: i32,
    /// mm/s, up is positive.
    v: f32,
    /// Fraction of a step not taken yet.
    part: f32,
}

impl Axis {
    pub fn pos(&self, steps_mm: f32) -> f32 {
        self.steps as f32 / steps_mm
    }
    pub fn zero(&mut self) {
        *self = Self::default();
    }
    pub fn halt(&mut self) {
        (self.v, self.part) = (0.0, 0.0);
    }
    /// The steps/mm setting changed: the head stays where it is.
    pub fn rescale(&mut self, from: f32, to: f32) {
        if from != to {
            self.steps = (self.steps as f32 / from * to).to_i32().unwrap_or(self.steps);
        }
    }
    pub fn settled(&self, to: f32, steps_mm: f32) -> bool {
        self.v == 0.0 && (to - self.pos(steps_mm)).abs() < 1.5 / steps_mm
    }

    /// Towards `to` (mm) at `speed` (mm/min); returns the step to take.
    pub fn go(&mut self, to: f32, speed: f32, o: &Order) -> i8 {
        let left = to - self.pos(o.steps_mm);
        // Step limit: at most 1/DT steps per second
        let max = (speed / 60.0).min(0.9 / DT / o.steps_mm);
        if left.abs() < 1.0 / o.steps_mm && self.v.abs() <= ACCEL * DT * 2.0 {
            self.halt();
            return 0;
        }
        // Slow down if only the stopping distance is left at this speed
        let stop = self.v * self.v / (2.0 * ACCEL);
        let want = if self.v * left > 0.0 && stop >= left.abs() { 0.0 } else { max * left.signum() };
        let dv = ACCEL * DT;
        self.v += (want - self.v).clamp(-dv, dv);
        self.part += self.v * DT * o.steps_mm;
        let step = self.part.to_i8().unwrap_or(0); // below one step per turn of the loop
        self.part -= step as f32;
        self.steps += step as i32;
        step
    }
}
