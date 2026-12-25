//! The two wires between the network card and the main Pico. A byte damaged by plasma noise must not change a command: everything
//! goes in numbered frames with a checksum (CRC-16), and a damaged frame is dropped. After a missing frame the Pico does not run the half
//! line and holds the motion. Other side: `firmware/pico/grblhal/sts17_net.c`.
//!
//! `[0x7E][sequence][length][data…][CRC big endian]`; the CRC covers sequence, length and data.

use alloc::vec::Vec;

/// Speed of the line.
pub const BAUD: u32 = 460_800;
/// At least one frame goes out at this interval, even an empty one, so that the Pico notices silence (seconds).
pub const BEAT_S: f64 = 0.2;
const START: u8 = 0x7E;
const DATA_MAX: usize = 240;

pub(crate) fn crc(b: &[u8]) -> u16 {
    b.iter().fold(0xFFFF, |c, &x| (0..8).fold(c ^ u16::from(x) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }))
}

#[derive(Default)]
pub struct Tx {
    seq: u8,
    sent: f64,
}

impl Tx {
    pub fn send(&mut self, data: &[u8], now: f64, out: &mut Vec<u8>) {
        for part in data.chunks(DATA_MAX) {
            self.one(part, now, out);
        }
    }

    /// An empty frame if the line has been silent for long.
    pub fn beat(&mut self, now: f64, out: &mut Vec<u8>) {
        if now - self.sent >= BEAT_S {
            self.one(&[], now, out);
        }
    }

    fn one(&mut self, part: &[u8], now: f64, out: &mut Vec<u8>) {
        self.sent = now;
        let at = out.len() + 1;
        out.extend_from_slice(&[START, self.seq, crate::frame::len8(part.len())]);
        out.extend_from_slice(part);
        out.extend_from_slice(&crc(&out[at..]).to_be_bytes());
        self.seq = self.seq.wrapping_add(1);
    }
}

#[derive(Default)]
pub struct Rx {
    buf: Vec<u8>,
    next: Option<u8>,
}

impl Rx {
    /// Extracts the data from the bytes on the line. If a frame was lost a line end is put in to close the half line.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        self.buf.extend_from_slice(bytes);
        let mut at = 0;
        while let Some(skip) = self.buf[at..].iter().position(|&b| b == START) {
            at += skip;
            let Some(&n) = self.buf.get(at + 2) else { break };
            let end = at + 3 + usize::from(n);
            if usize::from(n) > DATA_MAX {
                at += 1;
                continue;
            }
            let Some(sum) = self.buf.get(end..end + 2) else { break };
            if crc(&self.buf[at + 1..end]).to_be_bytes() != sum {
                at += 1;
                continue;
            }
            let seq = self.buf[at + 1];
            if self.next.is_some_and(|w| w != seq) {
                out.push(b'\n');
            }
            self.next = Some(seq.wrapping_add(1));
            out.extend_from_slice(&self.buf[at + 3..end]);
            at = end + 2;
        }
        let junk = self.buf[at..].iter().position(|&b| b == START).unwrap_or(self.buf.len() - at);
        self.buf.drain(..at + junk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire() -> (Vec<u8>, Vec<u8>) {
        let (mut tx, mut w) = (Tx::default(), Vec::new());
        let long: Vec<u8> = (0..700u32).map(|i| i.to_le_bytes()[0]).collect();
        tx.send(b"$I\n", 0.0, &mut w);
        tx.beat(0.1, &mut w);
        tx.beat(0.3, &mut w);
        tx.send(&long, 0.3, &mut w);
        (w, [b"$I\n", &long[..]].concat())
    }

    #[test]
    fn data_arrives_whole_however_it_is_split() {
        let (w, want) = wire();
        assert_eq!(w[..8], [0x7E, 0, 3, b'$', b'I', b'\n', w[6], w[7]]);
        assert_eq!(crc(b"123456789"), 0x29B1); // Check value of CRC-16/CCITT-FALSE; the C side uses the same
        for step in [1, 3, 64, w.len()] {
            let (mut rx, mut got) = (Rx::default(), Vec::new());
            rx.push(b"acilis yazisi ~~~\x18", &mut got);
            w.chunks(step).for_each(|c| rx.push(c, &mut got));
            assert_eq!(got, want, "{step}");
        }
    }

    #[test]
    fn a_damaged_box_is_dropped_never_passed_on() {
        let (w, want) = wire();
        for i in 0..w.len() {
            for flip in [0x01, 0x80, 0x7E] {
                let mut bad = w.clone();
                bad[i] ^= flip;
                let (mut rx, mut got) = (Rx::default(), Vec::new());
                rx.push(&bad, &mut got);
                // What arrives are intact frames with line ends in place of the missing ones; not one byte is changed
                let mut left = &got[..];
                for part in core::iter::once(&want[..3]).chain(want[3..].chunks(DATA_MAX)) {
                    left = left.strip_prefix(part).or_else(|| left.strip_prefix(b"\n")?.strip_prefix(part)).unwrap_or(left);
                }
                assert!(left.is_empty(), "damaged data got through: {i} {left:?}");
            }
        }
    }
}
