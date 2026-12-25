//! Update package. One file holds the software of all the machine's cards and says whom it is for.
//!
//! ```text
//! "STSPKT1\n" | length of the info block (4 bytes, little endian) | info (text) | signature (64 bytes) | parts
//! ```
//! The signature covers everything up to the end of the info block; the block holds the SHA-256 of each part, so the parts are covered too.
//! Before anything is written to a machine, signature, model, board, kind and counter are checked in that order ([`open`]). There is no "install anyway".
#![cfg_attr(not(any(test, feature = "sign")), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod app;
pub mod board;
#[cfg(feature = "sign")]
pub mod sign;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"STSPKT1\n";
const SIGNATURE: usize = 64;
/// Longest info block.
const MANIFEST_MAX: usize = 2048;
/// The header (info and signature) is at most this long, so the start of a package can be checked before the download ends.
pub const HEAD_MAX: usize = 12 + MANIFEST_MAX + SIGNATURE;

/// Public keys in the machine. To change the release key, write the new one to this file and sign that software with the backup key.
/// (The `STS_KEYS` environment variable is only for test builds, e.g. `sim/native`.)
const KEYS: &str = match option_env!("STS_KEYS") {
    Some(k) => k,
    None => include_str!("../../../packaging/update/keys.txt"),
};
const VERSION: &str = include_str!("../../../packaging/update/version.txt");

/// Package version and security counter of the software built from this repository.
pub fn this_version() -> (&'static str, u32) {
    let find = |name: &str| VERSION.lines().filter_map(|l| l.split_once(' ')).find(|(k, _)| *k == name).map(|(_, v)| v.trim());
    (find("version").unwrap_or("0"), find("counter").and_then(|v| v.parse().ok()).unwrap_or(0))
}

/// The card a part of the package goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Main,
    Head,
    Net,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Main, Role::Head, Role::Net];
    pub fn name(self) -> &'static str {
        match self {
            Role::Main => "main",
            Role::Head => "head",
            Role::Net => "net",
        }
    }
}

/// Identity written to the card in production.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    /// "sts17"
    pub model: String,
    /// Board revision: "r1"
    pub board: String,
    /// A machine for sale: test packages and the test key are refused.
    pub sale: bool,
    /// Security counter: a package with a lower one is not installed.
    pub counter: u32,
}

impl Identity {
    /// Identity of the test machine. The identity of machines for sale will be written in production.
    pub fn test_machine() -> Self {
        Self { model: "sts17".into(), board: "r1".into(), sale: false, counter: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub role: Role,
    pub len: u32,
    pub sha256: [u8; 32],
    /// Offset from the start of the package.
    pub at: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub model: String,
    pub board: String,
    pub sale: bool,
    pub version: String,
    pub counter: u32,
    pub parts: Vec<Part>,
}

/// Why a package was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    /// The file is not an update package, or it is damaged.
    NotPackage,
    Signature,
    Model,
    Board,
    /// A test package for a machine for sale, or the other way round.
    Kind,
    /// An old version with a known security hole.
    Old,
    /// The digest of the part does not match.
    Damaged,
}

/// Public keys that check the signature.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    pub release: Option<VerifyingKey>,
    pub backup: Option<VerifyingKey>,
    pub test: Option<VerifyingKey>,
}

impl Keys {
    /// The ones in `packaging/update/keys.txt`.
    pub fn built_in() -> Self {
        Self::parse(KEYS)
    }

    pub fn parse(text: &str) -> Self {
        let find = |name: &str| {
            let line = text.lines().filter_map(|l| l.split_once(' ')).find(|(k, _)| *k == name)?;
            VerifyingKey::from_bytes(&unhex(line.1.trim())?).ok()
        };
        Self { release: find("release"), backup: find("backup"), test: find("test") }
    }
}

pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let mut out = [0; N];
    if s.len() != 2 * N || !s.is_ascii() {
        return None;
    }
    for (o, i) in out.iter_mut().zip((0..).step_by(2)) {
        *o = u8::from_str_radix(&s[i..i + 2], 16).ok()?;
    }
    Some(out)
}

/// Writes bytes as hex.
pub struct Hex<'a>(pub &'a [u8]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// Length of the header, signature included. `None`: more bytes are needed.
pub fn head_len(bytes: &[u8]) -> Result<Option<usize>, Reject> {
    let n = bytes.len().min(8);
    if bytes[..n] != MAGIC[..n] {
        return Err(Reject::NotPackage);
    }
    let Some(len) = bytes.get(8..12) else { return Ok(None) };
    let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
    if len > MANIFEST_MAX {
        return Err(Reject::NotPackage);
    }
    let total = 12 + len + SIGNATURE;
    Ok((bytes.len() >= total).then_some(total))
}

/// Reads the info block without looking at the signature or whom it is for. Only for showing it.
pub fn read(head: &[u8]) -> Result<Manifest, Reject> {
    let total = head_len(head)?.ok_or(Reject::NotPackage)?;
    let text = core::str::from_utf8(&head[12..total - SIGNATURE]).map_err(|_| Reject::NotPackage)?;
    parse(text, total).ok_or(Reject::NotPackage)
}

/// Checks the header for this machine. The parts must be checked separately with [`Part::sha256`].
pub fn open(head: &[u8], keys: &Keys, me: &Identity) -> Result<Manifest, Reject> {
    let total = head_len(head)?.ok_or(Reject::NotPackage)?;
    let (signed, sig) = head[..total].split_at(total - SIGNATURE);
    let sig = Signature::from_bytes(sig.try_into().map_err(|_| Reject::NotPackage)?);
    // strict: also refuses weak keys for which anyone could make a signature
    let good = |k: &Option<VerifyingKey>| k.as_ref().is_some_and(|k| k.verify_strict(signed, &sig).is_ok());
    if !(good(&keys.release) || good(&keys.backup) || !me.sale && good(&keys.test)) {
        return Err(Reject::Signature);
    }
    let m = read(head)?;
    let checks = [(m.model == me.model, Reject::Model), (m.board == me.board, Reject::Board), (m.sale == me.sale, Reject::Kind), (m.counter >= me.counter, Reject::Old)];
    match checks.iter().find(|c| !c.0) {
        Some(c) => Err(c.1),
        None => Ok(m),
    }
}

fn parse(text: &str, head: usize) -> Option<Manifest> {
    let one = |key: &str| {
        let mut l = text.lines().filter_map(|l| l.split_once(' ')).filter(|(k, _)| *k == key);
        l.next().filter(|_| l.next().is_none()).map(|(_, v)| v)
    };
    let mut at = head;
    let mut parts: Vec<Part> = Vec::new();
    for v in text.lines().filter_map(|l| l.strip_prefix("part ")) {
        let mut w = v.split(' ');
        let name = w.next()?;
        let role = Role::ALL.into_iter().find(|r| r.name() == name).filter(|r| parts.iter().all(|p| p.role != *r))?;
        let len = w.next()?.parse().ok()?;
        parts.push(Part { role, len, sha256: unhex(w.next()?)?, at });
        at = at.checked_add(len as usize)?;
    }
    Some(Manifest {
        model: one("model")?.to_string(),
        board: one("board")?.to_string(),
        sale: match one("kind")? {
            "sale" => true,
            "test" => false,
            _ => return None,
        },
        version: one("version")?.to_string(),
        counter: one("counter")?.parse().ok()?,
        parts,
    })
}

impl Manifest {
    pub fn part(&self, r: Role) -> Option<&Part> {
        self.parts.iter().find(|p| p.role == r)
    }

    /// Full size of the package.
    pub fn size(&self, head: usize) -> usize {
        self.parts.iter().map(|p| p.len as usize).sum::<usize>() + head
    }
}

/// Digest of data that arrives in pieces.
#[derive(Clone, Default)]
pub struct Sum(Sha256);

impl Sum {
    pub fn add(&mut self, b: &[u8]) {
        self.0.update(b);
    }
    pub fn is(&self, want: &[u8; 32]) -> bool {
        self.0.clone().finalize()[..] == want[..]
    }
}

pub fn sha256(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}
