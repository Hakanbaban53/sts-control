//! Message format: `[kind: 1 byte][length: 2 bytes, big endian][content]`.

use crate::auth::{DeviceId, Nonce, Session, TAG};
use crate::lan::Ip;
use crate::update::Update;
use alloc::string::String;
use alloc::vec::Vec;

/// Goes up on an incompatible change; both sides say their version.
pub const PROTO: u8 = 2;
/// Data in one [`ToGate::Package`] message.
pub const PACKAGE_CHUNK: usize = 4000;
/// Largest content of a message.
pub const MAX: usize = 4096;
/// Longest device name (bytes).
pub const NAME_MAX: usize = 48;
/// Default TCP port.
pub const PORT: u16 = 7717;

/// From the app to the network card.
#[derive(Clone, Debug, PartialEq)]
pub enum ToGate {
    /// First message. `device`: identity of this device, `nonce`: a new random number for every connection.
    Hello {
        proto: u8,
        device: DeviceId,
        nonce: Nonce,
        name: String,
    },
    /// Proof of knowing the key, in answer to [`FromGate::Challenge`]. Every message after this is signed.
    Proof([u8; 32]),
    /// Proof of knowing the code on the label: pair this device.
    Pair([u8; 32]),
    Take(Take),
    Release,
    /// Bytes for grblHAL. Accepted only from the device in control.
    Data(Vec<u8>),
    /// Cut motion and torch at once. Works whoever is in control.
    Stop,
    /// I am here. Comes every half second.
    Beat,
    /// A file is being uploaded to the board (YMODEM): no status queries or other bytes in between.
    Raw(bool),
    /// Remove a paired device. Accepted only from the device in control.
    Forget(DeviceId),
    /// The piece of the update package that starts at byte `at`. Accepted only from the device in control.
    Package {
        at: u32,
        data: Vec<u8>,
    },
    /// Install the package that passed the check.
    Install,
    /// The Wi-Fi the network card should join; an empty name clears the setting. The content is hidden with the session key. Accepted only from the device in control.
    Wifi {
        ssid: String,
        pass: String,
    },
}

/// How control should be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    /// Only if nobody has it. The app sends this by itself after connecting.
    IfFree,
    /// Do not take it while the other device is sending a job line by line; answer [`Refusal::Streaming`].
    Ask,
    /// Stop a job that is being sent line by line.
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    /// Nobody is in control.
    Free,
    Mine,
    /// Another device is in control: its name and for how many seconds.
    Other {
        name: String,
        secs: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Versions of the app and the network card do not match.
    Version,
    /// This device is not paired with the machine (or was removed).
    NotPaired,
    /// The pairing button on the machine was not pressed, or its time has run out.
    PairClosed,
    /// The code on the label is wrong.
    WrongCode,
    /// An update is being installed, no commands are taken until it ends.
    Updating,
    /// You are not in control.
    NotOwner,
    /// The other device is uploading a file, control can be taken when it ends.
    Uploading,
    /// The other device is sending a job line by line: taking control stops the job.
    Streaming,
    /// This command is not accepted over the network, it needs the USB cable (e.g. firmware upload mode).
    UsbOnly,
    /// The machine is controlled by the computer on the USB cable.
    UsbOwner,
}

/// State of the network card on the network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Net {
    pub cable: Option<Ip>,
    pub wifi: Option<Ip>,
    /// The machine has opened its own Wi-Fi: its name.
    pub own: Option<String>,
    /// The saved Wi-Fi network; empty if there is none.
    pub ssid: String,
}

/// From the network card to the app.
#[derive(Clone, Debug, PartialEq)]
pub enum FromGate {
    /// `machine`: identity of the machine (the app finds its key by it), `nonce`: new for every connection.
    Challenge {
        machine: DeviceId,
        nonce: Nonce,
    },
    Welcome {
        model: String,
    },
    /// Paired devices.
    Devices(Vec<(DeviceId, String)>),
    Role(Role),
    /// Bytes from grblHAL.
    Data(Vec<u8>),
    Refused(Refusal),
    Update(Update),
    Net(Net),
}

const WIFI: u8 = 0x0D;

/// A length as it goes on the wire. Callers cut their data to the limit first; one that did not would send the largest number.
pub(crate) fn len8(n: usize) -> u8 {
    u8::try_from(n).unwrap_or(u8::MAX)
}

pub(crate) fn len16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

fn frame(kind: u8, body: &[u8], out: &mut Vec<u8>) {
    let n = body.len().min(MAX + TAG);
    out.push(kind);
    out.extend_from_slice(&len16(n).to_be_bytes());
    out.extend_from_slice(&body[..n]);
}

/// Cuts a name at the limit without splitting a character.
pub(crate) fn clip(name: &str) -> &str {
    let mut n = name.len().min(NAME_MAX);
    while !name.is_char_boundary(n) {
        n -= 1;
    }
    &name[..n]
}

pub(crate) fn text(b: &[u8]) -> String {
    // It will be shown on screen: control characters are dropped
    clip(&String::from_utf8_lossy(b)).chars().filter(|c| !c.is_control()).collect()
}

impl ToGate {
    /// `session`: after the login every message is signed.
    pub fn encode(&self, session: Option<&mut Session>, out: &mut Vec<u8>) {
        let mut session = session;
        let mut wifi = Vec::new();
        if let ToGate::Wifi { ssid, pass } = self {
            let (ssid, pass) = (clip(ssid), pass.as_bytes());
            wifi = [&[len8(ssid.len())], ssid.as_bytes(), &pass[..pass.len().min(64)]].concat();
            if let Some(s) = &session {
                s.hide(false, &mut wifi);
            }
        }
        let mut frame = |kind: u8, body: &[u8], out: &mut Vec<u8>| match session.as_deref_mut() {
            Some(s) => frame(kind, &[body, &s.sign(kind, body)].concat(), out),
            None => frame(kind, body, out),
        };
        match self {
            ToGate::Hello { proto, device, nonce, name } => {
                let mut b = Vec::from([*proto]);
                b.extend_from_slice(device);
                b.extend_from_slice(nonce);
                b.extend_from_slice(clip(name).as_bytes());
                frame(0x01, &b, out);
            }
            ToGate::Proof(p) => frame(0x08, p, out),
            ToGate::Pair(p) => frame(0x09, p, out),
            ToGate::Forget(id) => frame(0x0A, id, out),
            ToGate::Package { at, data } => frame(0x0B, &[&at.to_be_bytes()[..], data].concat(), out),
            ToGate::Install => frame(0x0C, &[], out),
            ToGate::Wifi { .. } => frame(WIFI, &wifi, out),
            ToGate::Take(how) => frame(0x02, &[*how as u8], out),
            ToGate::Release => frame(0x03, &[], out),
            ToGate::Data(d) => {
                for part in d.chunks(MAX) {
                    frame(0x04, part, out);
                }
            }
            ToGate::Stop => frame(0x05, &[], out),
            ToGate::Beat => frame(0x06, &[], out),
            ToGate::Raw(on) => frame(0x07, &[u8::from(*on)], out),
        }
    }

    fn decode(kind: u8, b: &[u8]) -> Option<Self> {
        Some(match kind {
            // The version is always the first byte, so that an old app can be told to update too
            0x01 if b.first() != Some(&PROTO) => ToGate::Hello { proto: *b.first()?, device: [0; 8], nonce: [0; 16], name: String::new() },
            0x01 => ToGate::Hello { proto: PROTO, device: b.get(1..9)?.try_into().ok()?, nonce: b.get(9..25)?.try_into().ok()?, name: text(&b[25..]) },
            0x08 => ToGate::Proof(b.try_into().ok()?),
            0x09 => ToGate::Pair(b.try_into().ok()?),
            0x0A => ToGate::Forget(b.try_into().ok()?),
            0x0B => ToGate::Package { at: u32::from_be_bytes(b.get(..4)?.try_into().ok()?), data: b[4..].into() },
            0x0C => ToGate::Install,
            WIFI => {
                let (n, b) = b.split_first()?;
                let (ssid, pass) = b.split_at_checked(usize::from(*n))?;
                ToGate::Wifi { ssid: core::str::from_utf8(ssid).ok()?.into(), pass: core::str::from_utf8(pass).ok()?.into() }
            }
            0x02 => ToGate::Take(*[Take::IfFree, Take::Ask, Take::Stop].get(usize::from(*b.first()?))?),
            0x03 => ToGate::Release,
            0x04 => ToGate::Data(b.into()),
            0x05 => ToGate::Stop,
            0x06 => ToGate::Beat,
            0x07 => ToGate::Raw(b.first() == Some(&1)),
            _ => return None,
        })
    }
}

impl FromGate {
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            FromGate::Update(u) => frame(0x87, &u.encode(), out),
            FromGate::Net(n) => {
                let own = clip(n.own.as_deref().unwrap_or(""));
                let b = [&n.cable.unwrap_or_default()[..], &n.wifi.unwrap_or_default(), &[len8(own.len())], own.as_bytes(), clip(&n.ssid).as_bytes()].concat();
                frame(0x88, &b, out);
            }
            FromGate::Challenge { machine, nonce } => frame(0x85, &[&machine[..], nonce].concat(), out),
            FromGate::Welcome { model } => frame(0x81, clip(model).as_bytes(), out),
            FromGate::Devices(v) => {
                let mut b = Vec::new();
                for (id, name) in v {
                    let name = clip(name);
                    b.extend_from_slice(id);
                    b.push(len8(name.len()));
                    b.extend_from_slice(name.as_bytes());
                }
                frame(0x86, &b, out);
            }
            FromGate::Role(r) => match r {
                Role::Free => frame(0x82, &[0], out),
                Role::Mine => frame(0x82, &[1], out),
                Role::Other { name, secs } => {
                    let mut b = Vec::from([2]);
                    b.extend_from_slice(&secs.to_be_bytes());
                    b.extend_from_slice(clip(name).as_bytes());
                    frame(0x82, &b, out);
                }
            },
            FromGate::Data(d) => {
                for part in d.chunks(MAX) {
                    frame(0x83, part, out);
                }
            }
            FromGate::Refused(r) => frame(
                0x84,
                &[match r {
                    Refusal::Version => 1,
                    Refusal::NotOwner => 2,
                    Refusal::Uploading => 3,
                    Refusal::Streaming => 4,
                    Refusal::UsbOnly => 5,
                    Refusal::NotPaired => 6,
                    Refusal::PairClosed => 7,
                    Refusal::WrongCode => 8,
                    Refusal::Updating => 9,
                    Refusal::UsbOwner => 10,
                }],
                out,
            ),
        }
    }

    fn decode(kind: u8, b: &[u8]) -> Option<Self> {
        Some(match kind {
            0x85 => FromGate::Challenge { machine: b.get(..8)?.try_into().ok()?, nonce: b.get(8..24)?.try_into().ok()? },
            0x87 => FromGate::Update(Update::decode(b)?),
            0x88 => {
                let ip = |at: usize| b.get(at..at + 4)?.first_chunk::<4>().copied().filter(|i| *i != [0; 4]);
                let (own, ssid) = b.get(9..)?.split_at_checked(usize::from(b[8]))?;
                FromGate::Net(Net { cable: ip(0), wifi: ip(4), own: (!own.is_empty()).then(|| text(own)), ssid: text(ssid) })
            }
            0x81 => FromGate::Welcome { model: text(b) },
            0x86 => {
                let (mut v, mut b) = (Vec::new(), b);
                while let Some((head, rest)) = b.split_first_chunk::<9>() {
                    let (name, rest) = rest.split_at_checked(usize::from(head[8]))?;
                    v.push((core::array::from_fn(|i| head[i]), text(name)));
                    b = rest;
                }
                FromGate::Devices(v)
            }
            0x82 => FromGate::Role(match b.first()? {
                0 => Role::Free,
                1 => Role::Mine,
                2 => Role::Other { secs: u32::from_be_bytes(b.get(1..5)?.try_into().ok()?), name: text(&b[5..]) },
                _ => return None,
            }),
            0x83 => FromGate::Data(b.into()),
            0x84 => FromGate::Refused(match b.first()? {
                1 => Refusal::Version,
                2 => Refusal::NotOwner,
                3 => Refusal::Uploading,
                4 => Refusal::Streaming,
                5 => Refusal::UsbOnly,
                6 => Refusal::NotPaired,
                7 => Refusal::PairClosed,
                8 => Refusal::WrongCode,
                9 => Refusal::Updating,
                10 => Refusal::UsbOwner,
                _ => return None,
            }),
            _ => return None,
        })
    }
}

/// Extracts messages from bytes that arrive in pieces.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
    session: Option<Session>,
}

/// The other side does not speak this format or a signature does not match: the connection must be closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Garbage;

impl Decoder {
    /// From now on every incoming message must be signed.
    pub fn secure(&mut self, s: Session) {
        self.session = Some(s);
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    fn next(&mut self, kinds: core::ops::RangeInclusive<u8>) -> Result<Option<(u8, Vec<u8>)>, Garbage> {
        let Some(&kind) = self.buf.first() else { return Ok(None) };
        if !kinds.contains(&kind) {
            return Err(Garbage);
        }
        let Some(head) = self.buf.get(1..3) else { return Ok(None) };
        let n = usize::from(u16::from_be_bytes([head[0], head[1]]));
        if n > MAX + TAG {
            return Err(Garbage);
        }
        if self.buf.len() < 3 + n {
            return Ok(None);
        }
        let body = self.buf[3..3 + n].to_vec();
        self.buf.drain(..3 + n);
        Ok(Some((kind, body)))
    }

    /// The next message from the app. An unknown kind (a newer version) is skipped.
    pub fn to_gate(&mut self) -> Result<Option<ToGate>, Garbage> {
        while let Some((k, b)) = self.next(0x01..=0x3F)? {
            let mut plain;
            let b = match &mut self.session {
                Some(s) if k == WIFI => {
                    plain = s.open(k, &b).ok_or(Garbage)?.to_vec();
                    s.hide(true, &mut plain);
                    &plain
                }
                Some(s) => s.open(k, &b).ok_or(Garbage)?,
                None => &b,
            };
            if let Some(m) = ToGate::decode(k, b) {
                return Ok(Some(m));
            }
        }
        Ok(None)
    }

    /// The next message from the network card.
    pub fn from_gate(&mut self) -> Result<Option<FromGate>, Garbage> {
        while let Some((k, b)) = self.next(0x81..=0xBF)? {
            if let Some(m) = FromGate::decode(k, &b) {
                return Ok(Some(m));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn frames_survive_being_split_anywhere() {
        let msgs = vec![
            ToGate::Hello { proto: PROTO, device: [3; 8], nonce: [4; 16], name: "Atölye telefonu".into() },
            ToGate::Take(Take::IfFree),
            ToGate::Take(Take::Stop),
            ToGate::Data(b"G1 X10\n?\x18".to_vec()),
            ToGate::Raw(true),
            ToGate::Stop,
        ];
        let mut wire = Vec::new();
        msgs.iter().for_each(|m| m.encode(None, &mut wire));
        for step in [1, 2, 7, wire.len()] {
            let (mut d, mut got) = (Decoder::default(), Vec::new());
            for part in wire.chunks(step) {
                d.push(part);
                while let Some(m) = d.to_gate().unwrap() {
                    got.push(m);
                }
            }
            assert_eq!(got, msgs, "{step} bytes");
        }
        let back = vec![
            FromGate::Challenge { machine: [9; 8], nonce: [1; 16] },
            FromGate::Welcome { model: "sts17".into() },
            FromGate::Devices(vec![([1; 8], "PC".into()), ([2; 8], String::new())]),
            FromGate::Role(Role::Other { name: "PC".into(), secs: 70_000 }),
            FromGate::Refused(Refusal::Streaming),
            FromGate::Net(Net { cable: Some([192, 168, 1, 7]), wifi: None, own: Some("STS17-AB12".into()), ssid: "Workshop".into() }),
            FromGate::Net(Net::default()),
        ];
        let mut wire = Vec::new();
        back.iter().for_each(|m| m.encode(&mut wire));
        let mut d = Decoder::default();
        d.push(&wire);
        let got: Vec<_> = core::iter::from_fn(|| d.from_gate().unwrap()).collect();
        assert_eq!(got, back);
    }

    #[test]
    fn signed_messages_open_and_unsigned_ones_close_the_link() {
        let key = || Session::new(&[5; 32], &[1; 16], &[2; 16]);
        let (mut tx, mut wire, mut d) = (key(), Vec::new(), Decoder::default());
        d.secure(key());
        ToGate::Data(vec![b'x'; MAX * 2 + 5]).encode(Some(&mut tx), &mut wire);
        let wifi = ToGate::Wifi { ssid: "Atölye ağı".into(), pass: "a long password 1234567890 a long password".into() };
        wifi.encode(Some(&mut tx), &mut wire);
        assert!(!wire.windows(6).any(|w| w == b"password"), "the password does not go over the network in the clear");
        ToGate::Stop.encode(Some(&mut tx), &mut wire);
        d.push(&wire);
        let got: Vec<_> = core::iter::from_fn(|| d.to_gate().unwrap()).collect();
        assert_eq!(got.len(), 5);
        assert_eq!(got[3..], [wifi, ToGate::Stop]);
        let mut wire = Vec::new();
        ToGate::Data(b"M3\n".to_vec()).encode(None, &mut wire);
        d.push(&wire);
        assert_eq!(d.to_gate(), Err(Garbage));
    }

    #[test]
    fn long_data_is_split_and_foreign_talk_is_rejected() {
        let mut wire = Vec::new();
        ToGate::Data(vec![b'x'; MAX * 2 + 5]).encode(None, &mut wire);
        let mut d = Decoder::default();
        d.push(&wire);
        let n: usize = core::iter::from_fn(|| d.to_gate().unwrap()).map(|m| if let ToGate::Data(b) = m { b.len() } else { 0 }).sum();
        assert_eq!(n, MAX * 2 + 5);
        let mut d = Decoder::default();
        d.push(b"GET / HTTP/1.1\r\n");
        assert_eq!(d.to_gate(), Err(Garbage));
    }

    #[test]
    fn names_are_clipped_and_cleaned() {
        let mut wire = Vec::new();
        ToGate::Hello { proto: PROTO, device: [0; 8], nonce: [0; 16], name: format_name() }.encode(None, &mut wire);
        let mut d = Decoder::default();
        d.push(&wire);
        let Some(ToGate::Hello { name, .. }) = d.to_gate().unwrap() else { panic!() };
        assert!(name.len() <= NAME_MAX && !name.contains('\n') && name.starts_with("ğğ"));
    }
    fn format_name() -> String {
        let mut s = String::from("ğğ\n");
        (0..60).for_each(|_| s.push('ş'));
        s
    }
}
