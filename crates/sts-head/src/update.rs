//! Updating the head card. The software comes from the main board line by line over the existing serial line and is written to the idle slot;
//! the new version is tried first, and without a confirmation the old one boots. Sender: `firmware/pico/grblhal/sts17_update.c`.
//!
//! `G B<length><digest><version>`  begin (length 8, SHA-256 digest 64 hex digits)
//! `G D<offset><data>`             the piece that starts at byte <offset> (8 digits), in order
//! `G E`                           end: the digest of what is read back from memory is checked
//! `G R`                           try the new version (the card restarts)
//! `G O`                           the version on trial works, make it permanent
//! Answer: `G <command><bytes received> <reason or ->`. If an answer is lost the command comes again: a repeated piece does no harm.
//!
//! The main board checks the package signature; the digest comes from it. This line is inside the machine, nothing outside can connect to it.

use crate::TICK_US;
use crate::link::Line;
use sha2::{Digest, Sha256};

/// Unit of writing.
pub const PAGE: usize = 256;
/// Unit of erasing.
pub const SECTOR: u32 = 4096;
/// If the new version is not confirmed within this time the old one comes back.
const TRIAL_MS: u32 = 16_000;

/// The two-slot memory. Written by the board-specific layer.
pub trait Slots {
    /// Size of the idle slot; 0 if the card was not set up with two slots.
    fn size(&self) -> u32;
    /// Writes one page; on the first page of a sector it erases the sector first.
    fn write(&mut self, at: u32, page: &[u8; PAGE]);
    fn read(&self, at: u32, page: &mut [u8; PAGE]);
    /// Restarts the card with the version in the idle slot.
    fn start(&mut self, version: &str);
    /// Makes the running version permanent.
    fn keep(&mut self) -> bool;
    /// Restarts with the permanent version.
    fn restart(&mut self);
}

pub struct Updater {
    len: u32,
    want: [u8; 32],
    version: [u8; 24],
    got: u32,
    page: [u8; PAGE],
    sum: Sha256,
    good: bool,
    /// A version waiting for confirmation is running: number of calls so far.
    trial: Option<u32>,
}

impl Updater {
    /// `trying`: whether this boot is the trial of a new version.
    pub fn new(trying: bool) -> Self {
        Self { len: 0, want: [0; 32], version: [0; 24], got: 0, page: [0xFF; PAGE], sum: Sha256::new(), good: false, trial: trying.then_some(0) }
    }

    /// A command from the main board (what follows `G `). `busy`: the torch is burning or CUT is on.
    pub fn command(&mut self, c: &str, busy: bool, slots: &mut impl Slots) -> Line {
        let (op, arg) = c.split_at_checked(1).unwrap_or(("?", ""));
        let r = if busy { Err("BUSY") } else { self.run(op, arg, slots) };
        Line::new(format_args!("G {op}{:08x} {}", self.got, r.err().unwrap_or("-")))
    }

    fn run(&mut self, op: &str, arg: &str, slots: &mut impl Slots) -> Result<(), &'static str> {
        let number = |s: &str| u32::from_str_radix(s, 16).map_err(|_| "COMMAND");
        match op {
            "B" => {
                let (len, rest) = arg.split_at_checked(8).ok_or("COMMAND")?;
                let (sum, version) = rest.split_at_checked(64).ok_or("COMMAND")?;
                *self = Self { len: number(len)?, trial: self.trial, ..Self::new(false) };
                bytes(sum, &mut self.want).filter(|n| *n == 32).ok_or("COMMAND")?;
                self.version.get_mut(..version.len()).ok_or("COMMAND")?.copy_from_slice(version.as_bytes());
                if self.len == 0 || self.len > slots.size() {
                    return Err("SLOT");
                }
            }
            "D" => {
                let (at, data) = arg.split_at_checked(8).ok_or("COMMAND")?;
                let mut buf = [0; 128];
                let (at, n) = (number(at)?, bytes(data, &mut buf).ok_or("COMMAND")?);
                let end = u32::try_from(n).ok().and_then(|n| at.checked_add(n)).filter(|e| *e <= self.len).ok_or("ORDER")?;
                if end <= self.got {
                    return Ok(());
                }
                if at != self.got {
                    return Err("ORDER");
                }
                buf[..n].iter().for_each(|b| self.add(*b, slots));
            }
            "E" => {
                self.good = self.len > 0 && self.got == self.len && self.sum.clone().finalize()[..] == self.want;
                if !self.good {
                    return Err("DIGEST");
                }
            }
            "R" if !self.good => return Err("PACKAGE"),
            "R" => slots.start(core::str::from_utf8(&self.version).unwrap_or("").trim_end_matches('\0')),
            "O" => {
                if self.trial.is_some() && !slots.keep() {
                    return Err("MEMORY");
                }
                self.trial = None;
            }
            _ => return Err("COMMAND"),
        }
        Ok(())
    }

    fn add(&mut self, b: u8, slots: &mut impl Slots) {
        let i = self.got as usize % PAGE;
        self.page[i] = b;
        self.got += 1;
        if i == PAGE - 1 || self.got == self.len {
            self.page[i + 1..].fill(0xFF);
            let at = self.got - 1 - u32::try_from(i).unwrap_or(0); // i is below PAGE
            slots.write(at, &self.page);
            // The digest is computed from what was written and read back, not from what arrived
            slots.read(at, &mut self.page);
            self.sum.update(&self.page[..=i]);
        }
    }

    /// Called once every [`TICK_US`]: goes back to the old version if the new one is not confirmed in time.
    pub fn tick(&mut self, slots: &mut impl Slots) {
        if let Some(t) = &mut self.trial {
            *t += 1;
            if *t >= TRIAL_MS * 1000 / TICK_US {
                self.trial = None;
                slots.restart();
            }
        }
    }
}

/// Reads hex text; returns the number of bytes.
fn bytes(hex: &str, out: &mut [u8]) -> Option<usize> {
    if !hex.is_ascii() || hex.is_empty() || !hex.len().is_multiple_of(2) || hex.len() / 2 > out.len() {
        return None;
    }
    for (i, o) in out[..hex.len() / 2].iter_mut().enumerate() {
        *o = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(hex.len() / 2)
}
