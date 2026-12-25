//! The half of the virtual machine that is updated: answers `$STSU` lines as the real Pico does
//! (`firmware/pico/grblhal/sts17_update.c`). This way updates and their faults can be tried without a board.

use sts_package::board::KEPT;
use sts_package::{HEAD_MAX, Identity, Keys, Part, Reject, Role, head_len, open, sha256};

/// An unconfirmed new version goes back to the old one after this long (the RP2350's own time).
const TRIAL_S: f64 = 16.7;

/// The fault to try.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    None,
    /// The new version never talks.
    Mute,
    /// The memory writes wrongly.
    BadFlash,
}

pub struct Slots {
    pub me: Identity,
    pub keys: Keys,
    /// Running version.
    pub version: String,
    /// Version to go back to during a trial, and the start of the trial.
    pub trial: Option<(String, f64)>,
    pub fault: Fault,
    head: Vec<u8>,
    part: Option<(String, Part)>,
    image: Vec<u8>,
    good: bool,
}

impl Default for Slots {
    fn default() -> Self {
        let me = Identity::test_machine();
        Self { me, keys: Keys::built_in(), version: sts_package::this_version().0.into(), trial: None, fault: Fault::None, head: vec![], part: None, image: vec![], good: false }
    }
}

impl Slots {
    /// What follows `$STSU=`. `Ok`: a line to write before "ok". `Err`: the reason to write in the `[STSU:…]` line.
    pub fn command(&mut self, arg: &str, idle: bool, now: f64) -> Result<&'static str, &'static str> {
        let (op, rest) = arg.split_at_checked(1).ok_or("COMMAND")?;
        if !idle {
            return Err("BUSY");
        }
        match op {
            "B" => {
                self.head.clear();
                self.image.clear();
                self.part = None;
                self.good = false;
            }
            "H" => {
                self.head.extend(bytes(rest).ok_or("COMMAND")?);
                if self.head.len() > HEAD_MAX {
                    return Err("PACKAGE");
                }
                if head_len(&self.head).map_err(reason)?.is_some() {
                    let m = open(&self.head, &self.keys, &self.me).map_err(reason)?;
                    self.part = Some((m.version.clone(), m.part(Role::Main).ok_or("PACKAGE")?.clone()));
                }
            }
            "D" => {
                let (at, data) = rest.split_at_checked(8).ok_or("COMMAND")?;
                let (_, part) = self.part.as_ref().ok_or("PACKAGE")?;
                let mut data = bytes(data).ok_or("COMMAND")?;
                if usize::from_str_radix(at, 16) != Ok(self.image.len()) || self.image.len() + data.len() > part.len as usize {
                    return Err("ORDER");
                }
                if self.fault == Fault::BadFlash {
                    data[0] ^= 1;
                }
                self.image.extend(data);
            }
            "E" => {
                self.good = self.part.as_ref().is_some_and(|(_, p)| self.image.len() == p.len as usize && sha256(&self.image) == p.sha256);
                if !self.good {
                    return Err("DIGEST");
                }
            }
            "R" => {
                let (v, _) = self.part.as_ref().filter(|_| self.good).ok_or("PACKAGE")?;
                self.trial = Some((std::mem::replace(&mut self.version, v.clone()), now));
                self.good = false;
            }
            "K" => return Ok("[STSU:NONE]"), // the virtual machine has no head card
            "O" => {
                self.trial = None;
                return Ok(KEPT);
            }
            _ => return Err("COMMAND"),
        }
        Ok("")
    }

    /// If not confirmed in time, goes back to the old version and the board restarts.
    pub fn tick(&mut self, now: f64) -> bool {
        match self.trial.take_if(|(_, t)| now - *t > TRIAL_S) {
            Some((old, _)) => {
                self.version = old;
                true
            }
            None => false,
        }
    }

    /// The trial version is faulty and does not talk.
    pub fn mute(&self) -> bool {
        self.trial.is_some() && self.fault == Fault::Mute
    }
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    (hex.is_ascii() && hex.len().is_multiple_of(2) && !hex.is_empty()).then(|| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect())?
}

fn reason(r: Reject) -> &'static str {
    match r {
        Reject::NotPackage | Reject::Damaged => "PACKAGE",
        Reject::Signature => "SIGNATURE",
        Reject::Model => "MODEL",
        Reject::Board => "BOARD",
        Reject::Kind => "KIND",
        Reject::Old => "OLD",
    }
}
