//! Firmware update (computers): a UF2 file is chosen and checked, the Pico is put in update mode with `$UF2`,
//! and the file is copied to the RP2350/RPI-RP2 drive that shows up on USB. When the copy ends the board restarts
//! by itself and the new firmware starts.

use crate::t;
use crate::uf2::{self, Uf2Info};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Firmware {
    pub name: String,
    pub bytes: Vec<u8>,
    pub info: Uf2Info,
}

impl Firmware {
    pub fn load(name: String, bytes: Vec<u8>) -> Result<Self, String> {
        let info = uf2::inspect(&bytes)?;
        Ok(Self { name, bytes, info })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Idle,
    /// Waiting for the board to show up as a USB drive.
    WaitingDrive {
        since: Instant,
    },
    Done {
        drive: String,
    },
    Failed(String),
}

pub struct Flasher {
    pub step: Step,
}

impl Default for Flasher {
    fn default() -> Self {
        Self { step: Step::Idle }
    }
}

const TIMEOUT: Duration = Duration::from_secs(30);

impl Flasher {
    pub fn start(&mut self) {
        self.step = Step::WaitingDrive { since: Instant::now() };
    }

    /// Called every frame: copies the file once the drive has shown up.
    pub fn poll(&mut self, fw: &Firmware) {
        let Step::WaitingDrive { since } = self.step else { return };
        if let Some(drive) = find_drive() {
            let target = drive.join("STS17.UF2");
            self.step = match std::fs::write(&target, &fw.bytes) {
                Ok(()) => Step::Done { drive: drive.display().to_string() },
                Err(e) => Step::Failed(t!("{} could not be written: {}", target.display(), e)),
            };
        } else if since.elapsed() > TIMEOUT {
            self.step = Step::Failed(t!("The board did not appear as an update drive. Hold BOOTSEL while plugging in USB, then try again.").into());
        }
    }
}

/// Looks for the update drive of an RP2040/RP2350 (one with INFO_UF2.TXT in it).
pub fn find_drive() -> Option<PathBuf> {
    candidates().into_iter().find(|d| d.join("INFO_UF2.TXT").is_file())
}

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(target_os = "windows")]
    for l in b'D'..=b'Z' {
        out.push(PathBuf::from(format!("{}:\\", l as char)));
    }
    #[cfg(target_os = "macos")]
    if let Ok(rd) = std::fs::read_dir("/Volumes") {
        out.extend(rd.flatten().map(|e| e.path()));
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    for base in ["/media", "/run/media", "/mnt"] {
        let Ok(rd) = std::fs::read_dir(base) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            out.push(p.clone());
            if let Ok(inner) = std::fs::read_dir(&p) {
                out.extend(inner.flatten().map(|e| e.path()));
            }
        }
    }
    out
}
