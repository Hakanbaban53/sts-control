//! Update, end to end with the real firmware: app → counterpart of the network card → `$STSU` commands.
//! Skipped if the native firmware has not been built (`sim/native/build.sh`).

use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use sts_core::controller::Transport;
use sts_core::host::{Cable, Host};
use sts_core::remote::{Me, Remote, random};
use sts_core::sts_package::board::{Sender, TRY};
use sts_core::sts_package::{Keys, Role, head_len, read, sign::*};
use sts_core::{Controller, Update, Why};
use sts_head::Inputs;
use sts_sim::head::HeadCard;
use sts_sim::motor::{Incoming, Motor, find_firmware, read_from};

/// The firmware runs in real time and fills a core: on a two-core machine, three side by side choke each other.
static TURN: Mutex<()> = Mutex::new(());

fn order() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// State of the wire to the head card, and of the card.
#[derive(Clone, Copy, Default, PartialEq)]
enum WireState {
    #[default]
    Healthy,
    /// One in every 50 lines is damaged.
    Noisy,
    /// The wire is cut after line 40 of the update.
    Breaks,
    /// The new version starts but does not talk.
    NewSilent,
}

/// Head card connected to the main Pico.
#[derive(Default)]
struct WithHead {
    head: Option<HeadCard>,
    z: f64,
    wire_state: WireState,
    line: usize,
}

/// Main Pico: its network wire if it started with the network card fitted, USB otherwise.
struct SerialLink(Motor, Arc<Mutex<WithHead>>);

impl SerialLink {
    fn line(&mut self) -> &mut TcpStream {
        self.0.net.as_mut().unwrap_or(&mut self.0.serial)
    }
}

impl Transport for SerialLink {
    fn write(&mut self, d: &[u8]) -> io::Result<()> {
        self.line().write_all(d)
    }
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let mut link = self.1.lock().unwrap();
        let WithHead { head, z, wire_state, line } = &mut *link;
        let arrived = self.0.read_from(|g| match (g, &mut *head) {
            (Incoming::Sample(o), Some(k)) => {
                *z = k.drive_steps(o.us, *z, 400.0, |z| Inputs { cut: o.torch, top: z >= 0.0, ..Inputs::default() });
            }
            (Incoming::HeadCard(s), Some(k)) => {
                *line += usize::from(s.starts_with("G D"));
                match wire_state {
                    WireState::Noisy if s.starts_with("G D") && *line % 50 == 0 => k.on_line(&s.replacen('0', "8", 1)),
                    WireState::Breaks if *line > 40 => {}
                    _ => k.on_line(s),
                }
            }
            _ => {}
        })?;
        if let Some(k) = head.as_mut().filter(|_| arrived) {
            let silent = *wire_state == WireState::NewSilent && k.version() == NEW_VERSION || *wire_state == WireState::Breaks && *line > 40;
            while silent && k.line().is_some() {}
            self.0.head(k);
        }
        drop(link);
        read_from(self.line(), b)
    }
    fn name(&self) -> String {
        "the real firmware".into()
    }
}

const NEW_VERSION: &str = "9.9.9";

struct Trial {
    host: Host,
    head: Arc<Mutex<WithHead>>,
    c: Controller,
    me: Me,
    t0: Instant,
}

impl Trial {
    fn new(net: bool) -> Option<Self> {
        let f = find_firmware();
        if !f.exists() {
            eprintln!("skipped: {} is missing", f.display());
            return None;
        }
        let nvram = std::env::temp_dir().join(format!("sts-update-{}.bin", std::process::id()));
        let _ = std::fs::remove_file(&nvram);
        let mut m = Motor::start_process(&f, &nvram, None, false, net).unwrap();
        m.speed(1.0);
        let head = Arc::new(Mutex::new(WithHead::default()));
        let m = Box::new(SerialLink(m, head.clone()));
        let board: Box<dyn Transport + Send> = if net { Box::new(Cable::new(m)) } else { m };
        let mut host = Host::bind("127.0.0.1:0", board, None).unwrap();
        host.trust(Keys { test: Some(key().verifying_key()), ..Keys::default() });
        host.open_pairing(0.0);
        let me = Me { id: random(), name: "PC".into(), machines: vec![] };
        let c = Controller::new(Box::new(Remote::connect(&host.addr().unwrap().to_string(), me.clone(), Some(host.secret().clone())).unwrap()));
        let mut d = Self { host, head, c, me, t0: Instant::now() };
        d.wait("connection", |c| c.parts.is_some() && c.in_control() && !c.settings.is_empty() && c.settled());
        d.me.machines.push(d.c.paired().unwrap());
        Some(d)
    }

    fn wait(&mut self, what: &str, valid: impl Fn(&Controller) -> bool) {
        let last = Instant::now() + Duration::from_secs(150);
        while !valid(&self.c) {
            assert!(Instant::now() < last, "{what}: {:?} {:?} {:?} {:?}", self.c.status, self.c.update(), self.c.parts, self.c.link_error);
            let now = self.t0.elapsed().as_secs_f64();
            self.c.poll(now);
            self.host.step(now).unwrap();
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    fn reconnect(&mut self) {
        self.wait("the network card restarts", |c| c.link_error.is_some());
        self.c = Controller::new(Box::new(Remote::connect(&self.host.addr().unwrap().to_string(), self.me.clone(), None).unwrap()));
    }

    /// Fits the head card: `$450` is switched on and the card starts talking.
    fn set_head(&mut self, wire_state: WireState) {
        *self.head.lock().unwrap() = WithHead { head: Some(HeadCard::new(0)), z: -3.0, wire_state, line: 0 };
        assert!(self.c.send("$450=1"));
        self.wait("head card", |c| c.settled() && c.status.as_ref().and_then(|s| s.head).is_some_and(|h| h.state == 1));
    }

    fn head_version(&self) -> String {
        self.head.lock().unwrap().head.as_ref().unwrap().version().into()
    }

    fn version(&self) -> Option<&str> {
        self.c.parts.as_ref()?.package.as_deref()
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

fn package(signer: &SigningKey) -> Vec<u8> {
    let info = Info { model: "sts17".into(), board: "r1".into(), sale: false, version: NEW_VERSION.into(), counter: 0 };
    let filled = |n: usize, k: usize| (0..n).map(|i| (i * k % 253) as u8).collect();
    let mut p = build(&info, &[(Role::Main, filled(30_001, 31)), (Role::Head, filled(20_003, 17)), (Role::Net, vec![3; 5000])]).unwrap();
    sign(&mut p, signer).unwrap();
    p
}

fn ready(c: &Controller) -> bool {
    matches!(c.update(), Some(Update::Ready { .. }))
}

#[test]
fn firmware_takes_the_package_tries_it_and_keeps_it() {
    let _turn = order();
    let Some(mut d) = Trial::new(true) else { return };
    let old = d.version().unwrap().to_string();
    d.c.send_package(package(&key()));
    d.wait("check", ready);
    d.c.install();
    d.reconnect();
    d.wait("updated", |c| c.update() == Some(&Update::Done { version: NEW_VERSION.into() }) && c.parts.as_ref().is_some_and(|p| p.package.as_deref() == Some(NEW_VERSION)));
    assert_ne!(old, NEW_VERSION);
}

#[test]
fn head_card_is_updated_through_the_main_pico() {
    let _turn = order();
    let Some(mut d) = Trial::new(true) else { return };
    d.set_head(WireState::Noisy); // the damaged line is sent again
    let old = d.head_version();
    d.c.send_package(package(&key()));
    d.wait("check", ready);
    d.c.install();
    d.reconnect();
    d.wait("updated", |c| c.update() == Some(&Update::Done { version: NEW_VERSION.into() }) && c.parts.as_ref().is_some_and(|p| p.head_package.as_deref() == Some(NEW_VERSION)));
    assert!(d.head.lock().unwrap().line > 20_003usize.div_ceil(112), "the damaged line was repeated");
    assert_eq!((d.version(), d.head_version().as_str()), (Some(NEW_VERSION), NEW_VERSION));
    assert_ne!(old, NEW_VERSION);
    // Permanent: still the new version once the trial time has passed
    let last = d.t0.elapsed() + Duration::from_secs(18);
    let t0 = d.t0;
    d.wait("trial time", |_| t0.elapsed() > last);
    assert_eq!(d.head_version(), NEW_VERSION);
}

#[test]
fn a_broken_head_wire_changes_no_card() {
    let _turn = order();
    let Some(mut d) = Trial::new(true) else { return };
    d.set_head(WireState::Breaks);
    let old = (d.version().unwrap().to_string(), d.head_version());
    d.c.send_package(package(&key()));
    d.wait("check", ready);
    d.c.install();
    d.wait("ret", |c| matches!(c.update(), Some(Update::Failed(_))));
    assert_eq!(d.c.update(), Some(&Update::Failed(Why::Board("HEAD NO ANSWER".into()))));
    assert_eq!((d.version().unwrap().to_string(), d.head_version()), old);
}

#[test]
fn everything_rolls_back_when_the_head_card_does_not_boot() {
    let _turn = order();
    let Some(mut d) = Trial::new(true) else { return };
    d.set_head(WireState::NewSilent);
    let old = (d.version().unwrap().to_string(), d.head_version());
    d.c.send_package(package(&key()));
    d.wait("check", ready);
    d.c.install();
    d.reconnect();
    // When its time is up the network card goes back to the old version, then the Picos do so by themselves
    d.reconnect();
    d.wait("rolled back", |c| c.update() == Some(&Update::Failed(Why::NotStarted)));
    let head = d.head.clone();
    d.wait("the head card rolled back", |_| head.lock().unwrap().head.as_ref().unwrap().version() != NEW_VERSION);
    d.c = Controller::new(Box::new(Remote::connect(&d.host.addr().unwrap().to_string(), d.me.clone(), None).unwrap()));
    let prev = old.0.clone();
    d.wait("the main Pico rolled back", move |c| c.parts.as_ref().is_some_and(|p| p.package.as_ref() == Some(&prev)));
    assert_eq!(d.head_version(), old.1);
}

#[test]
fn the_pico_rejects_a_foreign_signature_too() {
    let _turn = order();
    let Some(mut d) = Trial::new(false) else { return };
    let old = d.version().unwrap().to_string();
    // Even if the network card's key were tricked, the Pico checks the signature itself
    let other_key = SigningKey::from_bytes(&[8; 32]);
    d.host.trust(Keys { test: Some(other_key.verifying_key()), ..Keys::default() });
    d.reconnect();
    d.wait("again", |c| c.in_control() && c.parts.is_some() && !c.settings.is_empty() && c.settled());
    d.c.send_package(package(&other_key));
    d.wait("check", ready);
    d.c.install();
    d.wait("ret", |c| matches!(c.update(), Some(Update::Failed(_))));
    assert_eq!(d.c.update(), Some(&Update::Failed(Why::Board("SIGNATURE".into()))));
    assert_eq!(d.version(), Some(old.as_str()));
}

/// A sender that does not confirm after the trial boot: the board must go back to the old version by itself.
#[test]
fn an_unconfirmed_version_rolls_back() {
    let _turn = order();
    let f = find_firmware();
    if !f.exists() {
        return;
    }
    let nvram = std::env::temp_dir().join(format!("sts-back-{}.bin", std::process::id()));
    let _ = std::fs::remove_file(&nvram);
    let mut k = SerialLink(Motor::start_process(&f, &nvram, None, false, false).unwrap(), Arc::default());
    let p = package(&key());
    let n = head_len(&p).unwrap().unwrap();
    let mut tx = Sender::new(n, read(&p).unwrap().part(Role::Main).unwrap(), None);
    let mut incoming = String::new();
    let mut line = |k: &mut SerialLink| {
        let last = Instant::now() + Duration::from_secs(90);
        loop {
            if let Some(i) = incoming.find('\n') {
                return incoming.drain(..=i).collect::<String>().trim().to_string();
            }
            assert!(Instant::now() < last, "no answer");
            let mut b = [0; 512];
            let n = k.read(&mut b).unwrap();
            incoming += &String::from_utf8_lossy(&b[..n]);
        }
    };
    let version = |k: &mut SerialLink, line: &mut dyn FnMut(&mut SerialLink) -> String| {
        while !line(k).starts_with("GrblHAL") {}
        k.write(b"$I\n").unwrap();
        loop {
            let l = line(k);
            if let Some((_, v)) = l.split_once("|PKT:") {
                while line(k) != "ok" {}
                return v.trim_end_matches(']').to_string();
            }
        }
    };
    let old = version(&mut k, &mut line);
    while !tx.done() {
        if let Some(l) = tx.next(&mut |at, b| b.copy_from_slice(&p[at..at + b.len()])) {
            k.write(format!("{l}\n").as_bytes()).unwrap();
        }
        tx.reply(&line(&mut k)).unwrap();
    }
    k.write(format!("{TRY}\n").as_bytes()).unwrap();
    assert_eq!(version(&mut k, &mut line), NEW_VERSION);
    k.0.speed(20.0);
    assert_eq!(version(&mut k, &mut line), old);
}
