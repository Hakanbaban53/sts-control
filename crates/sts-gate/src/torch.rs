//! Whether the torch burns, worked out from grblHAL's status reports. The app and the network card both need it.
//!
//! grblHAL names the outputs (`A:`) only when it switches one itself, and now and then in between. When the machine has stopped in a
//! feed hold our firmware puts the torch out without a word (`my_plugin.c`); on resume grblHAL fires it again and says so.

/// What the last reports said.
#[derive(Clone, Copy, Debug, Default)]
pub struct Torch {
    on: bool,
    /// Put out by the hold.
    out: bool,
    held: bool,
}

/// One status report.
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    pub alarm: bool,
    /// The axes have stopped in a feed hold (`Hold:0`).
    pub held: bool,
    /// The `A:` field, if there is one: whether the torch output is on.
    pub output: Option<bool>,
    /// The second number of `FS:`; above 0 only while the output is on.
    pub power: f64,
}

impl Torch {
    pub fn report(&mut self, r: Report) -> bool {
        if let Some(on) = r.output.or((r.power > 0.0).then_some(true)) {
            (self.on, self.out) = (on, false);
        }
        if !r.held {
            self.out = false;
        } else if !self.held {
            self.out = true;
        }
        self.on &= !r.alarm;
        self.held = r.held;
        self.on && !self.out
    }
}

/// Reads an `A:` field.
pub fn output(field: &str) -> bool {
    field.contains(['S', 'C'])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the firmware reports from M3 to M5 with a hold in the middle (recorded on the virtual bench).
    #[test]
    fn it_burns_again_after_a_hold_and_is_known_to() {
        let r = |held, output, power| Report { alarm: false, held, output, power };
        for power in [0.0, 1000.0] {
            let mut t = Torch::default();
            let reports = [
                (r(false, None, 0.0), false),
                (r(false, Some(true), power), true),
                (r(false, None, power), true), // still slowing down
                (r(true, None, 0.0), false),
                (r(true, None, 0.0), false),
                (r(true, Some(true), power), true), // fires again, the machine waits for the pierce
                (r(true, None, power), true),
                (r(false, None, power), true),
                (r(false, Some(false), 0.0), false),
            ];
            for (i, (r, burns)) in reports.into_iter().enumerate() {
                assert_eq!(t.report(r), burns, "report {i}, power {power}");
            }
        }
        let mut t = Torch::default();
        assert!(t.report(r(false, Some(true), 0.0)));
        assert!(!t.report(Report { alarm: true, ..Default::default() }) && !t.report(Report::default()), "a stop puts it out for good");
    }
}
