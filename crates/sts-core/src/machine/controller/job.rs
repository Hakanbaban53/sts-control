//! Sending a job line by line.

use super::{Controller, Dir, LINE_MAX};
use crate::grbl::State;
use crate::t;
use num_traits::ToPrimitive;

#[derive(Clone, Debug, PartialEq)]
pub enum JobState {
    Running,
    /// Stopped because of an error or an alarm; the reason is given.
    Stopped(String),
    Done,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub name: String,
    pub lines: Vec<String>,
    next: usize,
    /// Number of lines answered with "ok".
    pub acked: usize,
    pub errors: Vec<(usize, u32)>,
    pub started: f64,
    pub finished: Option<f64>,
    pub state: JobState,
    /// Total path length of the program (mm) and the way the machine has really gone during the job: progress
    /// is shown from this and not from the number of "ok"s, because lines fill the buffer ahead of the machine.
    pub total_mm: f64,
    pub travelled_mm: f64,
    /// Number of status reports received when the "ok" of the last line arrived: the job counts as finished when
    /// a later report shows the machine idle (so that an old "Idle" report does not end it early).
    all_acked_at: Option<u64>,
}

impl Job {
    pub fn progress(&self) -> f32 {
        if self.state == JobState::Done {
            1.0
        } else if self.total_mm > 0.0 {
            (self.travelled_mm / self.total_mm).min(0.999).to_f32().unwrap_or(0.0)
        } else if self.lines.is_empty() {
            1.0
        } else {
            self.acked as f32 / self.lines.len() as f32
        }
    }
}

/// A line waiting for its answer. Its kind tells whom the answer belongs to.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sent {
    /// A line of the job (its index).
    Job(usize),
    /// `$F`: the file list being collected ends when "ok" comes.
    SdList,
    /// `$F=name`: an error shows that the SD job never started.
    SdRun,
    /// Other SD commands ($FM, $FD=, $F<=).
    Sd,
    /// The empty line that clears an error.
    Blank,
    /// A motion by hand (`$J=`).
    Jog,
    Manual,
}

impl Sent {
    fn of(line: &str) -> Self {
        match line {
            "" => Sent::Blank,
            "$F" => Sent::SdList,
            _ if line.starts_with("$J=") => Sent::Jog,
            _ if line.starts_with("$F=") => Sent::SdRun,
            _ if line.starts_with("$F") => Sent::Sd,
            _ => Sent::Manual,
        }
    }
}

pub(super) struct InFlight {
    pub len: usize,
    pub sent: Sent,
}

fn sendable(lines: &[String]) -> Result<(), String> {
    match lines.iter().position(|l| !l.is_ascii() || l.len() > LINE_MAX) {
        Some(i) => Err(t!("Line {} cannot be sent to the board (too long or contains non-ASCII characters)", i + 1)),
        None => Ok(()),
    }
}

impl Controller {
    pub fn job_running(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.state == JobState::Running)
    }

    /// Starts the cut. If an SD card is in (and `use_sd`) the file is written to the card first and then the machine cuts by itself: the job
    /// goes on even if the app closes. Otherwise it is sent line by line. Returns whether it is cut from the SD card.
    pub fn cut(&mut self, name: &str, lines: Vec<String>, total_mm: f64, use_sd: bool) -> Result<bool, String> {
        let sd = use_sd && self.sd_ready();
        if sd {
            sendable(&lines)?;
            self.sd_upload(crate::ymodem::JOB_FILE, (lines.join("\n") + "\n").as_bytes(), true)?;
            if let Some(u) = self.upload.as_mut() {
                u.total_mm = total_mm;
            }
        } else {
            self.start_job(name, lines, total_mm)?;
        }
        Ok(sd)
    }

    /// `total_mm`: total path of the program (for progress); 0 if unknown.
    pub fn start_job(&mut self, name: &str, lines: Vec<String>, total_mm: f64) -> Result<(), String> {
        self.idle()?;
        sendable(&lines)?;
        self.note(t!("Job started: {} ({} lines)", name, lines.len()));
        // After an error grblHAL refuses G-code until the error is cleared (error:65 etc.).
        // An empty line clears it and returns "ok"; always start a job clean.
        self.manual.push_back(String::new());
        self.job =
            Some(Job { name: name.into(), lines, next: 0, acked: 0, errors: Vec::new(), started: self.now, finished: None, state: JobState::Running, total_mm, travelled_mm: 0.0, all_acked_at: None });
        Ok(())
    }

    /// Takes a job that was stopped off the screen.
    pub fn clear_stopped(&mut self) {
        self.job.take_if(|j| matches!(j.state, JobState::Stopped(_)));
        self.sd_job.take_if(|j| j.stopped);
    }

    fn used(&self) -> usize {
        self.inflight.iter().map(|f| f.len).sum()
    }

    /// Sends lines while there is room in the buffer: manual commands first, then the job.
    pub(super) fn pump(&mut self) {
        if self.jog_cancelled.is_some() {
            return;
        }
        while let Some(line) = self.manual.front().cloned() {
            if self.used() + line.len() + 1 > self.rx_capacity {
                return;
            }
            self.manual.pop_front();
            self.raw(format!("{line}\n").as_bytes());
            if line.starts_with("$J=") {
                self.last_jog = self.now;
            }
            let sent = Sent::of(&line);
            if sent == Sent::SdList {
                self.sd_collect = Some(Vec::new());
            }
            if let Some(path) = line.strip_prefix("$F<=") {
                self.sd_dump = Some((path.to_string(), String::new()));
            }
            self.inflight.push_back(InFlight { len: line.len() + 1, sent });
            if !line.is_empty() {
                self.push_log(Dir::Sent, line);
            }
        }
        let held = matches!(self.state(), Some(State::Hold(_)));
        loop {
            let Some(job) = self.job.as_ref() else { return };
            if self.wait || job.state != JobState::Running || job.next >= job.lines.len() || (held && self.inflight.len() > 8) {
                return;
            }
            let idx = job.next;
            let line = job.lines[idx].clone();
            if self.used() + line.len() + 1 > self.rx_capacity {
                return;
            }
            self.raw(format!("{line}\n").as_bytes());
            self.inflight.push_back(InFlight { len: line.len() + 1, sent: Sent::Job(idx) });
            if let Some(job) = self.job.as_mut() {
                job.next += 1;
            }
            if self.log.back().is_none_or(|l| l.dir != Dir::Sent) || idx % 25 == 0 {
                self.push_log(Dir::Sent, format!("[{}] {line}", idx + 1));
            }
        }
    }

    pub(super) fn abort_job(&mut self, why: String) {
        if let Some(job) = self.job.as_mut()
            && job.state == JobState::Running
        {
            job.state = JobState::Stopped(why.clone());
            job.finished = Some(self.now);
            self.note(t!("Job stopped: {}", why));
        }
    }

    pub(super) fn check_done(&mut self) {
        let idle = matches!(self.state(), Some(State::Idle));
        let empty = self.inflight.is_empty();
        let count = self.status_count;
        if let Some(job) = self.job.as_mut()
            && job.state == JobState::Running
            && job.acked >= job.lines.len()
            && empty
        {
            let at = *job.all_acked_at.get_or_insert(count);
            if !(idle && count > at + 1) {
                return;
            }
            job.state = JobState::Done;
            job.finished = Some(self.now);
            let name = job.name.clone();
            self.note(t!("Job finished: {}", name));
        }
    }
}
