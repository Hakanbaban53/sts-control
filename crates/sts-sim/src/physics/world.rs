//! Physics of the bench: position of the torch from motor steps, arc, cutting, events. The only input is the "wires"
//! ([`Sample`]); it does not know what the firmware believes, so mistakes in settings and logic show up here.

use crate::head::HeadCard;
use crate::sheet::Sheet;
use crate::spec::Spec;
use std::collections::VecDeque;
use sts_core::t;

/// Outputs of the firmware at `us` (virtual clock).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub us: u64,
    pub x: i64,
    pub x2: i64,
    pub y: i64,
    pub z: i64,
    pub torch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CutArc {
    Off,
    /// The pilot arc is burning, it has not transferred to the sheet.
    Pilot {
        us: u64,
    },
    /// Transferred to the sheet. The torch must stand still until `pierced`.
    OnSheet {
        us: u64,
        pierced: bool,
        off_metal: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub us: u64,
    pub severity: Severity,
    pub label: String,
}

/// A kerf that was just cut and is still hot (for the picture).
#[derive(Clone, Copy, Debug)]
pub struct Hot {
    pub us: u64,
    pub a: (f64, f64),
    pub b: (f64, f64),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub cut_mm: f64,
    /// Distance that did not cut through because of the speed.
    pub uncut_mm: f64,
    pub rapid_mm: f64,
    pub pierce: u32,
    pub arc_us: u64,
    pub lost_steps: u64,
}

/// Motors: the two ends of the gantry, and the head.
#[derive(Clone, Copy)]
enum M {
    X,
    X2,
    Y,
}

pub struct World {
    pub t: Spec,
    pub sheet: Sheet,
    pub us: u64,
    /// True position of the torch (mm, machine coordinates); z from the top of the sheet.
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Offset between the two ends of the gantry (mm), when the two X motors disagree.
    pub offset: f64,
    /// mm/min
    pub speed: f64,
    /// Steps per second of X, X2, Y and Z: what is heard of the motors.
    pub step_rates: [f64; 4],
    pub torch: bool,
    pub arc: CutArc,
    /// Head card; takes part once the main board starts talking to it (`$450`).
    pub head: Option<HeadCard>,
    /// Emergency stop button: also wired straight to the head card.
    pub estop: bool,
    /// Keeps the arc from lighting: a fault trial. Passes when the torch is switched off.
    pub arc_faulty: bool,
    /// X1 steps still to be lost (jam trial).
    pub skip_steps: i64,
    pub person: bool,
    pub totals: Totals,
    pub events: Vec<Event>,
    pub hot: VecDeque<Hot>,
    prev: Option<Sample>,
    pierce_at: (f64, f64),
    /// So that the same warning is not written for every sample: what has been said for this arc.
    told: [bool; 3],
    last_stall: u64,
    /// When each motor (X, X2, Y) last lost a step.
    lost_at: [Option<u64>; 3],
}

const EVENTS_MAX: usize = 2000;
/// How long a kerf glows (µs).
pub const COOL_US: u64 = 5_000_000;

impl World {
    pub fn new(t: Spec) -> Self {
        let sheet = Sheet::new(t.sheet);
        let z = t.head.manual_z;
        Self {
            t,
            sheet,
            us: 0,
            x: 0.0,
            y: 0.0,
            z,
            offset: 0.0,
            speed: 0.0,
            step_rates: [0.0; 4],
            torch: false,
            arc: CutArc::Off,
            head: None,
            estop: false,
            arc_faulty: false,
            skip_steps: 0,
            person: false,
            totals: Totals::default(),
            events: Vec::new(),
            hot: VecDeque::new(),
            prev: None,
            pierce_at: (0.0, 0.0),
            told: [false; 3],
            last_stall: 0,
            lost_at: [None; 3],
        }
    }

    pub fn event(&mut self, severity: Severity, label: impl Into<String>) {
        if self.events.len() >= EVENTS_MAX {
            self.events.drain(..EVENTS_MAX / 4);
        }
        self.events.push(Event { us: self.us, severity, label: label.into() });
    }

    /// The firmware (re)started or is gone: the step counter starts from zero, the torch output drops, the head stays in place.
    pub fn disconnected(&mut self) {
        self.prev = None;
        self.head = None;
        self.speed = 0.0;
        self.step_rates = [0.0; 4];
        if self.torch {
            self.torch = false;
            self.arc_ended();
        }
    }

    pub fn new_sheet(&mut self, sheet_spec: crate::spec::Sheet) {
        let sheet_spec = self.t.fit_sheet(sheet_spec);
        self.t.sheet = sheet_spec;
        self.sheet = Sheet::new(sheet_spec);
        self.hot.clear();
        self.totals = Totals::default();
    }

    /// Moves the sheet on the bench; it stays on the table and does not move while the torch burns.
    pub fn move_sheet(&mut self, corner: [f64; 2], angle: f64) {
        if self.torch {
            return;
        }
        let o = self.t.fit_sheet(crate::spec::Sheet { corner, angle, ..self.t.sheet });
        if (o.x, o.y) != (self.t.sheet.x, self.t.sheet.y) {
            return; // does not fit the table at this angle
        }
        self.t.sheet = o;
        self.sheet.move_to(o.corner, o.angle);
        self.hot.clear();
    }

    /// Moves the head by hand (as if the motors had no power; the firmware does not know).
    pub fn move_to(&mut self, x: f64, y: f64) {
        self.x = x.clamp(0.0, self.t.travel.x);
        self.y = y.clamp(0.0, self.t.travel.y);
        self.offset = 0.0;
    }

    /// Travels by `route`. At the end of the travel the motor loses steps and the gantry does not move on.
    fn axis(&mut self, name: &str, motor: &[M], place: f64, route: f64, steps_mm: f64, last: f64) -> f64 {
        let target = place + route;
        let new = target.clamp(0.0, last);
        // Back at the very start the sum of the steps is a hair below zero: nothing is lost there
        let lost = ((target - new).abs() * steps_mm).round() as u64;
        if lost > 0 {
            self.lose(motor, lost);
            if self.us - self.last_stall > 1_000_000 || self.last_stall == 0 {
                self.event(Severity::Error, t!("{} hit the end of its travel, the motor is losing steps", name));
            }
            self.last_stall = self.us.max(1);
        }
        new
    }

    fn lose(&mut self, motor: &[M], step: u64) {
        self.totals.lost_steps += step;
        motor.iter().for_each(|m| self.lost_at[*m as usize] = Some(self.us));
    }

    /// Whether the motors (X, X2, Y) lost steps in the last three seconds.
    pub fn losing(&self) -> [bool; 3] {
        self.lost_at.map(|k| k.is_some_and(|us| self.us.saturating_sub(us) < 3_000_000))
    }

    /// Which motors (X, X2, Y) are losing steps right now.
    pub fn stalls(&self) -> [bool; 3] {
        self.lost_at.map(|k| k.is_some_and(|us| self.us.saturating_sub(us) < 50_000))
    }

    pub fn sample(&mut self, o: Sample) {
        let Some(p) = self.prev.replace(o) else {
            self.us = o.us;
            return;
        };
        let dt = o.us.saturating_sub(p.us);
        self.us = o.us;
        let (x0, y0, z0) = (self.x, self.y, self.z);
        let m = self.t.motor;
        let (mut d1, d2) = (o.x - p.x, o.x2 - p.x2);
        if d1 != 0 && self.skip_steps > 0 {
            let k = d1.abs().min(self.skip_steps);
            self.skip_steps -= k;
            self.lose(&[M::X], k as u64);
            d1 -= k * d1.signum();
        }
        self.offset += (d1 - d2) as f64 / m.x_steps_mm;
        // The torch rides on the gantry: if the two ends move differently it lands in between, depending on where the head is
        let share = self.y / self.t.travel.y;
        let advance_mm = (d1 as f64 * (1.0 - share) + d2 as f64 * share) / m.x_steps_mm;
        self.x = self.axis(t!("The gantry (X)"), &[M::X, M::X2], self.x, advance_mm, m.x_steps_mm, self.t.travel.x);
        self.y = self.axis(t!("The head (Y)"), &[M::Y], self.y, (o.y - p.y) as f64 / m.y_steps_mm, m.y_steps_mm, self.t.travel.y);
        let route = (self.x - x0).hypot(self.y - y0);
        let o = Sample { torch: self.run_head(o, p), ..o };
        if dt > 0 {
            let k = (dt as f64 / 20_000.0).min(1.0); // smoothing over 20 ms
            self.speed += (route / dt as f64 * 60e6 - self.speed) * k;
            // The height may be driven by the head card, whose steps are not in the sample
            let steps = [(o.x - p.x) as f64, (o.x2 - p.x2) as f64, (o.y - p.y) as f64, (self.z - z0) * m.z_steps_mm];
            self.step_rates.iter_mut().zip(steps).for_each(|(r, n)| *r += (n.abs() / dt as f64 * 1e6 - *r) * k);
        }
        self.run_arc(o, dt, (x0, y0), route);
        while self.hot.front().is_some_and(|s| self.us.saturating_sub(s.us) > COOL_US) {
            self.hot.pop_front();
        }
    }

    /// Pieces of the glowing kerf, at least 1 mm each: start, end, when it was cut. A rapid between two cuts does not become a line.
    pub fn embers(&self) -> Vec<Hot> {
        let mut v: Vec<Hot> = Vec::new();
        let mut opened: Option<Hot> = None;
        for s in &self.hot {
            let joined = opened.filter(|e| e.b == s.a).map_or(*s, |e| Hot { a: e.a, ..*s });
            opened = Some(joined);
            if (joined.a.0 - joined.b.0).hypot(joined.a.1 - joined.b.1) >= 1.0 {
                v.extend(opened.take());
            }
        }
        v
    }

    /// A serial line from the main board to the head card.
    pub fn head_line(&mut self, s: &str) {
        self.head.get_or_insert_with(|| HeadCard::new(self.us)).on_line(s);
    }

    /// Height of the torch; returns whether the torch is burning. Without a head card the main board fires the torch and the height is set by hand.
    fn run_head(&mut self, o: Sample, p: Sample) -> bool {
        self.z += (o.z - p.z) as f64 / self.t.motor.z_steps_mm;
        let Some(mut k) = self.head.take() else { return o.torch };
        let (r, top_z) = (self.t.torch.kerf, self.t.head.top_z);
        let metal = self.sheet.metal_near(self.x, self.y, r);
        let arc = matches!(self.arc, CutArc::OnSheet { .. });
        self.z = k.drive_steps(o.us, self.z, self.t.motor.z_steps_mm, |z| sts_head::Inputs { cut: o.torch, estop: self.estop, arc_ok: arc, sheet: metal && z <= 0.0, crash: false, top: z >= top_z });
        if let Some(a) = k.new_fault() {
            self.event(Severity::Error, t!("Head board: {}", sts_core::grbl::head_fault(a as u8)));
        }
        let torch = k.torch;
        self.head = Some(k);
        torch
    }

    fn arc_ended(&mut self) {
        self.arc = CutArc::Off;
        let n = self.sheet.contour_done();
        if n > 0 {
            let last = self.sheet.parts.last().map_or(0.0, |p| p.area_mm2 / 100.0);
            self.event(Severity::Info, if n == 1 { t!("A part dropped ({:.0} cm²)", last) } else { t!("{} parts dropped", n) });
        }
    }

    fn run_arc(&mut self, o: Sample, dt: u64, once: (f64, f64), route: f64) {
        let c = self.t.torch;
        let current = (self.x, self.y);
        if o.torch != self.torch {
            self.torch = o.torch;
            if o.torch {
                self.arc = CutArc::Pilot { us: o.us };
                self.told = [false; 3];
            } else {
                if matches!(self.arc, CutArc::Pilot { .. }) {
                    self.event(Severity::Warning, t!("The torch fired but went off before the arc transferred to the sheet"));
                }
                self.arc_faulty = false;
                self.arc_ended();
            }
        }
        match self.arc {
            CutArc::Off => self.totals.rapid_mm += route,
            CutArc::Pilot { us } => {
                let transferred = !self.arc_faulty && self.z <= c.transfer_height && self.sheet.metal_near(self.x, self.y, c.kerf / 2.0);
                if transferred && o.us - us >= (c.pilot_ms * 1000.0) as u64 {
                    self.arc = CutArc::OnSheet { us: o.us, pierced: false, off_metal: None };
                    self.pierce_at = current;
                    self.totals.pierce += 1;
                } else if o.us - us > 1_500_000 && !self.told[0] {
                    self.told[0] = true;
                    let reason = if self.arc_faulty {
                        t!("arc fault")
                    } else if self.z > c.transfer_height {
                        t!("the torch is too high")
                    } else {
                        t!("no sheet under it")
                    };
                    self.event(Severity::Error, t!("The arc did not transfer to the sheet: {}", reason));
                }
            }
            CutArc::OnSheet { us, pierced, off_metal } => {
                self.totals.arc_us += dt;
                if self.arc_faulty {
                    self.event(Severity::Error, if self.head.is_some() { t!("The arc went out (fault)") } else { t!("The arc went out (fault), the torch output is still on") });
                    self.sheet.contour_done();
                    self.arc = CutArc::Pilot { us: o.us };
                    self.told[0] = true;
                    return;
                }
                let d = pierced || o.us - us >= (c.pierce_s_mm * self.t.sheet.thickness * 1e6) as u64;
                if !d && (current.0 - self.pierce_at.0).hypot(current.1 - self.pierce_at.1) > 1.0 && !self.told[1] {
                    self.told[1] = true;
                    self.event(Severity::Warning, t!("Motion started before the sheet was pierced (the pierce delay is short for {} mm)", self.t.sheet.thickness));
                }
                if self.z < self.t.head.touch_z && !self.told[2] {
                    self.told[2] = true;
                    self.event(Severity::Error, t!("The torch is touching the sheet"));
                }
                // If no metal is left in front of the arc it goes out after a while
                let metal = self.sheet.metal_near(self.x, self.y, c.kerf / 2.0 + 0.8);
                let off_metal = if metal { None } else { Some(off_metal.unwrap_or(o.us)) };
                let top_speed = c.power_factor / self.t.sheet.thickness;
                let cuts = d && self.speed <= top_speed * 1.02;
                if route > 0.0 || (d && !pierced) {
                    self.sheet.cut(once, current, c.kerf / 2.0, cuts);
                    self.hot.push_back(Hot { us: o.us, a: once, b: current });
                    if cuts {
                        self.totals.cut_mm += route;
                    } else {
                        self.totals.uncut_mm += route;
                        if d && self.totals.uncut_mm > 5.0 && !self.told[1] {
                            self.told[1] = true;
                            self.event(Severity::Warning, t!("{:.0} mm/min is too fast for this sheet, it does not cut through (at most {:.0})", self.speed, top_speed));
                        }
                    }
                }
                if off_metal.is_some_and(|b| o.us - b > (c.break_ms * 1000.0) as u64) {
                    self.event(Severity::Warning, t!("No sheet left under the torch, the arc went out"));
                    self.sheet.contour_done();
                    self.arc = CutArc::Pilot { us: o.us };
                    self.told[0] = true;
                } else {
                    self.arc = CutArc::OnSheet { us, pierced: d, off_metal };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way between two nearby cuts, travelled with the torch off, does not glow and does not touch the sheet.
    #[test]
    fn rapid_moves_leave_no_glow() {
        let mut s = Driver::new();
        s.git(100.0, 100.0, 6000.0);
        for x in [100.0, 115.0, 130.0] {
            s.git(x, 100.0, 6000.0);
            s.torch(true);
            s.wait(1.0);
            s.git(x, 120.4, 1500.0);
            s.torch(false);
        }
        let embers = s.d.embers();
        assert!(embers.len() > 40, "{}", embers.len());
        assert!(embers.iter().all(|k| (k.a.0 - k.b.0).abs() < 0.1), "only vertical cuts: {embers:?}");
    }

    /// Coming back to where the axis starts is not running into its end.
    #[test]
    fn coming_back_to_zero_loses_no_steps() {
        let mut s = Driver::new();
        s.git(119.999, 71.3, 3000.0);
        s.git(0.0, 0.0, 6000.0);
        assert_eq!((s.d.totals.lost_steps, s.d.stalls()), (0, [false; 3]));
        s.git(-5.0, 0.0, 3000.0);
        assert!(s.d.totals.lost_steps > 0);
    }

    /// A fake firmware that drives the torch to the given points at constant speed.
    struct Driver {
        d: World,
        o: Sample,
        place: (f64, f64),
    }

    impl Driver {
        fn new() -> Self {
            let mut d = World::new(Spec::cldmstr1());
            d.sample(Sample::default());
            Self { d, o: Sample::default(), place: (0.0, 0.0) }
        }
        fn wait(&mut self, s: f64) {
            for _ in 0..(s * 1000.0) as u64 {
                self.o.us += 1000;
                self.d.sample(self.o);
            }
        }
        fn git(&mut self, x: f64, y: f64, f: f64) {
            let (dx, dy) = (x - self.place.0, y - self.place.1);
            let n = (dx.hypot(dy) / (f / 60.0) * 1000.0).ceil().max(1.0) as u64;
            for i in 1..=n {
                let k = i as f64 / n as f64;
                self.o.us += 1000;
                self.o.x = ((self.place.0 + dx * k) * self.d.t.motor.x_steps_mm).round() as i64;
                self.o.x2 = self.o.x;
                self.o.y = ((self.place.1 + dy * k) * self.d.t.motor.y_steps_mm).round() as i64;
                self.d.sample(self.o);
            }
            self.place = (x, y);
        }
        fn torch(&mut self, a: bool) {
            self.o.torch = a;
            self.wait(0.001);
        }
        fn labels(&self) -> String {
            self.d.events.iter().map(|o| o.label.clone()).collect::<Vec<_>>().join("; ")
        }
    }

    #[test]
    fn square_is_cut_and_drops() {
        let mut s = Driver::new();
        s.git(100.0, 100.0, 4000.0);
        s.torch(true);
        s.wait(0.6);
        for (x, y) in [(150.0, 100.0), (150.0, 150.0), (100.0, 150.0), (100.0, 100.0)] {
            s.git(x, y, 2000.0);
        }
        s.torch(false);
        assert_eq!(s.d.sheet.parts.len(), 1, "{}", s.labels());
        assert!((s.d.totals.cut_mm - 200.0).abs() < 1.0 && s.d.totals.pierce == 1);
        assert!(s.d.events.iter().all(|o| o.severity == Severity::Info), "{}", s.labels());
    }

    #[test]
    fn short_pierce_fast_cut_and_leaving_the_sheet_are_reported() {
        let mut s = Driver::new();
        s.torch(true); // the sheet starts at 50 mm
        s.wait(2.0);
        assert!(s.labels().contains("no sheet under it"), "{}", s.labels());
        s.torch(false);
        s.git(100.0, 100.0, 4000.0);
        s.torch(true);
        s.wait(0.2);
        s.git(140.0, 100.0, 1000.0);
        assert!(s.labels().contains("before the sheet was pierced"), "{}", s.labels());
        s.torch(false);
        s.git(100.0, 200.0, 4000.0);
        s.torch(true);
        s.wait(0.6);
        s.git(300.0, 200.0, 4390.0);
        s.torch(false);
        assert!(s.labels().contains("does not cut through"), "{}", s.labels());
        assert_eq!(s.d.sheet.parts.len(), 0);
    }

    #[test]
    fn steps_are_lost_at_the_end_of_travel_and_a_slipping_motor_skews_the_gantry() {
        let mut s = Driver::new();
        s.git(-5.0, 0.0, 1000.0);
        assert_eq!(s.d.x, 0.0);
        assert!(s.d.totals.lost_steps > 1300 && s.labels().contains("hit the end"));
        assert_eq!(s.d.stalls(), [true, true, false], "the gantry is held fast, the head is not");
        s.git(95.0, 0.0, 4000.0);
        assert!((s.d.x - 100.0).abs() < 0.01, "the firmware believes 95, the gantry is at 100");
        s.d.skip_steps = 271;
        s.git(195.0, 0.0, 4000.0);
        assert!((s.d.offset + 1.0).abs() < 0.01, "{}", s.d.offset);
    }
}
