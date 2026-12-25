//! The SD card: its files, uploading to it (YMODEM) and the job the board cuts from it.

use super::Controller;
use super::job::Sent;
use crate::t;
use num_traits::ToPrimitive;

/// Full path on the SD card: the root folder is `/`.
pub(crate) fn sd_path(name: &str) -> String {
    format!("/{}", name.trim_start_matches('/'))
}

/// A file on the SD card (`[FILE:/name|SIZE:bytes]`).
#[derive(Clone, Debug, PartialEq)]
pub struct SdFile {
    pub path: String,
    pub size: u64,
    /// grblHAL cannot run this name (e.g. an unsupported extension).
    pub unusable: bool,
}

impl SdFile {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
    /// Parses a line `FILE:/a.nc|SIZE:12|UNUSABLE`. Folders (SIZE:-1) are skipped.
    pub fn parse(info: &str) -> Option<SdFile> {
        let rest = info.strip_prefix("FILE:")?;
        let mut parts = rest.split('|');
        let path = parts.next()?.to_string();
        let mut size: i64 = 0;
        let mut unusable = false;
        for p in parts {
            if let Some(v) = p.strip_prefix("SIZE:") {
                size = v.trim().parse().ok()?;
            } else if p == "UNUSABLE" {
                unusable = true;
            }
        }
        u64::try_from(size).ok().filter(|_| path != "..").map(|size| SdFile { path, size, unusable })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum UploadStage {
    Mount,
    Packets,
    Eot,
    Closing,
    Done,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Upload {
    pub name: String,
    packets: Vec<Vec<u8>>,
    next: usize,
    pub stage: UploadStage,
    tries: u32,
    can_seen: bool,
    /// Cut the file from the SD card when the upload ends.
    pub run_after: bool,
    /// Total path of the `run_after` job (mm).
    pub(super) total_mm: f64,
}

/// An upload is given up after this much silence (s): a card may take long to write.
const UPLOAD_SILENT: f64 = 20.0;

impl Upload {
    pub fn progress(&self) -> f32 {
        match self.stage {
            UploadStage::Mount => 0.0,
            UploadStage::Packets => self.next as f32 / self.packets.len().max(1) as f32,
            _ => 1.0,
        }
    }
    /// The board took the last packet: what comes next.
    fn acknowledged(&mut self) {
        self.tries = 0;
        match self.stage {
            UploadStage::Packets => {
                self.next += 1;
                if self.next >= self.packets.len() {
                    self.stage = UploadStage::Eot;
                }
            }
            UploadStage::Eot => self.stage = UploadStage::Closing,
            UploadStage::Closing => self.stage = UploadStage::Done,
            _ => {}
        }
    }
    pub(super) fn raw(&self) -> bool {
        matches!(self.stage, UploadStage::Packets | UploadStage::Eot | UploadStage::Closing)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SdJob {
    pub name: String,
    /// Progress reported by the board (%), negative if unknown.
    pub percent: f32,
    pub seen_running: bool,
    pub done: bool,
    /// It stopped before the end of the file (STOP, alarm or a board error).
    pub stopped: bool,
    /// Number of status reports received when the job was requested: an old "Idle" report right after it must not make the job look finished.
    pub(super) asked_at: u64,
    /// This device started the job.
    pub mine: bool,
    /// As in [`Job`]: total path (0 if unknown) and distance travelled.
    pub(super) total_mm: f64,
    pub(super) travelled_mm: f64,
    /// The report in which it was seen to end. If reading from the SD card is reported again later, that is a new job (started by another device).
    pub(super) ended_at: Option<u64>,
}

impl SdJob {
    pub(super) fn new(name: &str, at: u64, mine: bool) -> Self {
        Self { name: name.into(), percent: -1.0, seen_running: false, done: false, stopped: false, asked_at: at, mine, total_mm: 0.0, travelled_mm: 0.0, ended_at: None }
    }

    /// 0..1. The percentage is where the board is reading in the file, ahead of the machine: if the total path is known the distance travelled is used.
    pub fn progress(&self) -> f32 {
        if self.done && !self.stopped {
            1.0
        } else if self.total_mm > 0.0 {
            (self.travelled_mm / self.total_mm).min(0.999).to_f32().unwrap_or(0.0)
        } else {
            self.percent.max(0.0) / 100.0
        }
    }

    /// The board has read the whole file and is still cutting, and how far it is nobody told us: a short file is read at once.
    pub fn read_ahead(&self) -> bool {
        !self.done && self.total_mm <= 0.0 && self.percent > 99.0
    }

    pub fn name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
    pub(super) fn stop(&mut self) {
        if !self.done {
            self.done = true;
            self.stopped = true;
        }
    }
}

impl Controller {
    pub(super) fn abort_upload(&mut self, why: &str) {
        if self.uploading()
            && let Some(u) = self.upload.as_mut()
        {
            u.stage = UploadStage::Failed(why.into());
            self.note(t!("SD upload failed: {}", why));
        }
    }

    /// Uploads a file to the SD card (YMODEM). With the machine idle and no job. `run_after`: cut from the SD card when done.
    pub fn sd_upload(&mut self, name: &str, data: &[u8], run_after: bool) -> Result<(), String> {
        self.idle()?;
        self.note(t!("Uploading to SD card: {} ({} bytes)", name, data.len()));
        self.sd_job = None; // do not mix up the previous finished job with the new one
        self.sd_error = None;
        self.send("$FM");
        self.upload = Some(Upload { name: name.into(), packets: crate::ymodem::packets(name, data), next: 0, stage: UploadStage::Mount, tries: 0, can_seen: false, run_after, total_mm: 0.0 });
        Ok(())
    }

    /// Runs a file on the SD card on the board itself. From then on the job goes on even if the app is cut off.
    pub fn sd_run(&mut self, name: &str) -> Result<(), String> {
        self.idle()?;
        self.sd_error = None;
        let path = sd_path(name);
        self.send(&format!("$F={path}"));
        self.sd_job = Some(SdJob::new(&path, self.status_count, true));
        self.note(t!("Cutting from SD started: {}", path));
        Ok(())
    }

    /// Mounts the SD card and asks for the file list (`$FM`, `$F`). Not sent while the board cuts from the SD card.
    pub fn sd_refresh(&mut self) -> Result<(), String> {
        self.free()?;
        self.sd_error = None;
        self.manual.push_back("$FM".into());
        self.manual.push_back("$F".into());
        Ok(())
    }

    /// Reads a file on the SD card (`$F<=`); when done [`Controller::sd_text`] is filled. For drawing it before cutting.
    pub fn sd_read(&mut self, path: &str) -> Result<(), String> {
        self.idle()?;
        self.sd_error = None;
        self.sd_text = None;
        self.manual.push_back(format!("$F<={}", sd_path(path)));
        Ok(())
    }

    pub fn sd_reading(&self) -> bool {
        self.sd_dump.is_some() || self.manual.iter().any(|l| l.starts_with("$F<="))
    }

    /// Deletes a file on the SD card (`$FD=`), then refreshes the list.
    pub fn sd_delete(&mut self, path: &str) -> Result<(), String> {
        self.idle()?;
        let path = sd_path(path);
        self.note(t!("Deleting from SD: {}", path));
        self.upload = None; // "uploaded to the card" may no longer be true
        self.manual.push_back(format!("$FD={path}"));
        self.manual.push_back("$F".into());
        Ok(())
    }

    /// Whether the file list is being requested or read (`$FM`/`$F` on the way).
    pub fn sd_busy(&self) -> bool {
        self.sd_collect.is_some() || self.manual.iter().any(|l| l.starts_with("$F")) || self.inflight.iter().any(|f| matches!(f.sent, Sent::Sd | Sent::SdList))
    }

    pub fn uploading(&self) -> bool {
        self.upload.as_ref().is_some_and(|u| !matches!(u.stage, UploadStage::Done | UploadStage::Failed(_)))
    }

    /// Whether the file is cut once it is on the card; says how it was.
    pub(crate) fn cut_after_upload(&mut self, yes: bool) -> bool {
        let busy = self.uploading();
        self.upload.as_mut().filter(|_| busy).is_some_and(|u| std::mem::replace(&mut u.run_after, yes))
    }

    pub(super) fn send_packet(&mut self) {
        let Some(u) = self.upload.as_mut() else { return };
        let data = match u.stage {
            UploadStage::Packets => u.packets[u.next].clone(),
            UploadStage::Eot => vec![crate::ymodem::EOT],
            UploadStage::Closing => crate::ymodem::closing_packet(),
            _ => return,
        };
        self.raw(&data);
    }

    /// YMODEM: sends the next packet according to the ACK/NAK/CAN bytes received. None goes out again unless the board asks (NAK, after a
    /// second of silence): it does not know a packet it already has, and falls silent for as long as more come.
    pub(super) fn upload_step(&mut self) {
        use crate::ymodem::{ACK, CAN, NAK};
        let bytes = std::mem::take(&mut self.rx);
        let silent = self.silent_for() > UPLOAD_SILENT;
        let Some(u) = self.upload.as_mut() else { return };
        let (mut on, mut again) = (false, false);
        for b in bytes {
            match b {
                ACK => {
                    u.acknowledged();
                    on = true;
                }
                NAK => again = true,
                CAN if u.can_seen => {
                    return self.finish_upload(Err(t!("The board could not open the file (is the SD card inserted and writable?)").into()));
                }
                CAN => u.can_seen = true,
                _ => {} // 'C' and the rest
            }
        }
        if u.stage == UploadStage::Done {
            return self.finish_upload(Ok(()));
        }
        if !on && !again && !silent {
            return;
        }
        u.tries += u32::from(again);
        if again {
            log::warn!(target: "board", "upload: packet {} of {} goes out again (try {})", u.next + 1, u.packets.len(), u.tries);
        }
        if silent || u.tries > 10 {
            self.finish_upload(Err(t!("The board does not answer (YMODEM timeout)").into()));
        } else {
            self.send_packet();
        }
    }

    pub(super) fn set_raw(&mut self, on: bool) {
        if let Err(e) = self.transport.raw_mode(on) {
            self.lost(&e);
        }
    }

    fn finish_upload(&mut self, r: Result<(), String>) {
        let Some(u) = self.upload.as_mut() else { return };
        let name = u.name.clone();
        let (run, total_mm) = (u.run_after, u.total_mm);
        match r {
            Ok(()) => {
                u.stage = UploadStage::Done;
                self.set_raw(false);
                self.note(t!("Uploaded to SD card: {}", name));
                if run {
                    match self.sd_run(&name) {
                        Ok(()) => self.sd_job.iter_mut().for_each(|j| j.total_mm = total_mm),
                        Err(e) => self.note(e),
                    }
                } else {
                    self.manual.push_back("$F".into()); // refresh the list
                }
            }
            Err(e) => {
                self.raw(&[crate::ymodem::CAN, crate::ymodem::CAN]);
                self.set_raw(false);
                self.abort_upload(&e);
            }
        }
    }

    /// Whether the board is cutting from the SD card.
    pub fn sd_running(&self) -> bool {
        self.sd_job.as_ref().is_some_and(|j| !j.done)
    }

    /// Whether an SD card is in (looked up by [`Controller::sd_probe`]).
    pub fn sd_ready(&self) -> bool {
        self.sd_files.is_some()
    }

    /// Looks at the SD card once while the machine is idle: how a cut runs depends on it. May be called often.
    pub fn sd_probe(&mut self) {
        if self.sd_capable && self.sd_files.is_none() && self.sd_error.is_none() && !self.sd_busy() && self.idle().is_ok() {
            let _ = self.sd_refresh();
        }
    }
}
