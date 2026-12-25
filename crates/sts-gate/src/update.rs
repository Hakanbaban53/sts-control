//! Update: receives the package, checks it, writes it to the spare slots of the cards, tries it, and makes it
//! permanent only when all of them work. The format of the package and its check are in `sts-package`.
//!
//! The order:
//! 1. The package arrives in pieces and is stored. Signature, model and counter are checked as soon as the header is in. If the
//!    connection breaks the same package carries on where it stopped.
//! 2. When the user says "install", it is written to the **idle** slots of the main Pico, of the head card through it, and of
//!    the network card, then read back and its digest compared.
//! 3. The network card boots the new version (not permanent yet), then has the Picos boot theirs.
//! 4. If all report the new version all become permanent. If one does not, the network card goes back to the old one too; the Picos
//!    go back by themselves without a confirmation. A power cut has the same result: an unconfirmed version is never booted again.

use crate::frame::text;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use num_traits::ToPrimitive;
use sts_package::board::{CONFIRM, KEPT, Sender, TRY};
use sts_package::{HEAD_MAX, Identity, Keys, Manifest, Part, Reject, Role, Sum, head_len, open};

/// Longest time for the board to talk with the new version after a trial boot (seconds). The Pico's own time is ~17 s.
const TRY_S: f64 = 15.0;
/// The version on trial is asked for at this interval: the head card may start later than the main Pico.
const ASK_S: f64 = 1.0;
/// Mark at the start and end of the note: the package had software for the head card too.
const NOTE: &[u8] = b"dene ";
const WITH_HEAD: &str = " kafa";
/// If the main Pico does not answer a line within this time the update is given up.
const REPLY_S: f64 = 5.0;
/// Memory work is done in pieces of this size, so that a STOP in between does not wait.
const STEP: usize = 4096;

/// The network card's memory. Written by the board-specific layer.
pub trait Store {
    /// Size of the area where the package is stored.
    fn room(&self) -> usize;
    fn write(&mut self, at: usize, data: &[u8]) -> bool;
    fn read(&mut self, at: usize, buf: &mut [u8]) -> bool;
    /// The idle slot of the network card.
    fn slot_write(&mut self, at: usize, data: &[u8]) -> bool;
    fn slot_read(&mut self, at: usize, buf: &mut [u8]) -> bool;
    /// Boot from this slot next time; without a confirmation ([`Store::keep`]) the old one comes back.
    fn slot_try(&mut self) -> bool;
    /// Whether an unconfirmed new version is running now.
    fn trying(&self) -> bool;
    /// Make the running version permanent.
    fn keep(&mut self) -> bool;
    /// A short note that survives a power cut (at most 64 bytes).
    fn note(&mut self) -> Vec<u8>;
    fn set_note(&mut self, note: &[u8]);
}

/// State of the update as shown on screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// Nothing is pending. `version`: the installed package.
    Idle {
        version: String,
    },
    Receiving {
        have: u32,
        size: u32,
    },
    /// The package passed the check and waits for the go-ahead to install.
    Ready {
        version: String,
    },
    /// Writing to the spare slots: 0..100.
    Writing(u8),
    /// The cards are booting the new version.
    Trying,
    Done {
        version: String,
    },
    Failed(Why),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Package(Reject),
    /// The machine was not idle.
    Busy,
    /// Memory could not be written, or what was read differs from what was written.
    Memory,
    /// The main Pico refused: its reason.
    Board(String),
    /// The new version did not start or could not talk to the board, the old one is back.
    NotStarted,
}

const REJECTS: [Reject; 7] = [Reject::NotPackage, Reject::Signature, Reject::Model, Reject::Board, Reject::Kind, Reject::Old, Reject::Damaged];

impl Update {
    pub fn encode(&self) -> Vec<u8> {
        let with = |k: u8, s: &str| [&[k], s.as_bytes()].concat();
        match self {
            Update::Idle { version } => with(0, version),
            Update::Receiving { have, size } => [&[1][..], &have.to_be_bytes(), &size.to_be_bytes()].concat(),
            Update::Ready { version } => with(2, version),
            Update::Writing(p) => vec![3, *p],
            Update::Trying => vec![4],
            Update::Done { version } => with(5, version),
            Update::Failed(w) => match w {
                Why::Package(r) => vec![6, REJECTS.iter().position(|x| x == r).map_or(0, crate::frame::len8)],
                Why::Busy => vec![6, 10],
                Why::Memory => vec![6, 11],
                Why::NotStarted => vec![6, 12],
                Why::Board(s) => [&[6, 13], s.as_bytes()].concat(),
            },
        }
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let (kind, b) = b.split_first()?;
        Some(match kind {
            0 => Update::Idle { version: text(b) },
            1 => Update::Receiving { have: u32::from_be_bytes(*b.first_chunk()?), size: u32::from_be_bytes(*b.last_chunk()?) },
            2 => Update::Ready { version: text(b) },
            3 => Update::Writing(*b.first()?),
            4 => Update::Trying,
            5 => Update::Done { version: text(b) },
            6 => Update::Failed(match b.split_first()? {
                (10, _) => Why::Busy,
                (11, _) => Why::Memory,
                (12, _) => Why::NotStarted,
                (13, s) => Why::Board(text(s)),
                (n, _) => Why::Package(*REJECTS.get(usize::from(*n))?),
            }),
            _ => return None,
        })
    }

    /// No other command may go to the board meanwhile.
    pub fn busy(&self) -> bool {
        matches!(self, Update::Writing(_) | Update::Trying)
    }
}

enum Job {
    None,
    Receive {
        head: Vec<u8>,
        size: usize,
        have: usize,
        manifest: Option<Manifest>,
        sum: Sum,
    },
    Ready(Manifest, usize),
    /// The spare slot of the main Pico is being written.
    Board {
        m: Manifest,
        tx: Sender,
        since: f64,
    },
    /// The spare slot of the network card is being written.
    Slot {
        version: String,
        head: bool,
        part: Part,
        at: usize,
        sum: Sum,
    },
    /// Trial boot: the version expected from the main Pico (`head`: and from the head card).
    Try {
        version: String,
        head: bool,
        since: f64,
        asked: Option<f64>,
        confirmed: bool,
    },
}

/// What the updater asks the outside to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// A line for the main Pico.
    Board(String),
    /// Restart the network card.
    Restart,
}

pub struct Updater {
    pub me: Identity,
    keys: Keys,
    job: Job,
    /// Version of the installed package.
    pub version: String,
    pub state: Update,
    asks: Vec<Ask>,
}

impl Updater {
    /// `version`: the running software's own version.
    pub fn new(me: Identity, keys: Keys, version: &str) -> Self {
        let version = version.to_string();
        Self { me, keys, job: Job::None, state: Update::Idle { version: version.clone() }, version, asks: Vec::new() }
    }

    /// Once at boot: whether an update was left half done.
    pub fn boot(&mut self, store: &mut dyn Store, now: f64) {
        let note = store.note();
        let Some((version, head)) = noted(&note) else { return };
        if store.trying() {
            self.state = Update::Trying;
            self.job = Job::Try { version, head, since: now, asked: None, confirmed: false };
        } else {
            // The new version could not start, the boot program went back to the old one
            self.fail(Why::NotStarted);
            store.set_note(b"");
        }
    }

    fn fail(&mut self, w: Why) {
        self.job = Job::None;
        self.state = Update::Failed(w);
    }

    pub fn take_asks(&mut self) -> Vec<Ask> {
        core::mem::take(&mut self.asks)
    }

    /// A piece of the package arrived.
    pub fn package(&mut self, at: usize, data: &[u8], store: &mut dyn Store) {
        if self.state.busy() {
            return;
        }
        if at == 0 {
            // If the start of the same package comes again it carries on where it stopped
            if !matches!(&self.job, Job::Receive { head, .. } if !head.is_empty() && data.starts_with(&head[..head.len().min(data.len())])) {
                self.job = Job::Receive { head: Vec::new(), size: 0, have: 0, manifest: None, sum: Sum::default() };
            }
        }
        let Job::Receive { head, size, have, manifest, sum } = &mut self.job else { return };
        if at == *have {
            if manifest.is_none() {
                head.extend_from_slice(&data[..data.len().min(HEAD_MAX - head.len())]);
                match head_len(head) {
                    Err(e) => return self.fail(Why::Package(e)),
                    Ok(None) => {}
                    Ok(Some(n)) => match open(&head[..n], &self.keys, &self.me) {
                        // The head card's part goes through the main Pico and cannot be installed alone
                        Ok(m) if m.size(n) > store.room() || m.parts.is_empty() || (m.part(Role::Head).is_some() && m.part(Role::Main).is_none()) => {
                            return self.fail(Why::Package(Reject::NotPackage));
                        }
                        Ok(m) => {
                            *size = m.size(n);
                            head.truncate(n);
                            *manifest = Some(m);
                        }
                        Err(e) => return self.fail(Why::Package(e)),
                    },
                }
            }
            if *size > 0 && *have + data.len() > *size {
                return self.fail(Why::Package(Reject::NotPackage));
            }
            if !store.write(*have, data) {
                return self.fail(Why::Memory);
            }
            // Digest of the parts: part boundaries can fall in the middle of a message
            if let Some(m) = manifest {
                for p in &m.parts {
                    let (from, to) = (p.at.max(*have), (p.at + p.len as usize).min(*have + data.len()));
                    if from >= to {
                        continue;
                    }
                    if from == p.at {
                        *sum = Sum::default();
                    }
                    sum.add(&data[from - *have..to - *have]);
                    if to == p.at + p.len as usize && !sum.is(&p.sha256) {
                        return self.fail(Why::Package(Reject::Damaged));
                    }
                }
            }
            *have += data.len();
        }
        self.state = Update::Receiving { have: u32::try_from(*have).unwrap_or(u32::MAX), size: u32::try_from(*size).unwrap_or(u32::MAX) };
        if *size > 0 && *have == *size {
            let n = head.len();
            if let Some(m) = manifest.take() {
                self.state = Update::Ready { version: m.version.clone() };
                self.job = Job::Ready(m, n);
            }
        }
    }

    /// The user confirmed the installation. `idle`: the machine is idle and the torch off.
    pub fn install(&mut self, idle: bool, now: f64) {
        if !matches!(self.job, Job::Ready(..)) {
            return;
        }
        if !idle {
            return self.fail(Why::Busy);
        }
        let Job::Ready(m, head) = core::mem::replace(&mut self.job, Job::None) else { return };
        self.state = Update::Writing(0);
        self.job = match m.part(Role::Main) {
            Some(p) => Job::Board { tx: Sender::new(head, p, m.part(Role::Head)), m, since: now },
            None => Self::slot(&m),
        };
    }

    fn slot(m: &Manifest) -> Job {
        let (version, head) = (m.version.clone(), m.part(Role::Head).is_some());
        match m.part(Role::Net) {
            Some(p) => Job::Slot { version, head, part: p.clone(), at: 0, sum: Sum::default() },
            None => Job::Try { version, head, since: f64::NAN, asked: None, confirmed: false },
        }
    }

    /// A line from the main Pico.
    pub fn board_line(&mut self, line: &str, now: f64) {
        match &mut self.job {
            Job::Board { tx, since, .. } => {
                *since = now;
                if let Err(e) = tx.reply(line) {
                    self.fail(Why::Board(e));
                }
            }
            Job::Try { version, head, asked: Some(_), confirmed, .. } => {
                if *confirmed {
                    match line.trim() {
                        KEPT => {
                            self.state = Update::Done { version: version.clone() };
                            self.job = Job::None;
                        }
                        l if l.starts_with("error:") => self.fail(Why::NotStarted),
                        _ => {}
                    }
                } else if runs(line, version, *head) {
                    *confirmed = true;
                    self.asks.push(Ask::Board(CONFIRM.into()));
                }
            }
            _ => {}
        }
    }

    /// Called regularly; does a small piece of work each time.
    pub fn step(&mut self, store: &mut dyn Store, now: f64) {
        let mut buf = vec![0; STEP];
        match &mut self.job {
            Job::Board { m, tx, since } => {
                let mut good = true;
                if let Some(l) = tx.next(&mut |at, b| good &= store.read(at, b)) {
                    *since = now;
                    self.asks.push(Ask::Board(l));
                }
                let net = m.part(Role::Net).is_some();
                self.state = Update::Writing((tx.progress() * if net { 50.0 } else { 100.0 }).to_u8().unwrap_or(0));
                if !good {
                    self.fail(Why::Memory);
                } else if tx.done() {
                    self.job = Self::slot(m);
                } else if now - *since > REPLY_S {
                    self.fail(Why::Board("NO ANSWER".into()));
                }
            }
            Job::Slot { version, head, part, at, sum } => {
                let len = part.len as usize;
                let n = (len - *at).min(STEP);
                let back = &mut vec![0; n];
                // What is written is read back at once, and the digest is computed from what was read
                if !(store.read(part.at + *at, &mut buf[..n]) && store.slot_write(*at, &buf[..n]) && store.slot_read(*at, back)) {
                    return self.fail(Why::Memory);
                }
                sum.add(back);
                *at += n;
                self.state = Update::Writing(50 + crate::frame::len8(*at * 50 / len.max(1)));
                if *at < len {
                    return;
                }
                if !sum.is(&part.sha256) {
                    return self.fail(Why::Memory);
                }
                store.set_note(&[NOTE, version.as_bytes(), if *head { WITH_HEAD.as_bytes() } else { b"" }].concat());
                if !store.slot_try() {
                    store.set_note(b"");
                    return self.fail(Why::Memory);
                }
                self.state = Update::Trying;
                self.job = Job::None;
                self.asks.push(Ask::Restart);
            }
            Job::Try { since, asked, confirmed, .. } => {
                self.state = Update::Trying;
                match asked {
                    None => {
                        (*since, *asked) = (now, Some(now));
                        self.asks.push(Ask::Board(TRY.into()));
                    }
                    Some(_) if now - *since > TRY_S => self.fail(Why::NotStarted),
                    Some(t) if !*confirmed && now - *t >= ASK_S => {
                        *t = now;
                        self.asks.push(Ask::Board("$I".into()));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.settle(store);
    }

    /// If the result of the trial is known, makes it permanent or goes back to the old version.
    fn settle(&mut self, store: &mut dyn Store) {
        let ok = match self.state {
            Update::Done { .. } => true,
            Update::Failed(_) => false,
            _ => return,
        };
        if !store.trying() {
            return;
        }
        if ok && store.keep() {
            store.set_note(b"");
        } else {
            self.asks.push(Ask::Restart); // an unconfirmed version is never booted again; the note stays, and the old version tells the reason
        }
    }
}

/// The note left before a trial: the version on trial and whether the head card was updated too.
pub fn noted(note: &[u8]) -> Option<(String, bool)> {
    let note = text(note.strip_prefix(NOTE)?);
    Some(match note.strip_suffix(WITH_HEAD) {
        Some(v) => (v.into(), true),
        None => (note, false),
    })
}

/// Whether an `$I` line reports the expected version. `head`: if fitted, the head card must have this version too.
fn runs(line: &str, version: &str, head: bool) -> bool {
    let Some(l) = line.trim().strip_prefix("[STS17:") else { return false };
    let find = |key: &str| l.trim_end_matches(']').split('|').find_map(|p| p.strip_prefix(key));
    find("PKT:") == Some(version) && (!head || find("KAFA:").is_none_or(|v| v == version))
}
