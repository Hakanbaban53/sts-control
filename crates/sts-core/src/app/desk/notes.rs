//! What the pages say about the state of things, in words: the interface only picks the colour from the tone.

use super::Desk;
use crate::controller::Tone;
use crate::flash::Step;
use crate::remote::why_text;
use crate::{Update, t};

pub struct Note {
    pub text: String,
    pub tone: Tone,
}

impl Note {
    fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self { text: text.into(), tone }
    }
}

impl Desk {
    /// The unfinished job may have finished after all.
    pub fn unseen_note(&self) -> Option<Note> {
        let text = t!("The app was closed or not connected when it ended. The torch is where the job ends, so it has probably finished: look at the sheet.");
        self.finished_unseen().then(|| Note::new(Tone::Warn, text))
    }

    /// What the measured plate means for the open job.
    pub fn plate_note(&self) -> Option<Note> {
        let plate = self.plate.as_ref()?;
        if self.from_sd {
            return Some(Note::new(Tone::Quiet, t!("The open file was read from the card. Its placement is already applied, so the plate angle is not added.")));
        }
        (self.part_bounds.and_then(|b| plate.fits(&b)) == Some(true)).then(|| Note::new(Tone::Good, t!("The cut fits the plate.")))
    }

    pub fn pin_note(&self) -> &'static str {
        if self.set.pin.is_empty() {
            t!("With a PIN, settings, updates and typed commands are locked on this device. Cutting, jogging and STOP stay open.")
        } else if self.locked() {
            t!("Settings, updates and typed commands are locked. Cutting, jogging and STOP stay open.")
        } else {
            t!("Settings are open and lock again by themselves 10 minutes after the PIN was entered.")
        }
    }

    /// How the update over the network card stands. None while it is only a number ([`Desk::update_progress`]) or nothing is going on.
    pub fn update_note(&self) -> Option<Note> {
        Some(match self.ctl.as_ref()?.update()? {
            Update::Ready { version } => Note::new(Tone::Good, t!("The package is for this machine and its signature is valid: {}", version)),
            Update::Trying => Note::new(Tone::Move, t!("Trying the new version. The machine is restarting and will reconnect by itself.")),
            Update::Done { version } => Note::new(Tone::Good, t!("Updated: {}", version)),
            Update::Failed(why) => Note::new(Tone::Bad, why_text(why)),
            Update::Idle { .. } | Update::Receiving { .. } | Update::Writing(_) => return None,
        })
    }

    /// What is being sent or written, and how much of it (0..1).
    pub fn update_progress(&self) -> Option<(&'static str, f32)> {
        match self.ctl.as_ref()?.update()? {
            Update::Receiving { have, size } => Some((t!("Sending to the machine"), *have as f32 / (*size).max(1) as f32)),
            Update::Writing(percent) => Some((t!("Writing to the boards"), f32::from(*percent) / 100.0)),
            _ => None,
        }
    }

    /// Whether the chosen firmware file is for this machine.
    pub fn firmware_note(&self) -> Option<Note> {
        Some(match &self.firmware.as_ref()?.info.board {
            Some(b) => Note::new(Tone::Good, t!("Firmware for this machine: {}", b)),
            None => Note::new(Tone::Warn, t!("This file has no STS17 board name: it may be firmware for another machine.")),
        })
    }

    /// How loading the firmware over USB stands.
    pub fn flash_note(&self) -> Option<Note> {
        match &self.flasher.step {
            Step::WaitingDrive { .. } => Some(Note::new(Tone::Move, t!("Waiting for the board to appear as a USB drive. If it is not connected, plug it in while holding BOOTSEL."))),
            Step::Done { drive } => Some(Note::new(Tone::Good, t!("Loaded ({}). The board is restarting, reconnect in a few seconds.", drive))),
            Step::Failed(e) => Some(Note::new(Tone::Bad, e.as_str())),
            Step::Idle => None,
        }
    }
}
