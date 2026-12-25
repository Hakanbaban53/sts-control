//! How locks look on screen. The rules themselves are in `sts_core::rules`.

use crate::app::StsApp;
use crate::theme::*;
use crate::widgets::{self as w, ic};
use egui::{RichText, Ui};
use sts_core::rules::{Act, Store, store};
use sts_core::t;

impl StsApp {
    /// Writes to the right of a card title where things are kept, and the lock if it is locked.
    pub fn store_tag(&self, act: Act) -> impl Fn(&mut Ui) + use<> {
        let pal = self.pal;
        let locked = self.desk.lock(act);
        let (text, hint) = match store(act) {
            Store::Board => (t!("On the board"), t!("Stored on the board, every connected device sees the same")),
            Store::Device => (t!("On this device"), t!("Stored only on this computer or phone")),
        };
        move |ui| {
            ui.label(RichText::new(text).size(12.5).color(pal.muted)).on_hover_text(hint);
            if let Some(l) = locked {
                ui.label(RichText::new(ic::LOCK_SIMPLE).size(15.0).color(pal.ink(YELLOW))).on_hover_text(l.text());
            }
        }
    }

    /// Turns off everything drawn after it in this card if `act` is locked, and says why.
    pub fn only_if(&self, ui: &mut Ui, act: Act) {
        self.lock_note(ui, act);
        if !self.desk.can(act) {
            ui.disable();
        }
    }

    /// Writes the reason if locked.
    pub fn lock_note(&self, ui: &mut Ui, act: Act) {
        if let Some(l) = self.desk.lock(act) {
            w::note(ui, &self.pal, ic::LOCK_SIMPLE, YELLOW, l.text());
        }
    }
}
