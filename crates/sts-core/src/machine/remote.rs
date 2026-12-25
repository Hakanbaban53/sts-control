//! The connection that talks to the network card ([`Remote`]) and the card's counterpart on a computer (`Host`).
//!
//! Message format, pairing and the rules of control are in `sts-gate`; the network card's software uses it too.

use crate::controller::Transport;
use crate::t;
use std::io;
use sts_gate::auth::{self, Device, DeviceId, Nonce, Secret, Session};
use sts_gate::frame::PACKAGE_CHUNK;
use sts_gate::{Decoder, FromGate, Net, PROTO, Refusal, Role, Take, ToGate, Update, Why};
use sts_package::Reject;

/// Interval of the sign of life (seconds). If it stops, the network card takes this device for disconnected.
const BEAT_S: f64 = 0.5;
/// Package data sent ahead of what the card has written. The network card has little memory.
const PACKAGE_AHEAD: usize = 4 * PACKAGE_CHUNK;

/// From the hardware random number generator.
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("no random number generator");
    b
}

/// This device: its identity, the name other devices see, and the machines it is paired with.
#[derive(Clone, Debug, Default)]
pub struct Me {
    pub id: DeviceId,
    pub name: String,
    pub machines: Vec<Device>,
}

impl Me {
    /// Puts a newly paired machine at the top of the list.
    pub fn add(&mut self, m: Device) {
        self.machines.retain(|x| x.id != m.id);
        self.machines.insert(0, m);
    }
}

/// The app's connection to the network card. Takes control by itself when nobody has it ([`Remote::only_watch`]: does not);
/// watches if another device does.
pub struct Remote {
    take: bool,
    link: Box<dyn Transport>,
    me: Me,
    /// The code on the label: if given, pairs on this connection.
    code: Option<Secret>,
    nonce: Nonce,
    /// Key and machine; turns into a session once the login is accepted.
    login: Option<(Device, Nonce)>,
    session: Option<Session>,
    paired: Option<Device>,
    dec: Decoder,
    data: Vec<u8>,
    role: Role,
    devices: Vec<(DeviceId, String)>,
    net: Option<Net>,
    update: Option<Update>,
    /// The package being sent, and up to which byte it has been sent.
    package: Option<(Vec<u8>, usize)>,
    refusal: Option<Refusal>,
    last_beat: f64,
    now: f64,
    /// When the network card itself last spoke; it speaks once a second.
    heard: f64,
}

impl Remote {
    /// `link`: TCP or WebSocket.
    pub fn new(link: Box<dyn Transport>, me: Me, code: Option<Secret>) -> io::Result<Self> {
        let nonce = random();
        let hello = ToGate::Hello { proto: PROTO, device: me.id, nonce, name: me.name.clone() };
        let mut r = Self {
            take: true,
            link,
            me,
            code,
            nonce,
            login: None,
            session: None,
            paired: None,
            dec: Decoder::default(),
            data: Vec::new(),
            role: Role::Free,
            devices: Vec::new(),
            net: None,
            update: None,
            package: None,
            refusal: None,
            last_beat: f64::NEG_INFINITY,
            now: 0.0,
            heard: 0.0,
        };
        r.send(&hello)?;
        Ok(r)
    }

    /// `addr`: "sts17.local", "192.168.1.20" or "192.168.1.20:7717".
    pub fn connect(addr: &str, me: Me, code: Option<Secret>) -> io::Result<Self> {
        Self::new(Box::new(crate::tcp::Tcp::open(addr, sts_gate::PORT)?), me, code)
    }

    /// Goes on with the login. `true`: the machine has let this device in.
    pub fn login(&mut self, now: f64) -> io::Result<bool> {
        self.tick(now);
        self.pull()?;
        Ok(self.session.is_some())
    }

    /// Leaves control where it is: it is taken when the user says so.
    pub fn only_watch(mut self) -> Self {
        self.take = false;
        self
    }

    fn send(&mut self, m: &ToGate) -> io::Result<()> {
        let mut b = Vec::new();
        m.encode(self.session.as_mut(), &mut b);
        self.link.write(&b)
    }

    /// After the login. A command sent earlier is dropped: none is accepted before that anyway.
    fn command(&mut self, m: ToGate) -> io::Result<()> {
        if self.session.is_some() { self.send(&m) } else { Ok(()) }
    }

    fn pull(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 4096];
        // If the connection has closed, handle what came last first: the reason for a refusal is there
        let end = loop {
            match self.link.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => self.dec.push(&buf[..n]),
                Err(e) => break Err(e),
            }
        };
        let bad = |t: &str| io::Error::new(io::ErrorKind::InvalidData, t.to_string());
        while let Some(m) = self.dec.from_gate().map_err(|_| bad(t!("The device at this address is not an STS network card")))? {
            self.heard = self.now;
            match m {
                FromGate::Challenge { machine, nonce } => self.answer(machine, &nonce)?,
                FromGate::Welcome { model } => {
                    let Some((mut d, theirs)) = self.login.take() else { continue };
                    self.session = Some(Session::new(&d.key, &theirs, &self.nonce));
                    if self.code.take().is_some() {
                        d.name = model;
                        self.paired = Some(d);
                    }
                    if self.take {
                        self.send(&ToGate::Take(Take::IfFree))?;
                    }
                }
                FromGate::Data(d) => self.data.extend(d),
                FromGate::Role(r) => self.role = r,
                FromGate::Devices(v) => self.devices = v,
                FromGate::Net(n) => self.net = Some(n),
                FromGate::Update(u) => {
                    if !matches!(u, Update::Receiving { .. }) {
                        self.package = None; // finished or turned down
                    }
                    self.update = Some(u);
                }
                FromGate::Refused(r) => {
                    log::warn!(target: "board", "the network card refused: {r:?}");
                    self.refusal = Some(r);
                    if matches!(r, Refusal::Version | Refusal::NotPaired | Refusal::PairClosed | Refusal::WrongCode) {
                        return Err(bad(refusal_text(r))); // the network card closes the connection
                    }
                }
            }
        }
        end
    }

    /// The next pieces of the package. Goes on as the card writes them, so the buffer does not overflow.
    fn feed_package(&mut self) {
        let have = match self.update {
            Some(Update::Receiving { have, .. }) => have as usize,
            _ => 0,
        };
        while let Some((b, sent)) = &mut self.package {
            // Waits after the first piece: if the card knows the package it says where it had stopped
            let from = if *sent == 0 { 0 } else { (*sent).max(have) };
            if from >= b.len() || from > 0 && (have == 0 || from >= have + PACKAGE_AHEAD) {
                return;
            }
            let data = b[from..b.len().min(from + PACKAGE_CHUNK)].to_vec();
            *sent = from + data.len();
            if self.command(ToGate::Package { at: u32::try_from(from).unwrap_or(u32::MAX), data }).is_err() {
                self.package = None;
            }
        }
    }

    /// Proves that it knows the code or the key; neither goes over the network.
    fn answer(&mut self, machine: DeviceId, theirs: &Nonce) -> io::Result<()> {
        let prove = |key: &[u8], what: &str| auth::derive(key, what, theirs, &self.nonce);
        let (m, key) = if let Some(d) = self.me.machines.iter().find(|d| d.id == machine) {
            self.code = None; // the QR was scanned again: no need to pair twice
            (ToGate::Proof(prove(&d.key, "login")), d.key)
        } else if let Some(c) = &self.code {
            (ToGate::Pair(prove(c.bytes(), "pair")), prove(c.bytes(), "device"))
        } else {
            self.refusal = Some(Refusal::NotPaired);
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, refusal_text(Refusal::NotPaired)));
        };
        self.login = Some((Device { id: machine, key, name: String::new() }, *theirs));
        self.send(&m)
    }
}

impl Transport for Remote {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.command(ToGate::Data(data.into()))
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.data.is_empty() {
            self.pull()?;
        }
        let n = self.data.len().min(buf.len());
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data.drain(..n);
        Ok(n)
    }
    fn tick(&mut self, now: f64) {
        if now - self.now > 1.0 {
            self.heard = now; // the interface had been paused
        }
        self.now = now;
        if now - self.last_beat >= BEAT_S {
            self.last_beat = now;
            let _ = self.command(ToGate::Beat); // a broken connection is reported by reading
        }
        self.feed_package();
    }
    fn name(&self) -> String {
        self.link.name()
    }
    fn net_silent(&self) -> Option<f64> {
        Some(self.now - self.heard)
    }
    fn role(&self) -> Option<&Role> {
        Some(&self.role)
    }
    fn take_control(&mut self, how: Take) -> io::Result<()> {
        self.command(ToGate::Take(how))
    }
    fn release_control(&mut self) -> io::Result<()> {
        self.command(ToGate::Release)
    }
    fn refusal(&mut self) -> Option<Refusal> {
        self.refusal.take()
    }
    fn stop(&mut self) -> Option<io::Result<()>> {
        Some(self.command(ToGate::Stop))
    }
    fn raw_mode(&mut self, on: bool) -> io::Result<()> {
        self.command(ToGate::Raw(on))
    }
    fn paired(&mut self) -> Option<Device> {
        self.paired.take()
    }
    fn devices(&self) -> &[(DeviceId, String)] {
        &self.devices
    }
    fn net(&self) -> Option<&Net> {
        self.net.as_ref()
    }
    fn set_wifi(&mut self, ssid: String, pass: String) -> io::Result<()> {
        self.command(ToGate::Wifi { ssid, pass })
    }
    fn update(&self) -> Option<&Update> {
        self.update.as_ref()
    }
    fn send_package(&mut self, package: Vec<u8>) {
        self.update = None;
        self.package = Some((package, 0));
    }
    fn install(&mut self) -> io::Result<()> {
        self.command(ToGate::Install)
    }
    fn forget(&mut self, device: DeviceId) -> io::Result<()> {
        self.command(ToGate::Forget(device))
    }
}

/// Reason a request was turned down, as shown to the user.
pub fn refusal_text(r: Refusal) -> &'static str {
    match r {
        Refusal::Version => t!("The app and the machine software are not the same version, update both"),
        Refusal::NotOwner => t!("Another device has control"),
        Refusal::Uploading => t!("The other device is uploading a file, you can take control when it finishes"),
        Refusal::Streaming => t!("The other device is cutting line by line: taking control stops the cut"),
        Refusal::UsbOwner => t!("The computer on the USB cable controls the machine. Close the app there to control it from here."),
        Refusal::UsbOnly => t!("Only over the USB cable"),
        Refusal::NotPaired => t!("This device is not paired with the machine"),
        Refusal::PairClosed => t!("Pairing is closed. Press the pair button on the machine and try again"),
        Refusal::Updating => t!("An update is being installed, try again when it finishes"),
        Refusal::WrongCode => t!("Wrong code, compare it with the label"),
    }
}

/// State of the network card on the network, as rows to show.
pub fn net_rows(n: &Net) -> Vec<(&'static str, String)> {
    let ip = |ip: Option<[u8; 4]>| ip.map(|i| std::net::Ipv4Addr::from(i).to_string());
    let none = || t!("Not connected").to_string();
    let mut v = vec![(t!("Network cable"), ip(n.cable).unwrap_or_else(none))];
    v.push((
        t!("Wi-Fi"),
        match (ip(n.wifi), n.ssid.as_str()) {
            (_, "") => t!("Not set up").into(),
            (Some(ip), s) => format!("{s}, {ip}"),
            (None, s) => t!("Looking for {}", s),
        },
    ));
    v.extend(n.own.clone().map(|own| (t!("Machine's own network"), own)));
    v
}

/// Why an update failed and what to do about it.
pub fn why_text(w: &Why) -> String {
    match w {
        Why::Package(r) => match r {
            Reject::NotPackage => t!("This file is not an update package."),
            Reject::Signature => t!("Invalid signature, the package was not installed. Download the file again."),
            Reject::Model | Reject::Board => t!("This package is not for this machine."),
            Reject::Kind => t!("Packages for sale machines and test machines cannot be mixed."),
            Reject::Old => t!("For safety reasons this version can no longer be installed."),
            Reject::Damaged => t!("The package arrived damaged. Send it again."),
        },
        Why::Busy => t!("The machine was not idle, nothing was written."),
        Why::Memory => t!("The board memory could not be written. The old version is running."),
        Why::NotStarted => t!("The new version did not start, the old one was restored."),
        Why::Board(s) if s.starts_with("HEAD") => return t!("The head board could not be updated ({}). The old version is running.", s),
        Why::Board(s) => return t!("The main board refused the package ({}). The old version is running.", s),
    }
    .into()
}
