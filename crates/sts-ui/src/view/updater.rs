//! New versions of the app on the System page. What is done and when is in `sts_core::updater` and `desk/upgrade.rs`.

use crate::app::StsApp;
use egui::Ui;

/// The interface in a browser comes from the machine, it has nothing to update.
#[cfg(target_arch = "wasm32")]
impl StsApp {
    pub fn newer_waits(&self) -> bool {
        false
    }
    pub fn version_card(&mut self, _: &mut Ui) {}
}

#[cfg(not(target_arch = "wasm32"))]
impl StsApp {
    /// There is a new version: its card goes to the top of the page.
    pub fn newer_waits(&self) -> bool {
        self.desk.updater.newer.is_some()
    }

    pub fn version_card(&mut self, ui: &mut Ui) {
        use crate::theme::*;
        use crate::widgets::{self as w, Btn, Tone, ic};
        use egui::RichText;
        use sts_core::rules::Act;
        use sts_core::t;
        use sts_core::updater::{Step, Version, ours};
        if !self.desk.updater.on() {
            return;
        }
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::DOWNLOAD_SIMPLE, t!("New versions"), |ui| {
            let (step, newer) = (self.desk.updater.step, self.desk.updater.newer.clone());
            let width = ui.available_width();
            // A trial has it in its number: 0.3.0-beta.1
            let version = |ui: &mut Ui, name: &str, v: &Version| {
                if v.pre.is_empty() {
                    return w::kv(ui, &pal, name, v.to_string());
                }
                w::row(ui, &pal, name, "", |ui| {
                    ui.label(RichText::new(v.to_string()).font(bold(14.0)).color(pal.text));
                    w::pill(ui, &pal, t!("Trial"), YELLOW);
                });
            };
            w::list(ui, |ui| {
                version(ui, t!("Installed version"), &ours());
                match (&newer, &self.desk.updater.looked) {
                    (Some(n), _) => version(ui, t!("New version"), &n.version),
                    (None, Some(at)) => w::kv(ui, &pal, t!("Nothing newer"), t!("asked at {}", at)),
                    _ => {}
                }
            });
            if let Some((why, page)) = newer.as_ref().and_then(|n| Some((n.file.as_ref().err()?, &n.page))) {
                w::note(ui, &pal, ic::INFO, BLUE, &t!("{} The packages are on this page: {}", why, page));
            }
            if let Some(f) = &self.desk.updater.fault {
                w::note(ui, &pal, ic::WARNING, YELLOW, f.text());
            }
            let trial = self.desk.set.trial_versions;
            match (step, newer.as_ref().and_then(|n| n.file.as_ref().ok())) {
                (Step::Loading, _) => {
                    let part = self.desk.updater.progress().unwrap_or(0.0);
                    w::kv(ui, &pal, t!("Downloading"), t!("{:.0}%", part * 100.0));
                    w::progress(ui, &pal, part, ORANGE);
                    if Btn::new(t!("Cancel")).width(width).show(ui, &pal).clicked() {
                        self.desk.updater.cancel();
                    }
                }
                (Step::Rest, Some((file, _))) => {
                    let label = t!("Download ({:.0} MB)", file.len as f64 / 1e6);
                    if Btn::new(&label).icon(ic::DOWNLOAD_SIMPLE).tone(Tone::Primary).size(width, 50.0).show(ui, &pal).clicked() {
                        self.desk.updater.load();
                    }
                }
                (Step::Ready, _) => {
                    self.lock_note(ui, Act::Upgrade);
                    let label = if cfg!(target_os = "android") { t!("Install") } else { t!("Install and reopen the app") };
                    if Btn::new(label).icon(ic::ARROW_CLOCKWISE).tone(Tone::Primary).size(width, 50.0).enabled(self.desk.can(Act::Upgrade)).show(ui, &pal).clicked() {
                        self.desk.install_version();
                    }
                }
                (Step::Installing | Step::Leaving, _) => w::hint(ui, &pal, t!("Installing. The machine cannot be moved until the app is open again.")),
                (Step::Looking, _) => w::hint(ui, &pal, t!("Looking for a new version")),
                (Step::Rest, None) => {
                    if Btn::new(t!("Look now")).icon(ic::ARROW_CLOCKWISE).width(width).show(ui, &pal).clicked() {
                        self.desk.updater.look(trial, true);
                    }
                }
            }
            // Can be long: below the button
            if let Some(n) = newer.as_ref().filter(|n| !n.notes.is_empty()) {
                egui::CollapsingHeader::new(t!("What is new")).id_salt("notes").show_unindented(ui, |ui| w::hint(ui, &pal, &n.notes));
            }
            w::list(ui, |ui| {
                w::switch_row(ui, &pal, &mut self.desk.set.look_for_versions, t!("Look for new versions"), t!("Once a day. Nothing is downloaded or installed without you."));
                w::switch_row(ui, &pal, &mut self.desk.set.trial_versions, t!("Trial versions too"), t!("They come earlier and can have faults"));
            });
            if trial != self.desk.set.trial_versions {
                self.desk.updater.look(!trial, true);
            }
        });
    }
}
