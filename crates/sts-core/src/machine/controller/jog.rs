//! Moving by hand.

use super::Controller;
use super::job::Sent;
use crate::grbl::{State, rt};

/// How far ahead of the machine jogging gets while held (seconds).
pub const JOG_LEAD: f64 = 0.3;

const JOG_CHUNK: f64 = 0.1;

/// A jog sent this many seconds ago shows in the status reports by now, if it is still running.
const JOG_SEEN: f64 = 1.0;

impl Controller {
    pub fn jog(&mut self, dx: f64, dy: f64, feed: f64) {
        if self.free().is_ok() {
            self.manual.push_back(format!("$J=G91 G21 X{dx:.3} Y{dy:.3} F{feed:.0}"));
        }
    }

    /// Called every frame while the button is held: sends the jog to the machine in short pieces,
    /// and the distance sent stays at most `JOG_LEAD` seconds ahead of time. If the app freezes or the connection breaks
    /// the machine goes at most that much further. On release [`Controller::jog_release`] must be called.
    /// `dir` is a unit direction (e.g. (1, 0) for X+), `feed` in mm/min.
    pub fn jog_hold(&mut self, dir: (f64, f64), feed: f64) {
        if self.free().is_err() || !matches!(self.state(), Some(State::Idle | State::Jog)) && self.hold_jog.is_none() {
            return;
        }
        let now = self.now;
        self.last_hold_call = now;
        let (d, t0, sent) = match self.hold_jog {
            Some((d, t0, sent)) if d == dir => (d, t0, sent),
            Some(_) => {
                self.jog_release();
                return;
            }
            None => (dir, now, 0.0),
        };
        let speed = feed / 60.0;
        let mut sent_now = sent;
        let chunk = (speed * JOG_CHUNK).max(0.05);
        // If the distance sent has fallen behind, the machine stopped long ago: the gap is not sent in one go
        // (otherwise an interface that froze and came back would drive the machine far away at once).
        let t0 = t0.max(now - sent / speed.max(1e-9));
        let target = (now - t0 + JOG_LEAD) * speed;
        let norm = d.0.hypot(d.1).max(1e-9);
        while sent_now + chunk <= target + 1e-9 {
            self.jog(d.0 / norm * chunk, d.1 / norm * chunk, feed);
            sent_now += chunk;
        }
        self.hold_jog = Some((d, t0, sent_now));
    }

    /// Jogging from the keyboard. A key press moves one step; while held (`held`) it runs continuously and stops
    /// on release. A repeating key does not pile up steps.
    pub fn jog_key(&mut self, dir: (f64, f64), step: f64, feed: f64, held: bool) {
        if held || step == 0.0 { self.jog_hold(dir, feed) } else { self.jog(dir.0 * step, dir.1 * step, feed) }
    }

    /// Lets go of a held jog: queued pieces are deleted and grblHAL gets a jog cancel.
    pub fn jog_release(&mut self) {
        if self.hold_jog.take().is_some() {
            self.manual.retain(|l| !l.starts_with("$J="));
            self.cancel_jog();
        }
    }

    /// Ends every motion made by hand, also a single long step: nobody is looking at the machine.
    pub fn jog_end(&mut self) {
        let queued = self.manual.iter().any(|l| l.starts_with("$J="));
        // The report that says "Jog" can be on its way still
        if queued || self.hold_jog.is_some() || matches!(self.state(), Some(State::Jog)) || self.now - self.last_jog < JOG_SEEN {
            self.hold_jog = None;
            self.manual.retain(|l| !l.starts_with("$J="));
            self.cancel_jog();
        }
    }

    /// grblHAL throws away what it has not read yet when it gets a jog cancel, and never answers those lines.
    fn cancel_jog(&mut self) {
        self.realtime(rt::JOG_CANCEL);
        if self.inflight.iter().any(|f| f.sent == Sent::Jog) {
            self.jog_cancelled = Some(self.status_count);
        }
    }

    /// Once the machine is seen past the cancel, what is still unanswered was thrown away. Until then nothing new is sent, so that
    /// no later "ok" is counted for one of these lines.
    pub(super) fn forget_cancelled_jog(&mut self) {
        if self.jog_cancelled.is_some_and(|at| self.status_count > at + 1) && !matches!(self.state(), Some(State::Jog)) {
            self.inflight.retain(|f| f.sent != Sent::Jog);
            self.jog_cancelled = None;
        }
    }

    pub fn jog_holding(&self) -> bool {
        self.hold_jog.is_some()
    }
}
