//! Sends the software of the main Pico and of the head card behind it over the existing link (USB or the network card's cable).
//! The head card has no link to the outside: the main Pico passes its part on over the serial line between them.
//!
//! Every step is one `$STSU=` line that waits for "ok". The Pico writes the data to its idle slot and checks the
//! signature and the digest itself too. A new version is tried first: the Pico restarts, and unless the link is set up again and
//! [`CONFIRM`] is sent, it goes back to the old one by itself after about 17 seconds. Other side: `firmware/pico/grblhal/sts17_update.c`.

use crate::{Hex, Part};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;

/// Trial boot of the new version.
pub const TRY: &str = "$STSU=R";
/// Makes the version on trial permanent.
pub const CONFIRM: &str = "$STSU=O";
/// After [`CONFIRM`]: the main Pico, and the head card if there is one, are permanent.
pub const KEPT: &str = "[STSU:DONE]";
/// Data in one line. A grblHAL line is limited to 255 characters.
const CHUNK: usize = 112;

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Begin,
    Head(usize),
    /// The next part is the head card's.
    HeadCard,
    Data(usize),
    End,
    Done,
}

/// `read(offset from the start, buffer)`: first the header, then the part is read from here.
pub struct Sender {
    head: usize,
    /// Offset and length of the part being sent: the main Pico's first.
    part: (usize, usize),
    /// Then the head card's.
    head_card: Option<(usize, usize)>,
    total: usize,
    sent: usize,
    at: At,
    waiting: bool,
    why: Option<String>,
}

impl Sender {
    /// `head`: length of the header.
    pub fn new(head: usize, main: &Part, head_card: Option<&Part>) -> Self {
        let place = |p: &Part| (p.at, p.len as usize);
        let head_card = head_card.map(place);
        let total = main.len as usize + head_card.map_or(0, |p| p.1);
        Self { head, part: place(main), head_card, total, sent: 0, at: At::Begin, waiting: false, why: None }
    }

    /// The next line to send. None while waiting for an answer and once finished.
    pub fn next(&mut self, read: &mut dyn FnMut(usize, &mut [u8])) -> Option<String> {
        if self.waiting || self.at == At::Done {
            return None;
        }
        self.waiting = true;
        let mut take = |from: usize, left: usize| {
            let mut b = vec![0; left.min(CHUNK)];
            read(from, &mut b);
            b
        };
        let (part, len) = self.part;
        Some(match self.at {
            At::Begin => "$STSU=B".to_string(),
            At::Head(n) => format!("$STSU=H{}", Hex(&take(n, self.head - n))),
            At::HeadCard => "$STSU=K".to_string(),
            At::Data(n) => format!("$STSU=D{n:08x}{}", Hex(&take(part + n, len - n))),
            At::End | At::Done => "$STSU=E".to_string(),
        })
    }

    /// A line from the board. `Err`: the board refused, with the reason as text.
    pub fn reply(&mut self, line: &str) -> Result<(), String> {
        let line = line.trim();
        if let Some(w) = line.strip_prefix("[STSU:").and_then(|w| w.strip_suffix(']')) {
            self.why = Some(w.to_string());
        } else if line.starts_with("error:") {
            return Err(self.why.take().unwrap_or_else(|| line.to_string()));
        } else if line == "ok" && self.waiting {
            self.waiting = false;
            let why = self.why.take();
            self.at = match self.at {
                At::Begin => At::Head(0),
                At::Head(n) if n + CHUNK < self.head => At::Head(n + CHUNK),
                // No head card on this machine: its part is skipped
                At::HeadCard if why.as_deref() == Some("NONE") => At::Done,
                At::Head(_) | At::HeadCard => At::Data(0),
                At::Data(n) if n + CHUNK < self.part.1 => {
                    self.sent += CHUNK;
                    At::Data(n + CHUNK)
                }
                At::Data(n) => {
                    self.sent += self.part.1 - n;
                    At::End
                }
                At::End => match self.head_card.take() {
                    Some(p) => {
                        self.part = p;
                        At::HeadCard
                    }
                    None => At::Done,
                },
                At::Done => At::Done,
            };
        }
        Ok(())
    }

    pub fn done(&self) -> bool {
        self.at == At::Done
    }

    /// 0..1
    pub fn progress(&self) -> f32 {
        if self.done() { 1.0 } else { self.sent as f32 / self.total.max(1) as f32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Role;

    #[test]
    fn sends_head_then_parts_one_line_at_a_time() {
        let file: alloc::vec::Vec<u8> = (0..900u32).map(|i| i.to_le_bytes()[0]).collect();
        let part = Part { role: Role::Main, len: 300, sha256: [0; 32], at: 500 };
        let head_part = Part { role: Role::Head, len: 90, at: 800, ..part.clone() };
        let mut s = Sender::new(200, &part, Some(&head_part));
        let mut read = |at: usize, b: &mut [u8]| b.copy_from_slice(&file[at..at + b.len()]);
        let (mut head, mut body, mut bodies) = (String::new(), String::new(), alloc::vec![]);
        assert_eq!(s.next(&mut read).as_deref(), Some("$STSU=B"));
        assert_eq!(s.next(&mut read), None, "no second line before the answer");
        s.reply("ok").unwrap();
        while let Some(l) = s.next(&mut read) {
            assert!(l.len() < 255);
            match (l.strip_prefix("$STSU=H"), l.strip_prefix("$STSU=D")) {
                (Some(h), _) => head += h,
                (_, Some(d)) => {
                    assert_eq!(usize::from_str_radix(&d[..8], 16).unwrap(), body.len() / 2);
                    body += &d[8..];
                }
                _ if l == "$STSU=E" => bodies.push(core::mem::take(&mut body)),
                _ => assert_eq!((l.as_str(), bodies.len()), ("$STSU=K", 1)),
            }
            s.reply("<Idle|MPos:0,0,0>").unwrap();
            s.reply("ok").unwrap();
        }
        assert!(s.done());
        assert_eq!(head, Hex(&file[..200]).to_string());
        assert_eq!(bodies, [Hex(&file[500..800]).to_string(), Hex(&file[800..890]).to_string()]);
    }

    #[test]
    fn head_part_is_skipped_when_the_card_is_not_fitted() {
        let part = Part { role: Role::Main, len: 1, sha256: [0; 32], at: 10 };
        let mut s = Sender::new(10, &part, Some(&part));
        while let Some(l) = s.next(&mut |_, _| ()) {
            assert!(!s.done());
            if l == "$STSU=K" {
                s.reply("[STSU:NONE]").unwrap();
            }
            s.reply("ok").unwrap();
        }
        assert!(s.done() && s.progress() == 1.0);
    }

    #[test]
    fn tells_why_the_board_refused() {
        let mut s = Sender::new(10, &Part { role: Role::Main, len: 1, sha256: [0; 32], at: 10 }, None);
        s.next(&mut |_, _| ());
        s.reply("[STSU:MODEL]").unwrap();
        assert_eq!(s.reply("error:90"), Err("MODEL".into()));
    }
}
