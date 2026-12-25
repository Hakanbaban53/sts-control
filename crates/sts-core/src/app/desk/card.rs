//! The SD card.

use super::{Confirm, Desk, ResumeUi, file_name};
use crate::journal::fnv64;
use crate::ymodem::JOB_FILE;
use crate::{Controller, export, t};

impl Desk {
    /// Whether an SD card is in and readable.
    pub fn sd_ready(&self) -> bool {
        self.ctl.as_ref().is_some_and(Controller::sd_ready)
    }

    /// Name shown for a file on the card: the job's own name for the temporary file.
    pub fn sd_label(&self, file: &str) -> String {
        match file.trim_start_matches('/') {
            JOB_FILE if self.ctl.as_ref().is_some_and(|c| c.uploading() || c.sd_job.as_ref().is_none_or(|j| j.mine)) => self.job_name.clone(),
            JOB_FILE => self.running_job.as_ref().map_or(t!("Cut").into(), |r| r.journal.job.clone()), // we have reconnected, or it is another device's job
            f => f.to_string(),
        }
    }

    /// Name of the open job on the SD card.
    pub fn sd_target(&self) -> Option<String> {
        self.program.as_ref().map(|p| crate::ymodem::sd_name(&p.name))
    }

    /// Uploads the open job (placement and plate alignment applied) to the SD card without cutting.
    pub fn sd_upload_open(&mut self) {
        let Some(name) = self.sd_target() else { return };
        let text = self.lines.join("\n") + "\n";
        let Some(c) = self.ctl.as_mut() else { return };
        match c.sd_upload(&name, text.as_bytes(), false) {
            Ok(()) => {
                self.upload_is_current = true;
                self.sd_sel = Some(format!("/{name}"));
            }
            Err(e) => self.fail(e),
        }
    }

    /// Reads the file on the card and opens it in the preview (does not cut).
    pub fn sd_preview(&mut self, path: &str) {
        self.sd_then_cut = None;
        self.sd_then_resume = false;
        if let Some(c) = self.ctl.as_mut()
            && let Err(e) = c.sd_read(path)
        {
            self.warn(e);
        }
    }

    /// To cut the file on the card: no confirmation is asked before what will be cut is seen; if it has not been read it is read first.
    pub fn sd_cut(&mut self, path: &str) {
        if self.sd_match.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(path)) {
            self.confirm = Some(Confirm::Run(path.into()));
        } else {
            self.sd_preview(path);
            self.sd_then_cut = Some(path.into());
        }
    }

    pub(super) fn open_from_sd(&mut self, path: String, text: String) {
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let burnt = self.trail.segments().last().and_then(|s| s.last()).copied();
        if !self.load(&name, text.as_bytes()) {
            (self.sd_then_cut, self.sd_then_resume) = (None, false);
            return;
        }
        self.source = Some((name.clone(), fnv64(text.as_bytes())));
        self.from_sd = true;
        self.sd_ours = text.starts_with(export::OURS);
        self.rebuild();
        self.refit = true;
        if self.sd_then_cut.take().is_some_and(|p| p == path) {
            self.confirm = Some(Confirm::Run(path.clone()));
        }
        self.sd_match = Some(path);
        self.ok(t!("{} read from the card, shown in the preview", name));
        if std::mem::take(&mut self.sd_then_resume)
            && let Some(j) = self.pending.clone().filter(|j| self.is_open(j))
        {
            // Without the file the journal could not be followed, but where the torch last burnt was seen
            let seen = burnt.and_then(|p| self.cut_ix.nearest(p)).filter(|(_, away)| *away < 1.0).map_or(0.0, |(d, _)| d);
            self.show(&j);
            self.resume = Some(ResumeUi { d: j.cut_mm.max(seen) });
        }
    }

    /// Does what was confirmed.
    pub fn confirmed(&mut self, ask: Confirm) {
        if let Confirm::Run(f) = &ask {
            if self.sd_match.as_deref().is_none_or(|m| !m.eq_ignore_ascii_case(f)) {
                return self.sd_cut(f);
            }
            if self.unfit() {
                return;
            }
            self.dry_run = false;
            // A file from another program is not run as it is, because the board may read it differently from the preview: M7 does not fire the torch,
            // there is no pierce delay, and if it does not give its start it cuts from wherever the torch stands. The converted one is cut
            if !self.sd_ours {
                return self.start_job();
            }
        }
        if ask == Confirm::Forget {
            return self.forget_pending();
        }
        let Some(c) = self.ctl.as_mut() else { return };
        let r = match &ask {
            Confirm::Run(f) => c.sd_run(f),
            Confirm::Delete(f) => c.sd_delete(f),
            Confirm::Overwrite(_) => return self.sd_upload_open(),
            Confirm::Forget => return,
        };
        match (r, ask) {
            (Err(e), _) => self.fail(e),
            (Ok(()), Confirm::Run(f)) => self.started(&file_name(&f), 0.0, true),
            (Ok(()), _) => self.sd_sel = None,
        }
    }
}
