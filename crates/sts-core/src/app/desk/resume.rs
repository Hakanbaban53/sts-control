//! The unfinished job: its journal and going on from where it stopped.

use super::{Desk, ZERO_MOVED, file_name};
use crate::controller::JobState;
use crate::estimate::length;
use crate::grbl::State;
use crate::job::{self, Approach, Issue, Level};
use crate::journal::{Journal, fnv64};
use crate::rules::Act;
use crate::ymodem::JOB_FILE;
use crate::{P, Program, export, t};

/// Journal data of the running job.
#[derive(Clone, Debug, Default)]
pub struct Running {
    pub journal: Journal,
    pub written_at: f64,
    /// The SD job has really started on the board.
    pub started: bool,
    /// Part of it was cut while we were not connected: the trail has to catch up.
    pub behind: bool,
    /// The unfinished job there was when this one was started: still there if this one does not get to cut.
    pub before: Option<Journal>,
}

/// Path of the job journal. None in a browser.
pub fn journal_path() -> Option<std::path::PathBuf> {
    Some(crate::data_dir()?.join("job.txt"))
}

fn save_journal(j: &Journal) {
    if let Some(path) = journal_path() {
        let _ = crate::save_file(&path, j.to_text().as_bytes());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResumeUi {
    /// mm along the cutting path.
    pub d: f64,
}

impl Desk {
    pub(super) fn begin_journal(&mut self, name: &str, from: f64, sd: bool) {
        let (file, hash) = self.source.clone().unwrap_or_default();
        let journal = Journal {
            file,
            hash,
            job: name.into(),
            cut_mm: from,
            end: self.program.as_ref().map(Program::end),
            plate: self.plate_pts.clone(),
            zero: self.wco.map(|w| P::new(w[0], w[1])),
            part: self.part_t,
            marks: Some(self.set.mark_cut),
            sd,
            ..Default::default()
        };
        self.running_job = Some(Running { journal, written_at: f64::NEG_INFINITY, started: false, behind: false, before: self.pending.take() });
    }

    /// Opens the resume dialog at the cut point closest to the torch.
    pub fn resume_here(&mut self) {
        self.resume = Some(ResumeUi { d: self.nearest_cut().unwrap_or(0.0) });
    }

    /// The place on the cutting path (mm) closest to the torch.
    pub fn nearest_cut(&self) -> Option<f64> {
        self.tool_pos().and_then(|p| self.cut_ix.nearest(p)).map(|(d, _)| d)
    }

    /// The unfinished job while nothing runs: name and how much of it was cut.
    pub fn unfinished(&self) -> Option<(String, String)> {
        let j = self.pending.as_ref().filter(|_| !self.running())?;
        let done = if self.is_open(j) { format!("{} / {}", length(j.cut_mm), length(self.cut_ix.total())) } else { length(j.cut_mm) };
        Some((file_name(&j.file), done))
    }

    /// The open file is the one the unfinished job was cut from.
    pub(super) fn is_open(&self, j: &Journal) -> bool {
        self.source.as_ref().is_some_and(|(_, h)| *h == j.hash) && self.cut_ix.total() > 0.0
    }

    /// The app lost sight of a job on the SD card (cable, closed app) and the torch is where the job ends: it most likely finished.
    pub fn finished_unseen(&self) -> bool {
        let end = self.pending.as_ref().and_then(|j| j.end);
        matches!(self.state(), Some(State::Idle)) && end.zip(self.tool_pos()).is_some_and(|(e, p)| e.dist(p) < 0.1)
    }

    /// We are back while the machine is still cutting our job from the SD card, connected again or the app opened again: goes on following it.
    fn find_again(&mut self) {
        let Some(file) = self.ctl.as_ref().and_then(|c| c.sd_job.as_ref()).filter(|j| !j.done && !j.mine && j.seen_running).map(|j| j.name().to_string()) else { return };
        let same = |j: &Journal| j.sd && (file == JOB_FILE || file.eq_ignore_ascii_case(&j.job));
        if self.running_job.is_none()
            && let Some(journal) = self.pending.take_if(|j| same(j) && j.end.is_some())
        {
            if self.source.is_none() || self.is_open(&journal) {
                self.show(&journal);
            }
            self.running_job = Some(Running { journal, written_at: f64::NEG_INFINITY, started: true, behind: true, before: None });
        }
        if let Some(r) = self.running_job.as_ref().filter(|r| same(&r.journal))
            && let Some(j) = self.ctl.as_mut().and_then(|c| c.sd_job.as_mut())
        {
            j.mine = true;
            self.job_name.clone_from(&r.journal.job);
        }
    }

    /// The connection broke, or the app closed, while this device was sending the lines. The board cut the ones it had already taken,
    /// so the place is further on than the last report said: where the torch came to rest.
    fn catch_up(&mut self) {
        let still = matches!(self.state(), Some(State::Idle | State::Alarm | State::Hold(0))) && self.link_lost().is_none();
        let Some(at) = self.tool_pos().filter(|_| still && !self.zero_lost && !self.running()) else { return };
        let Some(j) = self.pending.as_ref().filter(|j| !j.sd && !j.unseen && j.end.is_some() && self.is_open(j)) else { return };
        let ended = j.end.is_some_and(|e| e.dist(at) < 0.1);
        let reached = if ended { Some(self.cut_ix.total()) } else { self.cut_ix.follow(at, j.cut_mm) };
        let Some(j) = self.pending.as_mut() else { return };
        j.unseen = true;
        j.cut_mm = reached.unwrap_or(j.cut_mm);
        j.end = j.end.filter(|_| ended);
        save_journal(j);
        if reached.is_some() {
            self.trail.go_on(self.program.as_ref().map(|p| (p, &self.cut_ix)), j.cut_mm);
        }
    }

    /// Updates the journal and writes it to disk at most once a second.
    pub(super) fn update_journal(&mut self) {
        self.find_again();
        self.catch_up();
        let Some(c) = self.ctl.as_ref() else { return };
        let Some(r) = self.running_job.as_mut() else { return };
        let mut finished = false;
        if r.journal.sd && !r.started && c.sd_job.is_none() && !c.uploading() {
            // The upload failed or was cancelled: the cut never started, there is no interrupted job but the one from before
            self.drop_journal();
            self.pending = self.running_job.take().and_then(|r| r.before);
            self.pending.iter().for_each(save_journal);
            return;
        }
        if r.journal.sd {
            r.started |= c.sd_job.is_some();
            if r.started && c.sd_job.is_none() && matches!(c.state(), Some(State::Idle)) {
                finished = true; // the board is idle after reconnecting: the job ended or stopped while we were away, the user should look
            }
            if let Some(j) = &c.sd_job {
                finished = j.done;
                r.journal.end = r.journal.end.filter(|_| !j.done);
                if j.done && !j.stopped && j.percent >= 100.0 {
                    r.journal.done = true;
                }
            }
        } else if let Some(job) = &c.job {
            finished = job.state != JobState::Running;
            // With the cable out the board goes on with the lines it already has: that end is not seen
            r.journal.end = r.journal.end.filter(|_| !finished || c.link_error.is_some());
            r.journal.done = job.state == JobState::Done;
        }
        let open = self.source.as_ref().is_some_and(|(_, h)| *h == r.journal.hash);
        if let Some(st) = c.status.as_ref().filter(|st| open && (st.torch || matches!(st.state, State::Run))) {
            r.journal.seen(&self.cut_ix, st.wpos(), st.torch);
            if st.torch && std::mem::take(&mut r.behind) {
                self.trail.go_on(self.program.as_ref().map(|p| (p, &self.cut_ix)), r.journal.cut_mm);
            }
        }
        if finished || self.now - r.written_at >= 1.0 {
            r.written_at = self.now;
            save_journal(&r.journal);
        }
        if finished {
            if r.journal.done {
                self.set.total.jobs += 1;
                self.set.consumable.jobs += 1;
            } else {
                self.pending = Some(r.journal.clone());
            }
            self.running_job = None;
        }
    }

    /// Back to the unfinished job: if the file is open (same digest) restore placement and plate, and open the resume dialog.
    pub fn continue_pending(&mut self) {
        let Some(j) = self.pending.clone() else { return };
        if !self.show(&j) {
            let files = self.ctl.as_ref().and_then(|c| c.sd_files.as_ref());
            if let Some(path) = files.and_then(|f| f.iter().find(|f| f.name().eq_ignore_ascii_case(&j.file))).map(|f| f.path.clone()) {
                self.sd_preview(&path);
                self.sd_then_resume = true;
                return;
            }
            self.warn(t!("Open the same file first: {}", j.file));
            return;
        }
        self.catch_up();
        self.resume = Some(ResumeUi { d: self.pending.as_ref().map_or(j.cut_mm, |j| j.cut_mm) });
    }

    /// How far the job zero was moved since the unfinished job was cut. None if it was not, or if the board has lost its position since:
    /// then the zero had to be set again.
    pub fn zero_moved(&self) -> Option<P> {
        let (old, now) = (self.pending.as_ref()?.zero?, self.wco?);
        let by = P::new(now[0] - old.x, now[1] - old.y);
        let measured_again = self.plate_retaken && self.active_plate().is_some();
        (by.x.hypot(by.y) > ZERO_MOVED && !measured_again).then_some(by)
    }

    /// What to know before going on with an unfinished job.
    pub fn resume_notes(&self) -> Vec<Issue> {
        let moved = self
            .zero_moved()
            .map(|by| t!("The work zero was moved by X {:.1}, Y {:.1} mm since this job was cut: the rest is cut that far off. If that was not on purpose, put the old zero back.", by.x, by.y));
        let unseen = self
            .pending
            .as_ref()
            .filter(|j| j.unseen)
            .map(|_| t!("The connection broke during this cut and the machine went on with the lines it already had. Check on the sheet where the cut really ends before going on.").to_string());
        self.zero_notes().into_iter().chain(moved.into_iter().chain(unseen).map(|text| Issue { level: Level::Warn, text })).collect()
    }

    /// Back to the zero the unfinished job was cut with.
    pub fn zero_back(&mut self) {
        if self.can(Act::Move)
            && self.zero_moved().is_some()
            && let Some(old) = self.pending.as_ref().and_then(|j| j.zero)
            && let Some(c) = self.ctl.as_mut()
        {
            c.set_zero(old);
        }
    }

    /// The board restarted: machine coordinates from before mean nothing now.
    pub(super) fn position_lost(&mut self) {
        self.zero_lost = true;
        self.trail.position_lost();
        if let Some(j) = self.pending.as_mut().filter(|j| j.zero.is_some()) {
            j.zero = None;
            save_journal(j);
        }
        if let Some(r) = self.running_job.as_mut() {
            r.journal.zero = None;
            if let Some(j) = r.before.as_mut() {
                j.zero = None;
            }
        }
    }

    /// The job zero was set again after the board lost its position: the rest of the unfinished job is cut with it, also after the app is closed.
    pub(super) fn position_found(&mut self, zero: Option<P>) {
        self.zero_lost = false;
        if let Some(j) = self.pending.as_mut() {
            j.zero = zero;
            save_journal(j);
        }
    }

    /// Puts the job of the journal on screen, placed as it was cut.
    pub(super) fn show(&mut self, j: &Journal) -> bool {
        if !self.is_open(j)
            && let Some(b) = std::fs::read(&j.file).ok().filter(|b| fnv64(b) == j.hash)
        {
            self.load(&file_name(&j.file), &b);
            self.source = Some((j.file.clone(), j.hash));
        }
        let open = self.is_open(j);
        if open {
            self.part_t = j.part;
            self.set.mark_cut = j.marks.unwrap_or(self.set.mark_cut);
            if !self.plate_retaken {
                self.plate_pts = j.plate.clone();
            }
            self.apply_plate();
        }
        open
    }

    /// The user does not want to go on with the unfinished job: its stopped line goes too, it would offer the same.
    pub(super) fn forget_pending(&mut self) {
        if let Some(c) = self.ctl.as_mut() {
            c.clear_stopped();
        }
        self.drop_journal();
    }

    fn drop_journal(&mut self) {
        self.pending = None;
        if let Some(p) = journal_path() {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Resume where it stopped: from `d` mm along the cutting path.
    pub fn start_resume(&mut self, d: f64) {
        let Some(program) = self.program.clone() else { return };
        let approach = if self.set.resume_along_path { Approach::AlongPath } else { Approach::Direct };
        match job::resume(&program, d, approach, self.set.mark_cut) {
            Some(r) => {
                let lines = export::to_grbl(&r, &self.opts());
                let total = r.stats().travel_mm(self.set.mark_cut);
                let name = t!("{} (from {:.0} mm)", program.name, d);
                self.dry_run = false;
                self.cut(&name, lines, d, total);
                self.resume = None;
            }
            None => self.warn(t!("Nothing left to cut after this point")),
        }
    }
}
