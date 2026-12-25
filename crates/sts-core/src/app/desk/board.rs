//! The board itself: its settings and their backup, the operator PIN, its firmware and what it reports by itself.

use super::cut::{frozen, zero_lost};
use super::{Confirm, Desk, Link, ZERO_MOVED};
use crate::backup::{self, Change};
use crate::controller::UploadStage;
use crate::estimate::Limits;
use crate::grbl::{self, State};
use crate::job::MachineInfo;
use crate::rules::Act;
use crate::{P, Update, lock as pin, t};

impl Desk {
    pub(super) fn watch_flash(&mut self) {
        use crate::flash::Step;
        let Some(fw) = &self.firmware else { return };
        let before = self.flasher.step.clone();
        self.flasher.poll(fw);
        if before == self.flasher.step {
            return;
        }
        match self.flasher.step.clone() {
            Step::Done { .. } => self.ok(t!("Firmware loaded, the board is restarting")),
            Step::Failed(e) => self.fail(e),
            _ => {}
        }
    }

    /// Installs the selected UF2: puts the board in update mode and copies the file when its drive shows up.
    pub fn flash(&mut self) {
        // If the board is not connected the user plugs it in with BOOTSEL; the drive is awaited
        match self.ctl.as_mut().map_or(Ok(()), |c| c.enter_bootloader()) {
            Ok(()) => {
                self.flasher.start();
                if self.link != Some(Link::Virtual) {
                    self.close_link(); // the board drops off USB, so close the connection ourselves
                }
            }
            Err(e) => self.fail(e),
        }
    }

    pub fn locked(&self) -> bool {
        !self.set.pin.is_empty() && self.now >= self.open_until
    }

    /// Sets the PIN (an empty one removes it). Not possible while locked.
    pub fn set_pin(&mut self, pin: &str) -> bool {
        if self.refused(Act::Prefs) {
            return false;
        }
        if pin.is_empty() {
            self.set.pin.clear();
            self.ok(t!("Operator PIN removed"));
        } else if pin::valid(pin) {
            self.set.pin = pin::seal(pin);
            self.open_until = self.now + pin::OPEN_S;
            self.ok(t!("Operator PIN set"));
        } else {
            self.warn(t!("The PIN has 4 to 8 digits"));
            return false;
        }
        true
    }

    pub fn unlock(&mut self, pin: &str) -> bool {
        let ok = pin::opens(&self.set.pin, pin);
        if ok {
            self.open_until = self.now + pin::OPEN_S;
            self.ok(t!("Settings are open for 10 minutes"));
        } else {
            self.fail(t!("Wrong PIN"));
        }
        ok
    }

    pub fn lock_now(&mut self) {
        self.open_until = 0.0;
        self.edits.clear();
    }

    /// Returns whether it was sent.
    pub fn write_setting(&mut self, k: u32, v: &str) -> bool {
        if !self.fits(k, v) {
            return false;
        }
        let Some(c) = self.ctl.as_mut().filter(|c| c.settings.contains_key(&k)) else { return false };
        let now = c.settings[&k].clone();
        let sent = c.write_setting(k, v);
        if sent {
            self.edits.remove(&k);
            self.writing.push(Change { key: k, now, new: v.trim().into() });
        }
        sent
    }

    fn fits(&mut self, k: u32, v: &str) -> bool {
        let ok = grbl::setting_fits(k, v);
        if !ok {
            self.fail(t!("{} must be a number above 0, not {}", grbl::setting_info(k).unwrap_or_default().0, v.trim()));
        }
        ok
    }

    /// Corrects the steps/mm of X (0) or Y (1) from a move that was measured with a ruler.
    pub fn calibrate(&mut self, axis: u32, told: f64, measured: f64) -> bool {
        let old = self.ctl.as_ref().and_then(|c| grbl::positive(&c.settings, 100 + axis));
        let Some(new) = old.and_then(|s| grbl::calibrated(s, told, measured)) else { return false };
        self.write_setting(100 + axis, &format!("{new:.3}"))
    }

    /// Pins of the board in the order of their numbers: number, job and, for an input, whether its wire is at GND now.
    pub fn pins(&self) -> Vec<(u8, String, Option<bool>)> {
        let Some(c) = &self.ctl else { return Vec::new() };
        let active = c.status.as_ref().map_or("", |s| &s.pins);
        let mut v: Vec<_> = c.pins.iter().filter_map(|(gp, name)| Some((*gp, grbl::pin_job(name)?, grbl::pin_at_gnd(name, active)))).collect();
        v.sort_by_key(|p| p.0);
        v
    }

    /// File name and content of the backup; None until the settings have been read.
    pub fn backup(&self) -> Option<(String, String)> {
        let c = self.ctl.as_ref().filter(|c| !c.settings.is_empty())?;
        let date = crate::events::today();
        Some((backup::file_name(&date), backup::to_text(c.board.as_deref().unwrap_or("STS17"), &date, &c.settings)))
    }

    pub(super) fn open_backup(&mut self, file: &backup::Values) {
        if self.refused(Act::BoardSettings) {
            return;
        }
        let board = self.ctl.as_ref().map(|c| c.settings.clone()).unwrap_or_default();
        if board.is_empty() {
            return self.warn(t!("Reading settings"));
        }
        let changes = backup::changes(&board, file);
        if !changes.iter().all(|x| self.fits(x.key, &x.new)) {
            return;
        }
        if changes.is_empty() {
            return self.ok(t!("The board already has the settings in this backup"));
        }
        self.restore = Some(changes);
    }

    /// Writes the differences the user confirmed.
    pub fn restore_now(&mut self) {
        let Some(changes) = self.restore.take() else { return };
        if self.refused(Act::BoardSettings) {
            return;
        }
        let Some(c) = self.ctl.as_mut() else { return };
        changes.iter().for_each(|x| {
            c.send(&format!("${}={}", x.key, x.new));
        });
        c.send("$$");
        c.send("$I");
        self.edits.clear();
        self.writing = changes;
    }

    /// Believes the board, not the lines that were sent: says which settings it did not take.
    pub(super) fn watch_writing(&mut self) {
        let Some(c) = self.ctl.as_ref().filter(|c| !self.writing.is_empty() && c.settled()) else { return };
        let wanted = self.writing.iter().map(|x| (x.key, x.new.clone())).collect();
        let left: Vec<String> = backup::changes(&c.settings, &wanted).iter().map(|x| format!("${}", x.key)).collect();
        match (left.as_slice(), std::mem::take(&mut self.writing).as_slice()) {
            ([], [x]) => self.ok(t!("${} = {} written to the board", x.key, x.new)),
            ([], all) => self.ok(t!("Settings restored from the backup: {}", all.len())),
            (left, _) => self.alert(t!("The board did not take these settings: {}", left.join(", "))),
        }
    }

    /// Limits read from the machine; defaults while disconnected.
    pub(super) fn machine_limits(&self) -> (MachineInfo, Limits) {
        self.ctl.as_ref().map(|c| (MachineInfo::from_settings(&c.settings), Limits::from_settings(&c.settings))).unwrap_or_default()
    }

    /// Events from the board: file read, upload finished, command refused, zero changed, restarted.
    pub(super) fn watch_machine(&mut self) {
        self.watch_control();
        let Some(c) = self.ctl.as_mut() else { return };
        c.sd_probe();
        let read = c.sd_text.take();
        let uploading = c.uploading();
        let ended = (self.was_uploading && !uploading).then(|| c.upload.as_ref().map(|u| (u.name.clone(), u.stage.clone()))).flatten();
        self.was_uploading = uploading;
        let error = (c.error_count > self.seen_errors).then(|| c.last_error.clone().map(|e| e.0).unwrap_or_default());
        self.seen_errors = c.error_count;
        let sd_error = c.sd_error.is_some();
        let head_fault = c.head_fault.take();
        let was_frozen = std::mem::take(&mut c.was_frozen);
        let defaults_loaded = std::mem::take(&mut c.defaults_loaded);
        let idle = matches!(c.state(), Some(State::Idle | State::Alarm));
        let (wco, mpos, lost) = (c.status.as_ref().and_then(|s| s.wco), c.status.as_ref().map(|s| s.mpos), c.link_error.is_some());

        if defaults_loaded {
            self.alert(t!("The board started with its default settings: its memory was empty or could not be read. Load your settings backup, or check steps/mm before cutting."));
        }
        if was_frozen {
            self.position_lost();
            self.plate_reset();
            self.alert(frozen());
        }
        if let Some(n) = head_fault {
            self.alert(t!("Head board: {}", crate::grbl::head_fault(n)));
        }
        if let Some((path, text)) = read {
            self.open_from_sd(path, text);
        }
        if let Some((name, stage)) = ended {
            match stage {
                UploadStage::Done if self.upload_is_current => {
                    self.sd_match = Some(format!("/{name}"));
                    self.sd_ours = true;
                }
                UploadStage::Failed(e) => self.fail(t!("{} could not be uploaded to the card: {}", self.sd_label(&name), e)),
                _ => {}
            }
        } else if let Some(e) = error
            && !(sd_error && self.sd_shown)
        {
            // SD errors are already shown on the SD tab
            self.fail(t!("The board refused: {}", e));
        }
        if lost {
            return;
        }
        let mut restarted = false;
        if let (Some(old), Some(m)) = (self.lost_at, mpos) {
            self.lost_at = None;
            restarted = m == [0.0; 3] && old[0].hypot(old[1]) > 1.0;
        }
        if let Some(w) = wco {
            match self.wco {
                Some(o) if (o[0] - w[0]).hypot(o[1] - w[1]) > ZERO_MOVED => {
                    if self.zero_lost {
                        self.position_found(Some(P::new(w[0], w[1])));
                    }
                    self.trail.shift(P::new(o[0] - w[0], o[1] - w[1]));
                    let old = self.pending.clone().filter(|j| self.resume.is_some() && j.zero.is_some_and(|z| (z.x - w[0]).hypot(z.y - w[1]) <= ZERO_MOVED));
                    if let Some(j) = old {
                        // The old zero was put back: the plate points of the job are right again
                        self.plate_retaken = false;
                        self.show(&j);
                    } else if !self.plate_pts.is_empty() {
                        self.plate_reset();
                        self.warn(t!("Zero changed: plate points were cleared, take them again"));
                    }
                }
                // The app was closed too: the zero of the unfinished job was already lost, or the torch is said to be at exactly 0 of the machine
                None => restarted |= self.pending.as_ref().is_some_and(|j| j.zero.is_none() || mpos == Some([0.0; 3]) && idle),
                Some(_) => {}
            }
            self.wco = Some(w);
        }
        if restarted && !self.zero_lost {
            self.position_lost();
            self.plate_reset();
            self.alert(zero_lost());
        }
        // The question before a cut says it again, and once the cut runs it is too late
        let asked = self.confirm_start || self.resume.is_some() || matches!(self.confirm, Some(Confirm::Run(_)));
        if (asked || self.running()) && self.msg.as_ref().is_some_and(|m| [zero_lost(), frozen()].contains(&m.text.as_str())) {
            self.msg = None;
        }
    }

    /// The cards are not from the same package. A card that is not updated with packages reports nothing and is not compared.
    pub(super) fn versions_differ(&self) -> bool {
        let Some(c) = &self.ctl else { return false };
        match (c.update(), &c.parts) {
            (Some(Update::Idle { version } | Update::Done { version }), Some(p)) => [&p.package, &p.head_package].into_iter().flatten().any(|v| v != version),
            _ => false,
        }
    }
}
