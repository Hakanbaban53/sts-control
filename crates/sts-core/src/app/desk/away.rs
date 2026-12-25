//! The app is not on the screen (a phone shows another app or is locked): the connection stays, but nothing moves that needs somebody looking.

use super::{Desk, Link};
use crate::controller::{Tone, UploadStage};
use crate::estimate::human;
use crate::grbl::State;
use crate::{Role, t};
use num_traits::ToPrimitive;

/// A lost connection is looked for this long (s); after that a phone may put the app to sleep.
const LOOK_FOR_S: f64 = 120.0;

/// What a phone shows of the machine while the app is not on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Banner {
    pub title: String,
    pub text: String,
    pub percent: Option<u8>,
}

impl Desk {
    /// The app leaves the screen. A motion by hand ends, a job sent line by line is paused: with nobody watching the torch must not burn.
    /// A job on the SD card goes on, but one that is still being written to the card does not start by itself.
    pub fn leave(&mut self) {
        log::info!(target: "app", "the app leaves the screen");
        self.jog_dir = None;
        self.away = true;
        if let Some(c) = self.ctl.as_mut() {
            c.wait = true;
            c.jog_end();
            self.cut_waits |= c.cut_after_upload(false);
        }
        self.halt();
        crate::applog::moved(false);
    }

    /// Pauses what this app moves; the pause can reach the board before the motion it is for.
    fn halt(&mut self) {
        let Some(c) = self.ctl.as_mut().filter(|c| c.link_error.is_none() && c.in_control() && !c.sd_running() && !c.uploading()) else { return };
        let moves = matches!(c.state(), Some(State::Run)) || c.status.as_ref().is_some_and(|s| s.torch);
        if moves || c.job_running() && !self.left && !matches!(c.state(), Some(State::Hold(_))) {
            c.hold();
            self.left = true;
        }
    }

    /// Takes the place of [`Desk::poll`] and [`Desk::tick`] after [`Desk::leave`]: keeps the connection, moves nothing.
    pub fn poll_away(&mut self, now: f64) {
        self.poll(now);
        self.halt();
        self.watch_call();
        self.watch_machine();
        // For a cable Android would ask the user, over whatever is on the screen now
        if matches!(self.link, Some(Link::Wifi(_))) {
            self.watch_link();
        }
    }

    /// Back on the screen: says why the machine stands.
    pub(super) fn watch_return(&mut self) {
        if std::mem::take(&mut self.away) {
            let waits = std::mem::take(&mut self.cut_waits);
            if let Some(c) = self.ctl.as_mut() {
                c.wait = false;
                if waits && c.uploading() {
                    c.cut_after_upload(true);
                } else if waits && c.upload.as_ref().is_some_and(|u| u.stage == UploadStage::Done) {
                    self.left_note(t!("The cut did not start because the app went to the background. Press Start to cut."));
                }
            }
            if std::mem::take(&mut self.left) {
                self.left_note(t!("The machine was paused because the app went to the background. Press Resume to go on."));
            }
        }
        if self.found_again && self.status().is_some() {
            self.found_again = false;
            if self.watching() {
                self.say(t!("Connected again. This device only watches until you take control."), Tone::Warn, 10.0);
            }
        }
    }

    fn left_note(&mut self, text: &str) {
        self.events.add(Tone::Warn, text);
        self.say(text, Tone::Warn, 10.0);
    }

    /// Notes when the machine was last heard: a connection that broke is looked for only for a while.
    pub(super) fn watch_contact(&mut self) {
        if self.ctl.is_none() {
            self.contact = None;
        } else if self.link_lost().is_none() && self.status().is_some() {
            self.contact = Some(self.now);
        }
    }

    /// None: not connected, there is nothing to stay awake for.
    pub fn banner(&self) -> Option<Banner> {
        let c = self.ctl.as_ref()?;
        self.contact.filter(|t| self.now - t < LOOK_FOR_S)?;
        let title = c.headline().0;
        if self.link_lost().is_some() {
            return Some(Banner { title, text: c.transport_name(), percent: None });
        }
        if let Some((name, part)) = self.progress() {
            let left = self.time_left().map(|s| format!(", ~{}", human(s))).unwrap_or_default();
            return Some(Banner { title, text: format!("{name}{left}"), percent: (part * 100.0).to_u8() });
        }
        let text = match c.role() {
            Some(Role::Other { name, .. }) => t!("{} has control", name),
            Some(Role::Free) => t!("Nobody has control").into(),
            _ => c.transport_name(),
        };
        Some(Banner { title, text, percent: None })
    }
}
