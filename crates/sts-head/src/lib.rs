//! Logic of the head card. The main board only says "cut"; raising and lowering the torch, finding the sheet, firing the arc and waiting are here.
//! The card's firmware (`firmware/head-card`) and the virtual bench run the same code. Uses no hardware, clock or heap.
//!
//! One cut: CUT arrives → goes down until it finds the sheet → rises to the pierce height → the torch fires → READY once the arc has transferred →
//! the main board waits for the pierce time and starts moving → goes down to the cutting height → when CUT drops the torch goes off and it rises.
//!
//! Heights are counted down from the upper limit switch as negative: the top is 0.
#![no_std]
#![deny(unsafe_code)]

mod axis;
pub mod link;
pub mod update;

use axis::Axis;
pub use link::{Order, Report};

/// [`Head::tick`] is called at this interval (µs). At most one step is taken per call: at most 20,000 steps/s.
pub const TICK_US: u32 = 50;

/// Goes at most this far below the upper limit (mm).
pub const TRAVEL: f32 = 120.0;
/// Speed while looking for the sheet (mm/min). It goes down fast to `NEAR` mm above the last surface found.
const PROBE_SPEED: f32 = 500.0;
const NEAR: f32 = 5.0;
/// Time given to the arc to transfer to the sheet after the torch fires.
const ARC_START_MS: u32 = 3000;
/// Without an "arc OK" input, the time after which it is taken as transferred.
const ARC_BLIND_MS: u32 = 500;
/// If the arc is gone without a break for this long it counts as out: it flickers briefly while crossing a kerf.
const ARC_LOST_MS: u32 = 100;
/// If nothing is heard from the main board for this long the link is broken.
const LINK_MS: u32 = 500;

/// Inputs; `true` = it is happening (switch pressed, arc present…). Which pin level that is, is up to the card's firmware.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub cut: bool,
    pub estop: bool,
    pub arc_ok: bool,
    /// The torch is touching the sheet.
    pub sheet: bool,
    /// The torch hit something sideways.
    pub crash: bool,
    /// The head is at the top.
    pub top: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    /// The step to take in this call: 1 up, -1 down.
    pub step: i8,
    pub torch: bool,
    pub ready: bool,
    /// No fault. This is sent rather than the opposite so that a broken wire counts as a fault too.
    pub healthy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Fault {
    #[default]
    None = 0,
    /// The upper limit switch was not found or is always pressed.
    NoTop = 1,
    NoSheet = 2,
    NoArc = 3,
    ArcLost = 4,
    Crash = 5,
    Estop = 6,
    /// The main board does not talk.
    NoLink = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// Start-up: looking for the upper limit.
    Homing = 0,
    Idle = 1,
    Probing = 2,
    ToPierce = 3,
    Arcing = 4,
    /// The arc has transferred; the main board is waiting for the pierce time.
    Piercing = 5,
    Cutting = 6,
    Faulted = 7,
}

pub struct Head {
    order: Order,
    axis: Axis,
    state: State,
    fault: Fault,
    /// What is reported: the reason can still be read after CUT drops and the fault clears, until the next cut.
    last: Fault,
    /// The upper limit has been found, heights are known.
    homed: bool,
    /// The last sheet surface found.
    sheet: Option<f32>,
    /// Number of calls spent in this state.
    ticks: u32,
    arc_gone: u32,
    silent: u32,
}

const fn ms(n: u32) -> u32 {
    n * 1000 / TICK_US
}

impl Default for Head {
    fn default() -> Self {
        Self { order: Order::default(), axis: Axis::default(), state: State::Homing, fault: Fault::None, last: Fault::None, homed: false, sheet: None, ticks: 0, arc_gone: 0, silent: ms(LINK_MS) }
    }
}

impl Head {
    /// A line from the main board.
    pub fn order(&mut self, o: Order) {
        self.axis.rescale(self.order.steps_mm, o.steps_mm);
        self.order = o;
        self.silent = 0;
    }

    pub fn report(&self) -> Report {
        Report { state: self.state as u8, fault: self.last as u8, height: self.sheet.map(|s| self.axis.pos(self.order.steps_mm) - s) }
    }

    pub fn state(&self) -> State {
        self.state
    }
    pub fn fault(&self) -> Fault {
        self.fault
    }

    fn enter(&mut self, s: State) {
        self.state = s;
        self.ticks = 0;
        self.arc_gone = 0;
    }

    fn fail(&mut self, f: Fault) {
        (self.fault, self.last) = (f, f);
        self.enter(State::Faulted);
    }

    /// Called once every [`TICK_US`].
    pub fn tick(&mut self, i: &Inputs) -> Outputs {
        self.ticks = self.ticks.saturating_add(1);
        self.silent = self.silent.saturating_add(1);
        let linked = self.silent < ms(LINK_MS);
        let o = self.order;
        let busy = !matches!(self.state, State::Homing | State::Idle | State::Faulted);

        // On an emergency stop the motor stops too; on release the upper limit is searched again, the head may have been pushed by hand
        if i.estop {
            self.axis.halt();
            self.homed = false;
            if self.fault != Fault::Estop {
                self.fail(Fault::Estop);
            }
            return self.outputs(0);
        }
        if i.crash && self.fault != Fault::Crash {
            self.fail(Fault::Crash);
        } else if busy && !i.cut {
            self.enter(State::Idle);
        } else if busy && !linked {
            self.fail(Fault::NoLink);
        }

        let z = self.axis.pos(o.steps_mm);
        let rest = self.sheet.map_or(0.0, |s| (s + o.travel).min(0.0));
        let step = match self.state {
            State::Homing if i.top => {
                self.axis.zero();
                self.homed = true;
                self.enter(State::Idle);
                0
            }
            State::Homing => {
                if !linked {
                    0 // do not move before steps/mm is known
                } else if z > TRAVEL * 1.2 {
                    self.fail(Fault::NoTop);
                    0
                } else {
                    self.axis.go(f32::MAX, PROBE_SPEED, &o)
                }
            }
            State::Idle => {
                if i.cut && linked {
                    self.last = Fault::None;
                    self.enter(State::Probing);
                }
                self.lift(rest, i.top, &o)
            }
            State::Probing => {
                if i.sheet {
                    self.axis.halt();
                    self.sheet = Some(z);
                    self.enter(State::ToPierce);
                    0
                } else if i.top && z < -NEAR {
                    self.fail(Fault::NoTop); // a switch that looks pressed while down is broken and could not stop it at the top
                    0
                } else if z < -TRAVEL {
                    self.fail(Fault::NoSheet);
                    0
                } else {
                    match self.sheet {
                        Some(s) if z > s + NEAR => self.axis.go(s + NEAR, o.speed, &o),
                        _ => self.axis.go(f32::MIN, PROBE_SPEED.min(o.speed), &o),
                    }
                }
            }
            State::ToPierce => {
                let to = self.sheet.unwrap_or(z) + o.pierce;
                let step = self.axis.go(to, o.speed, &o);
                if self.axis.settled(to, o.steps_mm) {
                    self.enter(State::Arcing);
                }
                step
            }
            State::Arcing => {
                let passed = if o.arc_input { i.arc_ok } else { self.ticks >= ms(ARC_BLIND_MS) };
                if passed {
                    self.enter(State::Piercing);
                } else if self.ticks >= ms(ARC_START_MS) {
                    self.fail(Fault::NoArc);
                }
                0
            }
            State::Piercing | State::Cutting => {
                self.arc_gone = if o.arc_input && !i.arc_ok { self.arc_gone + 1 } else { 0 };
                if self.arc_gone >= ms(ARC_LOST_MS) {
                    self.fail(Fault::ArcLost);
                    0
                } else if self.state == State::Piercing {
                    if o.moving {
                        self.enter(State::Cutting);
                    }
                    0
                } else {
                    self.axis.go(self.sheet.unwrap_or(z) + o.cut, o.speed, &o)
                }
            }
            State::Faulted => {
                // To the top: room for a jammed torch and for the operator. It does not go up blindly if the upper limit is unknown
                let step = if self.homed { self.lift(0.0, i.top, &o) } else { 0 };
                // The fault ends when CUT drops; a cause that persists is caught again at the top
                if !i.cut && !i.crash {
                    self.fault = Fault::None;
                    self.enter(if self.homed { State::Idle } else { State::Homing });
                }
                step
            }
        };
        self.outputs(step)
    }

    /// Goes up; if it touches the upper limit that place counts as 0 again.
    fn lift(&mut self, to: f32, top: bool, o: &Order) -> i8 {
        if top && self.axis.pos(o.steps_mm) < to {
            self.axis.zero();
        }
        self.axis.go(to, o.speed, o)
    }

    fn outputs(&self, step: i8) -> Outputs {
        Outputs {
            step,
            torch: matches!(self.state, State::Arcing | State::Piercing | State::Cutting),
            ready: matches!(self.state, State::Piercing | State::Cutting),
            healthy: self.fault == Fault::None,
        }
    }
}

#[cfg(test)]
mod tests;
