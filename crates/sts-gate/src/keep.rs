//! The network card's flash: saved settings, and large files written in order. Even if the power fails while writing, the previous
//! record can be read. The board-specific layer supplies the addresses and the flash itself.

use crate::auth::Secret;
use crate::serial::crc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// The smallest piece that can be erased.
pub const SECTOR: usize = 4096;
/// The smallest piece that can be written at once.
const WORD: usize = 4;

/// A NOR flash region: erased places become 0xFF, and writing turns bits only from 1 to 0.
pub trait Flash {
    fn read(&mut self, at: usize, buf: &mut [u8]) -> bool;
    /// `at`: a multiple of [`SECTOR`].
    fn erase(&mut self, at: usize) -> bool;
    /// `at` and the length are multiples of 4.
    fn write(&mut self, at: usize, data: &[u8]) -> bool;
}

/// The next piece of a file written in order from start to end; a sector is erased when it is entered.
pub fn append(f: &mut dyn Flash, at: usize, data: &[u8]) -> bool {
    let end = at + data.len();
    let mut s = at.next_multiple_of(SECTOR);
    while s < end {
        if !f.erase(s) {
            return false;
        }
        s += SECTOR;
    }
    // Start and end are padded with 0xFF: writing 0xFF does not disturb what is there
    let from = at - at % WORD;
    let mut b = Vec::from([0xFF; WORD]);
    b.truncate(at - from);
    b.extend_from_slice(data);
    b.resize(b.len().next_multiple_of(WORD), 0xFF);
    f.write(from, &b)
}

/// What the network card must not forget when the power is cut.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// The code on the label.
    pub secret: Option<Secret>,
    pub devices: Vec<u8>,
    pub ssid: String,
    pub pass: String,
    /// Note of the updater.
    pub note: Vec<u8>,
    /// Slot of the new version not yet confirmed, and whether it has booted once.
    pub trying: Option<(u8, bool)>,
}

/// What to do at boot.
#[derive(Debug, PartialEq)]
pub enum Boot {
    Run,
    /// The trial booted once and restarted without a confirmation: boot from the other slot.
    Back,
}

impl Saved {
    /// First thing at boot. If the record changed it must be written. `slot`: the running slot.
    pub fn boot(&mut self, slot: u8) -> Boot {
        match self.trying {
            Some((s, false)) if s == slot => self.trying = Some((s, true)),
            Some((s, true)) if s == slot => {
                self.trying = None;
                return Boot::Back;
            }
            // The boot program never started the new version
            Some(_) => self.trying = None,
            None => {}
        }
        Boot::Run
    }

    fn encode(&self) -> Vec<u8> {
        let trying = self.trying.map(|(s, b)| [s, b.into()]);
        let mut out = Vec::new();
        for part in [self.secret.as_ref().map_or(&[][..], |s| s.bytes()), &self.devices, self.ssid.as_bytes(), self.pass.as_bytes(), &self.note, trying.as_ref().map_or(&[][..], |t| t)] {
            out.extend_from_slice(&crate::frame::len16(part.len()).to_be_bytes());
            out.extend_from_slice(part);
        }
        out
    }

    fn decode(mut b: &[u8]) -> Self {
        let mut part = || {
            let (n, rest) = b.split_first_chunk().unwrap_or((&[0; 2], &[]));
            let (p, rest) = rest.split_at_checked(u16::from_be_bytes(*n).into()).unwrap_or_default();
            b = rest;
            p
        };
        Self {
            secret: part().try_into().ok().map(Secret::new),
            devices: part().into(),
            ssid: String::from_utf8_lossy(part()).into(),
            pass: String::from_utf8_lossy(part()).into(),
            note: part().into(),
            trying: match part() {
                [s, b] => Some((*s, *b != 0)),
                _ => None,
            },
        }
    }
}

/// A record kept in two sectors: every write goes over the other one, not the latest.
/// `[sequence u32][length u16][CRC u16][data…]`
pub struct Keep {
    seq: u32,
}

const HEAD: usize = 8;

impl Keep {
    pub fn open(f: &mut dyn Flash) -> (Self, Saved) {
        let mut best = (0, Saved::default());
        for side in 0..2 {
            let at = side * SECTOR;
            let mut head = [0; HEAD];
            if !f.read(at, &mut head) {
                continue;
            }
            let seq = u32::from_be_bytes(*head.first_chunk().unwrap());
            let mut body = vec![0; usize::from(u16::from_be_bytes([head[4], head[5]])).min(SECTOR - HEAD)];
            // A sequence of 0xFFFFFFFF is an erased sector
            if seq > best.0 && seq != u32::MAX && f.read(at + HEAD, &mut body) && head[6..] == Self::sum(&head, &body) {
                best = (seq, Saved::decode(&body));
            }
        }
        (Self { seq: best.0 }, best.1)
    }

    fn sum(head: &[u8], body: &[u8]) -> [u8; 2] {
        crc(&[&head[..6], body].concat()).to_be_bytes()
    }

    pub fn save(&mut self, f: &mut dyn Flash, s: &Saved) -> bool {
        let body = s.encode();
        if body.len() > SECTOR - HEAD {
            return false;
        }
        let seq = self.seq + 1;
        let mut b = [&seq.to_be_bytes()[..], &crate::frame::len16(body.len()).to_be_bytes()].concat();
        let sum = Self::sum(&b, &body);
        b.extend_from_slice(&sum);
        b.extend_from_slice(&body);
        let ok = append(f, seq as usize % 2 * SECTOR, &b);
        self.seq = if ok { seq } else { self.seq };
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like real flash: only 1 → 0. The power fails after `left` bytes are written.
    struct Nor {
        mem: Vec<u8>,
        left: usize,
    }

    impl Nor {
        fn new(size: usize) -> Self {
            Self { mem: Vec::from_iter((0..size).map(|i| i.to_le_bytes()[0])), left: usize::MAX }
        }
    }

    impl Flash for Nor {
        fn read(&mut self, at: usize, buf: &mut [u8]) -> bool {
            self.mem.get(at..at + buf.len()).map(|m| buf.copy_from_slice(m)).is_some()
        }
        fn erase(&mut self, at: usize) -> bool {
            assert_eq!(at % SECTOR, 0);
            let n = SECTOR.min(self.left);
            self.left -= n;
            self.mem[at..at + n].fill(0xFF);
            n == SECTOR
        }
        fn write(&mut self, at: usize, data: &[u8]) -> bool {
            assert!(at.is_multiple_of(WORD) && data.len().is_multiple_of(WORD));
            let n = data.len().min(self.left);
            self.left -= n;
            self.mem[at..].iter_mut().zip(&data[..n]).for_each(|(m, d)| *m &= d);
            n == data.len()
        }
    }

    #[test]
    fn a_file_comes_back_whatever_the_piece_sizes() {
        let file: Vec<u8> = (0..20_000u32).map(|i| ((i * 7) >> 3).to_le_bytes()[0]).collect();
        for size in [1, 3, 509, 1024, 5000] {
            let mut f = Nor::new(6 * SECTOR);
            let mut at = 0;
            for part in file.chunks(size) {
                assert!(append(&mut f, at, part));
                at += part.len();
            }
            assert!(f.mem[..file.len()] == file[..], "{size}");
        }
    }

    #[test]
    fn a_power_cut_never_loses_the_last_record() {
        let mut f = Nor::new(2 * SECTOR);
        let (mut k, s) = Keep::open(&mut f);
        assert_eq!(s, Saved::default());
        let one = Saved { secret: Some(Secret::new([7; 10])), devices: Vec::from([1; 700]), ssid: "Workshop".into(), pass: "parola12".into(), note: b"dene 0.2.0".into(), trying: Some((1, false)) };
        assert!(k.save(&mut f, &Saved::default()) && k.save(&mut f, &one));
        let two = Saved { ssid: "Ev".into(), trying: None, ..one.clone() };
        let whole = SECTOR + two.encode().len() + HEAD;
        for left in 0..whole + 4 {
            let mut g = Nor { mem: f.mem.clone(), left };
            let (mut k, got) = Keep::open(&mut g);
            assert_eq!(got, one);
            let ok = k.save(&mut g, &two);
            g.left = usize::MAX;
            let (mut k, got) = Keep::open(&mut g);
            assert!(got == one && !ok || got == two, "{left}");
            // It also writes over a half-written one
            assert!(k.save(&mut g, &two) && Keep::open(&mut g).1 == two);
        }
    }

    #[test]
    fn an_unconfirmed_version_gets_one_start() {
        let mut s = Saved { trying: Some((1, false)), ..Saved::default() };
        assert_eq!((s.boot(1), s.trying), (Boot::Run, Some((1, true))));
        assert_eq!((s.boot(1), s.trying), (Boot::Back, None));
        assert_eq!(s.boot(0), Boot::Run);
        let mut s = Saved { trying: Some((1, false)), ..Saved::default() };
        assert_eq!((s.boot(0), s.trying), (Boot::Run, None), "the boot program did not start the new version");
    }
}
