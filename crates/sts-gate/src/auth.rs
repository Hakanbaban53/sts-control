//! Pairing and sessions: only a known device reaches the machine.
//!
//! - The QR label on the enclosure holds a secret code of this machine. Pressing the pairing button on the machine opens
//!   a window of [`PAIR_S`] seconds in which a device that knows the code gets its own key. The key does not go over the network:
//!   both sides derive it from the same code and two random numbers.
//! - At later logins the device proves that it knows its key (HMAC). Every command in the session is signed too: someone who
//!   gets between the two on the network can neither add a command nor repeat an old one.
//! - The content is not encrypted: someone on the network can read the position and the cutting lines.

use alloc::string::String;
use alloc::vec::Vec;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// How long pairing stays open (seconds).
pub const PAIR_S: f64 = 120.0;
/// Pairing closes after this many wrong codes in one opening.
pub const PAIR_TRIES: u8 = 5;
/// Most devices that can be paired.
pub const DEVICES_MAX: usize = 16;
/// Length of a command's signature.
pub const TAG: usize = 8;

pub type Key = [u8; 32];
pub type Nonce = [u8; 16];
pub type DeviceId = [u8; 8];

fn hmac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    parts.iter().for_each(|p| m.update(p));
    m
}

/// `use_for`: so that values made from the same key cannot stand in for each other.
pub fn derive(key: &[u8], use_for: &str, server: &Nonce, client: &Nonce) -> Key {
    hmac(key, &[use_for.as_bytes(), &[0], server, client]).finalize().into_bytes().into()
}

/// A comparison whose time does not depend on the content.
pub fn proves(key: &[u8], use_for: &str, server: &Nonce, client: &Nonce, proof: &[u8]) -> bool {
    hmac(key, &[use_for.as_bytes(), &[0], server, client]).verify_slice(proof).is_ok()
}

/// Signature of the messages in one direction; the counter prevents repeats.
#[derive(Clone, Debug)]
pub struct Session {
    key: Key,
    count: u64,
}

impl Session {
    pub fn new(device: &Key, server: &Nonce, client: &Nonce) -> Self {
        Self { key: derive(device, "session", server, client), count: 0 }
    }

    fn next(&mut self, kind: u8, body: &[u8]) -> Hmac<Sha256> {
        self.count += 1;
        hmac(&self.key, &[&self.count.to_be_bytes(), &[kind], body])
    }

    pub fn sign(&mut self, kind: u8, body: &[u8]) -> [u8; TAG] {
        let t = self.next(kind, body).finalize().into_bytes();
        core::array::from_fn(|i| t[i])
    }

    /// Hides the content of the next message (the last one opened if `sent`); applying it again reveals it. It is not a signature.
    pub(crate) fn hide(&self, sent: bool, body: &mut [u8]) {
        let n = self.count + u64::from(!sent);
        for (i, c) in body.chunks_mut(32).enumerate() {
            let k = hmac(&self.key, &[b"hide", &n.to_be_bytes(), &[i.to_le_bytes()[0]]]).finalize().into_bytes();
            c.iter_mut().zip(k).for_each(|(b, k)| *b ^= k);
        }
    }

    /// Checks a signature and splits it off.
    pub fn open<'a>(&mut self, kind: u8, signed: &'a [u8]) -> Option<&'a [u8]> {
        let (body, tag) = signed.split_at_checked(signed.len().checked_sub(TAG)?)?;
        self.next(kind, body).verify_truncated_left(tag).is_ok().then_some(body)
    }
}

/// The secret code on the label: 16 characters, 80 bits. Letters that are easy to mix up (I, L, O, U) are not used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret([u8; 10]);

const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl Secret {
    /// Letters in the code.
    pub const LEN: usize = 16;
    /// Comes before the code in the link of the QR. A browser does not send what follows a `#`.
    pub const LINK: &str = "#e=";

    /// A typed letter as it is printed on the label. A Turkish keyboard has an `ı` and an `İ` too.
    fn letter(c: char) -> Option<char> {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' | 'ı' | 'İ' => '1',
            c => c,
        };
        LETTERS.iter().any(|l| char::from(*l) == c).then_some(c)
    }

    /// The letters of a code that is being typed or was pasted, without dashes, spaces and what cannot be in a code.
    pub fn letters(text: &str) -> impl Iterator<Item = char> {
        text.chars().filter_map(Self::letter)
    }

    pub fn new(random: [u8; 10]) -> Self {
        Self(random)
    }
    pub fn bytes(&self) -> &[u8; 10] {
        &self.0
    }

    /// "7KQ2-M9ZD-…"
    pub fn text(&self) -> String {
        let bits = self.0.iter().fold(0u128, |a, b| a << 8 | u128::from(*b));
        let mut s = String::new();
        for i in 0..Self::LEN {
            if i > 0 && i % 4 == 0 {
                s.push('-');
            }
            s.push(char::from(LETTERS[(bits >> (75 - 5 * i)) as usize & 31]));
        }
        s
    }

    /// Reads a code typed by hand or the link in the QR. Case, spaces and dashes do not matter.
    pub fn parse(text: &str) -> Option<Self> {
        let code = text.rsplit_once(Self::LINK).map_or(text, |(_, c)| c);
        let mut bits = 0u128;
        let mut n = 0;
        for c in code.chars().filter(|c| !matches!(c, '-' | ' ')) {
            let c = Self::letter(c)?;
            bits = bits << 5 | LETTERS.iter().position(|l| char::from(*l) == c)? as u128;
            n += 1;
            if n > Self::LEN {
                return None;
            }
        }
        (n == Self::LEN).then(|| Self(core::array::from_fn(|i| (bits >> (72 - 8 * i)).to_le_bytes()[0])))
    }
}

/// A paired device (on the network card) or machine (in the app).
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: DeviceId,
    pub key: Key,
    pub name: String,
}

/// Packs the device list into one piece to write it to memory: `[id 8][key 32][name length 1][name]…`
pub fn pack(devices: &[Device]) -> Vec<u8> {
    let mut b = Vec::new();
    for d in devices {
        let name = crate::frame::clip(&d.name);
        b.extend_from_slice(&d.id);
        b.extend_from_slice(&d.key);
        b.push(crate::frame::len8(name.len()));
        b.extend_from_slice(name.as_bytes());
    }
    b
}

/// Takes as much as can be read from a damaged record.
pub fn unpack(mut b: &[u8]) -> Vec<Device> {
    let mut v = Vec::new();
    while let Some((head, rest)) = b.split_first_chunk::<41>() {
        let n = usize::from(head[40]);
        let Some((name, rest)) = rest.split_at_checked(n) else { break };
        let (id, key) = (core::array::from_fn(|i| head[i]), core::array::from_fn(|i| head[8 + i]));
        v.push(Device { id, key, name: String::from_utf8_lossy(name).into_owned() });
        b = rest;
    }
    v.truncate(DEVICES_MAX);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn label_code_survives_typing() {
        let s = Secret::new([0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0, 0x0F, 0xFF]);
        let t = s.text();
        assert_eq!(t.len(), 19);
        assert_eq!(Secret::parse(&t), Some(s.clone()));
        assert_eq!(Secret::parse(&t.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l")), Some(s.clone()));
        assert_eq!(Secret::parse(&t.to_lowercase().replace('1', "ı")), Some(s.clone()), "Turkish keyboard");
        assert_eq!(Secret::letters(" 7kq2-iıİl o.ü ").collect::<String>(), "7KQ211110");
        assert_eq!(Secret::parse(&format!("http://sts17.local/#e={}", t.replace('-', ""))), Some(s));
        for bad in ["", "1234", "http://sts17.local/", &format!("{t}7"), "UUUU-UUUU-UUUU-UUUU"] {
            assert_eq!(Secret::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn signatures_catch_change_replay_and_reorder() {
        let new = || Session::new(&[7; 32], &[1; 16], &[2; 16]);
        let (mut a, mut b) = (new(), new());
        let seal = |s: &mut Session, body: &[u8]| [body, &s.sign(4, body)].concat();
        let (one, two) = (seal(&mut a, b"G0 X1"), seal(&mut a, b"M3"));
        assert_eq!(b.clone().open(4, &two), None, "the order cannot be skipped");
        assert_eq!(b.clone().open(5, &one), None, "the kind cannot be changed");
        assert_eq!(b.open(4, &one), Some(&b"G0 X1"[..]));
        assert_eq!(b.clone().open(4, &one), None, "cannot be replayed");
        let mut bad = two.clone();
        bad[0] ^= 1;
        assert_eq!(b.clone().open(4, &bad), None);
        assert_eq!(b.open(4, &two), Some(&b"M3"[..]));
        assert_eq!(b.open(4, b"kisa"), None);
    }

    #[test]
    fn device_list_round_trips_and_ignores_torn_end() {
        let d = |n: u8, name: &str| Device { id: [n; 8], key: [n; 32], name: name.into() };
        let v = [d(1, "Atölye telefonu"), d(2, "")];
        let b = pack(&v);
        assert_eq!(unpack(&b), v);
        assert_eq!(unpack(&b[..b.len() - 3]), v[..1]);
    }
}
