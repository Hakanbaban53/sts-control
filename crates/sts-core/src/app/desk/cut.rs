//! Cutting: the checks before it, starting and how far it is.

use super::{Desk, file_name};
use crate::controller::JobState;
use crate::job::{self, Issue, Level};
use crate::ymodem::JOB_FILE;
use crate::{ExportOptions, export, t};
use num_traits::ToPrimitive;

pub(super) fn zero_lost() -> &'static str {
    t!("The board restarted and does not know its position. Set the work zero again before cutting.")
}

pub(super) fn frozen() -> &'static str {
    t!("The main board was frozen and restarted by itself. The position was reset: set the job zero again before cutting.")
}

impl Desk {
    pub fn running(&self) -> bool {
        self.link_lost().is_none() && self.ctl.as_ref().is_some_and(|c| c.job_running() || c.sd_running() || c.uploading())
    }

    /// A cut (or its dry run) is running, not an upload or a frame.
    pub fn cutting(&self) -> bool {
        let Some(c) = self.ctl.as_ref().filter(|c| c.link_error.is_none()) else { return false };
        c.sd_running() || c.job.as_ref().is_some_and(|j| j.state == JobState::Running && j.name == self.job_name)
    }

    /// This app is sending the job line by line: it goes on only while the app runs.
    pub fn streaming(&self) -> bool {
        self.link_lost().is_none() && self.ctl.as_ref().is_some_and(|c| c.in_control() && c.job_running())
    }

    /// How much of the whole job on screen is cut (0..1), also after a resume. The board only knows how much of the file it was given it has read.
    pub fn done(&self) -> Option<f32> {
        let r = self.running_job.as_ref().filter(|r| self.is_open(&r.journal))?;
        (r.journal.cut_mm / self.cut_ix.total()).to_f32()
    }

    /// Seconds left in the running cut. None if what is being cut is not the job on screen (a file started from another device).
    pub fn time_left(&self) -> Option<f64> {
        let c = self.ctl.as_ref().filter(|_| self.cutting())?;
        let ours = self.done();
        let done: f64 = match c.sd_job.as_ref().filter(|_| c.sd_running()) {
            _ if ours.is_some() => ours?.into(),
            Some(j) => {
                if !(j.mine && j.name().trim_start_matches('/') == JOB_FILE || self.sd_match.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(&j.name))) {
                    return None;
                }
                j.progress().into()
            }
            None => c.job.as_ref()?.progress().into(),
        };
        self.est.map(|e| e.total_s * (1.0 - done))
    }

    /// Which pierce the torch is at and how many there are, from its place on the path.
    pub fn pierce_now(&self) -> Option<(usize, usize)> {
        self.time_left()?;
        let d = self.running_job.as_ref().map(|r| r.journal.cut_mm).or_else(|| self.nearest_cut())?;
        Some((self.cut_ix.contour_of(d) + 1, self.cut_ix.contour_starts().len()))
    }

    pub fn blocking_issue(&self) -> bool {
        self.issues.iter().any(|i| i.level == Level::Error)
    }

    /// The check found an error: nothing is cut, whichever way it was started.
    pub(super) fn unfit(&mut self) -> bool {
        let why = self.issues.iter().find(|i| i.level == Level::Error).map(|i| i.text.clone());
        if let Some(text) = why.clone() {
            self.fail(text);
        }
        why.is_some()
    }

    pub fn start_job(&mut self) {
        let Some(program) = self.program.clone() else { return };
        let opts = ExportOptions { dry_run: self.dry_run, ..self.opts() };
        let lines = export::to_grbl(&program, &opts);
        let total = self.stats.travel_mm(self.set.mark_cut);
        let name = if self.dry_run { t!("{} (dry)", program.name) } else { program.name.clone() };
        self.cut(&name, lines, 0.0, total);
        self.upload_is_current = true;
    }

    /// Starts the job: with an SD card in it is written to the card and cut from there (goes on even if the app closes), otherwise line by line.
    /// `from`: where on the cutting path it starts (mm).
    pub(super) fn cut(&mut self, name: &str, lines: Vec<String>, from: f64, total: f64) {
        if self.unfit() {
            return;
        }
        let use_sd = self.use_sd;
        let count = lines.len();
        let Some(c) = self.ctl.as_mut() else { return };
        let sd = match c.cut(name, lines, total, use_sd) {
            Ok(sd) => sd,
            Err(e) => return self.fail(e),
        };
        log::info!(target: "app", "cut: {name}, {count} lines {}, {total:.0} mm", if sd { "over the SD card" } else { "line by line" });
        self.started(name, from, sd);
    }

    /// The job on screen started, from `from` mm along its path.
    pub(super) fn started(&mut self, name: &str, from: f64, sd: bool) {
        self.trail.go_on(self.program.as_ref().map(|p| (p, &self.cut_ix)), from);
        self.job_name = name.into();
        // What the machine was told to cut, and with which values
        log::info!(target: "app", "job: {name} from {from:.1} mm, file {:?}, dry run {}, placement {:?}, plate {:?}", self.source.as_ref().map(|s| (file_name(&s.0), s.1)), self.dry_run, self.part_t, self.active_plate());
        log::info!(target: "app", "job: {:?}, {:?}, {:?}", self.opts(), self.values, self.stats);
        for i in self.start_notes() {
            log::info!(target: "app", "job: {:?}: {}", i.level, i.text);
        }
        if !self.dry_run {
            self.begin_journal(name, from, sd);
        }
    }

    /// What to know before anything is cut.
    pub fn zero_notes(&self) -> Vec<Issue> {
        // Plate points taken since then replace the zero
        let lost = self.zero_lost && self.status().is_some() && !(self.plate_retaken && self.active_plate().is_some());
        lost.then(|| Issue { level: Level::Warn, text: zero_lost().into() }).into_iter().collect()
    }

    /// What to know before pressing "Start": the check of the file, an unfinished job, where the lines come from.
    pub fn start_notes(&self) -> Vec<Issue> {
        let mut v = self.zero_notes();
        v.extend(self.issues.iter().cloned());
        let mut add = |level, text: String| v.push(Issue { level, text });
        if !self.dry_run
            && self.pending.as_ref().is_some_and(|j| self.is_open(j))
            && let Some((_, done)) = self.unfinished()
        {
            add(Level::Warn, t!("This job was stopped halfway ({}). It will start again from the beginning; to go on, cancel and choose Continue.", done));
        }
        if !(self.sd_ready() && self.use_sd) {
            add(
                Level::Info,
                t!(
                    "The SD card is not used, this device will send the lines. If the connection drops, the machine only cuts the lines it already has. If another device takes control, the job stops."
                )
                .into(),
            );
        }
        if self.blocking_issue() {
            add(Level::Error, t!("Cutting does not start until the red warning is fixed.").into());
        }
        v
    }

    /// Name and progress (0..1) of the running work: writing to the card, cutting from the SD card, or a job sent line by line.
    pub fn progress(&self) -> Option<(String, f32)> {
        let c = self.ctl.as_ref()?;
        if let Some(u) = c.upload.as_ref().filter(|_| c.uploading()) {
            Some((t!("Writing to SD card: {}", self.sd_label(&u.name)), u.progress()))
        } else if let Some(j) = c.sd_job.as_ref().filter(|_| c.sd_running()) {
            Some((t!("From SD card: {}", self.sd_label(j.name())), self.done().unwrap_or(j.progress())))
        } else {
            c.job.as_ref().filter(|j| j.state == JobState::Running).map(|j| (j.name.clone(), self.done().unwrap_or(j.progress())))
        }
    }

    pub fn run_frame(&mut self) {
        let Some(placed) = &self.placed else { return };
        let Some(b) = placed.bounds() else { return };
        let corners = job::box_corners(b, self.set.frame_margin);
        let corners = match self.active_plate() {
            Some(pl) => corners.map(|c| pl.transform().apply(c)),
            None => corners,
        };
        let lines = job::frame(&corners, self.set.jog_feed);
        self.send_job(t!("Frame"), lines, job::frame_length(&corners));
    }

    fn send_job(&mut self, name: &str, lines: Vec<String>, total: f64) -> bool {
        let Some(c) = self.ctl.as_mut() else { return false };
        match c.start_job(name, lines, total) {
            Ok(()) => {
                self.trail.clear();
                true
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }
}
