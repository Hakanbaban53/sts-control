//! Counterpart of the network card on a computer: connects to the board over USB (or to the virtual machine) and opens it to apps and
//! browsers on the network, with pairing and turns in control. The rules are in `sts-gate`, and the same code runs on the network card.

use crate::controller::Transport;
use crate::journal::fnv64;
use crate::remote::random;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use sts_gate::update::{Store, Updater, noted};
use sts_gate::web::File;
use sts_gate::{Card, DeviceId, Gate, Hub, Net, Paired, Secret, Todo, Wire, serial};
use sts_package::{Identity, Keys};

/// Counterpart of the network card's memory. When reopened, the version to run is picked as the real boot program does.
#[derive(Default)]
struct Memory {
    package: Vec<u8>,
    slot: Vec<u8>,
    note: Vec<u8>,
    /// A slot to try on the next boot is ready.
    try_next: bool,
    trying: bool,
}

/// Package area of the network card (as on the 16 MB card).
const ROOM: usize = 0x5F_0000;

fn put(v: &mut Vec<u8>, at: usize, b: &[u8]) -> bool {
    v.resize(v.len().max(at + b.len()), 0xFF);
    v[at..at + b.len()].copy_from_slice(b);
    true
}

fn get(v: &[u8], at: usize, b: &mut [u8]) -> bool {
    v.get(at..at + b.len()).map(|s| b.copy_from_slice(s)).is_some()
}

impl Store for Memory {
    fn room(&self) -> usize {
        ROOM
    }
    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        put(&mut self.package, at, data)
    }
    fn read(&mut self, at: usize, buf: &mut [u8]) -> bool {
        get(&self.package, at, buf)
    }
    fn slot_write(&mut self, at: usize, data: &[u8]) -> bool {
        put(&mut self.slot, at, data)
    }
    fn slot_read(&mut self, at: usize, buf: &mut [u8]) -> bool {
        get(&self.slot, at, buf)
    }
    fn slot_try(&mut self) -> bool {
        self.try_next = true;
        true
    }
    fn trying(&self) -> bool {
        self.trying
    }
    fn keep(&mut self) -> bool {
        self.trying = false;
        true
    }
    fn note(&mut self) -> Vec<u8> {
        self.note.clone()
    }
    fn set_note(&mut self, note: &[u8]) {
        self.note = note.to_vec();
    }
}

/// The main Pico's two wires for the network card: talks through `inner` in frames of [`sts_gate::serial`].
pub struct Cable {
    inner: Box<dyn Transport + Send>,
    tx: serial::Tx,
    rx: serial::Rx,
    got: Vec<u8>,
    now: f64,
}

impl Cable {
    pub fn new(inner: Box<dyn Transport + Send>) -> Self {
        Self { inner, tx: serial::Tx::default(), rx: serial::Rx::default(), got: Vec::new(), now: 0.0 }
    }
}

impl Transport for Cable {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let mut b = Vec::new();
        self.tx.send(data, self.now, &mut b);
        self.inner.write(&b)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut b = [0; 1024];
        while self.got.len() < buf.len() {
            match self.inner.read(&mut b)? {
                0 => break,
                n => self.rx.push(&b[..n], &mut self.got),
            }
        }
        let n = self.got.len().min(buf.len());
        buf[..n].copy_from_slice(&self.got[..n]);
        self.got.drain(..n);
        Ok(n)
    }
    fn tick(&mut self, now: f64) {
        self.now = now;
        let mut b = Vec::new();
        self.tx.beat(now, &mut b);
        if !b.is_empty() {
            let _ = self.inner.write(&b); // if it is broken the next read says so
        }
    }
    fn name(&self) -> String {
        self.inner.name()
    }
}

/// Devices that can be connected at the same time.
const CLIENTS_MAX: usize = 8;
/// If the data waiting for a device that does not read grows past this, the connection is closed.
const BACKLOG_MAX: usize = 256 * 1024;

/// A connection of the operating system.
struct Tcp(TcpStream);

fn wait_is_zero(r: io::Result<usize>) -> Option<usize> {
    match r {
        Ok(0) => None,
        Ok(n) => Some(n),
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Some(0),
        Err(_) => None,
    }
}

impl Wire for Tcp {
    fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
        wait_is_zero(self.0.read(buf))
    }
    fn write(&mut self, bytes: &[u8]) -> Option<usize> {
        wait_is_zero(self.0.write(bytes))
    }
}

pub struct Host {
    listener: TcpListener,
    board: Box<dyn Transport + Send>,
    hub: Hub<Tcp>,
    secret: Secret,
    devices: Vec<u8>,
    /// The code and the paired devices are kept here; without it they stay in memory only.
    store: Option<PathBuf>,
    files: Vec<File>,
    memory: Memory,
    net: Net,
    me: Identity,
    keys: Keys,
    /// The running version and (during a trial) the one to go back to.
    version: String,
    old_version: String,
    /// Picos whose reset line was pulled.
    resets: Vec<Card>,
}

impl Host {
    pub fn bind(addr: &str, board: Box<dyn Transport + Send>, store: Option<PathBuf>) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let saved = store.as_ref().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let (secret, devices) = match saved.split_first_chunk::<10>() {
            Some((s, rest)) => (Secret::new(*s), rest),
            None => (Secret::new(random()), &[][..]),
        };
        let me = Identity::test_machine();
        let (keys, version) = (Keys::built_in(), sts_package::this_version().0.to_string());
        let gate = Gate::new(secret.clone(), devices, Updater::new(me.clone(), keys.clone(), &version));
        let memory = Memory::default();
        let mut h = Self {
            listener,
            board,
            hub: Hub::new(gate, BACKLOG_MAX),
            secret,
            devices: devices.to_vec(),
            store,
            files: Vec::new(),
            memory,
            net: Net::default(),
            me,
            keys,
            old_version: version.clone(),
            version,
            resets: Vec::new(),
        };
        if saved.is_empty() {
            h.save(&[])?;
        }
        Ok(h)
    }

    /// The network card starts again: connections break, and if the version on trial was not confirmed the old one runs.
    fn restart(&mut self, now: f64) {
        let m = &mut self.memory;
        if m.trying {
            m.trying = false;
            self.version = self.old_version.clone();
        } else if std::mem::take(&mut m.try_next) {
            m.trying = true;
            let new = noted(&m.note).unwrap_or_default().0;
            self.old_version = std::mem::replace(&mut self.version, new);
        }
        self.new_gate();
        self.hub.gate.boot(&mut self.memory, now);
    }

    /// The interface to give to browsers: the `.gz` files made by `packaging/web/build.sh`.
    pub fn serve(&mut self, dir: &Path) -> io::Result<()> {
        for e in std::fs::read_dir(dir)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(name) = name.strip_suffix(".gz") else { continue };
            let body = std::fs::read(e.path())?;
            // Lives as long as the process; on the network card these files are constants in memory anyway
            let keep = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
            self.files.push(File { path: keep(format!("/{name}")), mime: File::mime(name), tag: keep(format!("{:016x}", fnv64(&body))), body: Box::leak(body.into_boxed_slice()) });
        }
        Ok(())
    }

    fn save(&mut self, devices: &[u8]) -> io::Result<()> {
        self.devices = devices.to_vec();
        let Some(p) = &self.store else { return Ok(()) };
        crate::save_file(p, &[self.secret.bytes(), devices].concat())
    }

    /// Picos whose reset line was pulled (cleared when read). Restarting them is up to whoever runs the board: [`Host::plug`].
    pub fn take_resets(&mut self) -> Vec<Card> {
        std::mem::take(&mut self.resets)
    }

    /// The main Pico has restarted: its new line.
    pub fn plug(&mut self, board: Box<dyn Transport + Send>) {
        self.board = board;
    }

    pub fn addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Keys that check the update signature (for tests; built into the firmware on the network card).
    pub fn trust(&mut self, keys: Keys) {
        self.keys = keys;
        self.new_gate();
    }

    fn new_gate(&mut self) {
        let gate = Gate::new(self.secret.clone(), &self.devices, Updater::new(self.me.clone(), self.keys.clone(), &self.version));
        self.hub = Hub::new(gate, BACKLOG_MAX);
    }

    /// The code to print on the machine's label.
    pub fn secret(&self) -> &Secret {
        &self.secret
    }

    /// The pairing button on the machine.
    pub fn open_pairing(&mut self, now: f64) {
        self.hub.gate.open_pairing(now);
    }

    pub fn pairing_left(&self, now: f64) -> Option<f64> {
        self.hub.gate.pairing_left(now)
    }

    /// The device in control and the number of connected devices.
    pub fn who(&self) -> (Option<&str>, usize) {
        (self.hub.gate.owner(), self.hub.gate.connected())
    }

    pub fn paired(&self) -> Vec<Paired> {
        self.hub.gate.paired()
    }

    /// Whether removing this device would stop something ([`Gate::at_work`]).
    pub fn at_work(&self, device: DeviceId) -> bool {
        self.hub.gate.at_work(device)
    }

    /// Removes a paired device; carried out by the next [`Host::step`].
    pub fn forget(&mut self, device: DeviceId) {
        self.hub.gate.forget(device);
    }

    /// Called every few milliseconds. Returns an error only if the connection to the board broke or saving failed.
    pub fn step(&mut self, now: f64) -> io::Result<()> {
        while let Ok((s, _)) = self.listener.accept() {
            if self.hub.len() < CLIENTS_MAX && s.set_nonblocking(true).is_ok() && s.set_nodelay(true).is_ok() {
                if let Ok(SocketAddr::V4(me)) = s.local_addr() {
                    self.net.cable = Some(me.ip().octets());
                    self.hub.gate.set_net(self.net.clone());
                }
                self.hub.join(Tcp(s), random(), now);
            }
        }
        let mut buf = [0u8; 4096];
        self.hub.read(&self.files, &mut buf, now);
        self.board.tick(now);
        loop {
            match self.board.read(&mut buf)? {
                0 => break,
                n => self.hub.gate.from_board(&buf[..n], now),
            }
        }
        self.hub.gate.tick(now);
        self.hub.gate.update(&mut self.memory, now);
        let mut todo = Vec::new();
        self.hub.write(&mut todo, now);
        for t in todo {
            match t {
                Todo::Board(b) => self.board.write(&b)?,
                Todo::Save(b) => self.save(&b)?,
                Todo::Restart => self.restart(now),
                Todo::Reset(c) => self.resets.push(c),
                Todo::Wifi { ssid, .. } => {
                    self.net.ssid = ssid; // only shown: the computer's own Wi-Fi is not touched
                    self.hub.gate.set_net(self.net.clone());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Controller, JobState};
    use crate::demo::Demo;
    use crate::grbl::State;
    use crate::remote::{Me, Remote};
    use crate::tcp::Tcp;
    use sts_gate::{Refusal, Role, Take};

    /// Virtual machine + counterpart of the network card + real TCP. The clock is advanced by hand.
    struct Rig {
        host: Host,
        now: f64,
    }

    impl Rig {
        fn new() -> Self {
            Self { host: Host::bind("127.0.0.1:0", Box::new(Demo::new()), None).unwrap(), now: 0.0 }
        }
        fn link(&self, me: Me, code: Option<Secret>) -> Controller {
            Controller::new(Box::new(Remote::connect(&self.host.addr().unwrap().to_string(), me, code).unwrap()))
        }
        /// A new device: with the pairing button and the code on the label.
        fn join(&mut self, name: &str) -> Controller {
            self.host.open_pairing(self.now);
            let mut c = self.link(Me { id: random(), name: name.into(), machines: vec![] }, Some(self.host.secret().clone()));
            self.run(0.1, &mut [&mut c]);
            c
        }
        /// `secs` of virtual time; those in `cs` stay alive.
        fn run(&mut self, secs: f64, cs: &mut [&mut Controller]) {
            let end = self.now + secs;
            while self.now < end {
                self.now += 0.02;
                cs.iter_mut().for_each(|c| c.poll(self.now));
                self.host.step(self.now).unwrap();
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
    }

    fn square(n: usize) -> Vec<String> {
        let mut v = vec!["G21 G90".to_string(), "G0 X5 Y5".into(), "M3".into(), "G4 P0.2".into()];
        for i in 0..n {
            v.push(format!("G1 X{} Y{} F1500", 5 + 40 * (i % 2), 5 + i % 7));
        }
        v.push("M5".into());
        v
    }

    fn other(c: &Controller) -> &str {
        match c.role() {
            Some(Role::Other { name, .. }) => name,
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn second_device_watches_then_takes_over() {
        let mut r = Rig::new();
        let mut pc = r.join("Workshop PC");
        r.run(1.5, &mut [&mut pc]);
        assert!(pc.in_control() && matches!(pc.state(), Some(State::Idle)));
        assert!(!pc.settings.is_empty() && pc.parts.is_some(), "the device in control has read the settings");

        let mut phone = r.join("Phone");
        r.run(1.0, &mut [&mut pc, &mut phone]);
        assert!(!phone.in_control() && other(&phone) == "Workshop PC");
        assert!(phone.status.is_some() && phone.parts.is_some(), "a watcher sees the position and the parts too");
        assert!(!phone.send("G0 X100") && phone.start_job("x", square(2), 0.0).is_err());
        phone.jog(10.0, 0.0, 3000.0);
        r.run(0.5, &mut [&mut pc, &mut phone]);
        assert_eq!(pc.status.as_ref().unwrap().mpos[0], 0.0, "a watcher cannot move the machine");

        phone.take_control(Take::Ask);
        r.run(1.0, &mut [&mut pc, &mut phone]);
        assert!(phone.in_control() && !pc.in_control() && other(&pc) == "Phone");
        assert!(!phone.settings.is_empty(), "the new owner reads the settings");
        phone.jog(10.0, 0.0, 3000.0);
        r.run(1.5, &mut [&mut pc, &mut phone]);
        assert!((pc.status.as_ref().unwrap().mpos[0] - 10.0).abs() < 0.01, "a watcher sees the motion");
        assert!(pc.link_error.is_none() && phone.link_error.is_none());
    }

    #[test]
    fn only_the_owner_sets_the_wifi() {
        let mut r = Rig::new();
        let mut pc = r.join("PC");
        let mut phone = r.join("Phone");
        r.run(0.5, &mut [&mut pc, &mut phone]);
        phone.set_wifi("Neighbour".into(), "password12".into());
        r.run(0.3, &mut [&mut pc, &mut phone]);
        assert_eq!(pc.net().unwrap().ssid, "", "a watcher cannot change the network");
        pc.set_wifi("Workshop".into(), "password12".into());
        r.run(0.3, &mut [&mut pc, &mut phone]);
        assert!(pc.net().unwrap().ssid == "Workshop" && phone.net().unwrap().ssid == "Workshop", "both devices see it");
    }

    #[test]
    fn streamed_job_needs_force_and_stops_with_torch_off() {
        let mut r = Rig::new();
        let mut pc = r.join("PC");
        let mut phone = r.join("Phone");
        r.run(1.0, &mut [&mut pc, &mut phone]);
        pc.start_job("square", square(40), 0.0).unwrap();
        r.run(3.0, &mut [&mut pc, &mut phone]);
        assert!(phone.status.as_ref().unwrap().torch);
        phone.take_control(Take::Ask);
        r.run(0.3, &mut [&mut pc, &mut phone]);
        assert_eq!(phone.refusal(), Some(Refusal::Streaming));
        assert!(pc.job_running() && !phone.in_control());
        phone.take_control(Take::Stop);
        r.run(3.0, &mut [&mut pc, &mut phone]);
        assert!(phone.in_control() && matches!(pc.job.as_ref().unwrap().state, JobState::Stopped(_)));
        let s = phone.status.as_ref().unwrap();
        assert!(!s.torch && s.state == State::Idle, "{s:?}");
        phone.send("G0 X0 Y0"); // the new owner can work right away
        r.run(3.0, &mut [&mut pc, &mut phone]);
        assert!(phone.status.as_ref().unwrap().mpos[0].abs() < 0.01 && phone.error_count == 0);
    }

    #[test]
    fn watcher_can_always_stop() {
        let mut r = Rig::new();
        let mut pc = r.join("PC");
        let mut phone = r.join("Phone");
        r.run(1.0, &mut [&mut pc, &mut phone]);
        pc.start_job("square", square(40), 0.0).unwrap();
        r.run(3.0, &mut [&mut pc, &mut phone]);
        assert!(phone.status.as_ref().unwrap().torch && !phone.in_control());
        phone.stop();
        r.run(0.5, &mut [&mut pc, &mut phone]);
        assert!(!phone.status.as_ref().unwrap().torch && !pc.job_running());
        assert!(pc.in_control(), "stopping does not take control");
        // Both know why it is locked until the device in control unlocks it
        assert_eq!((pc.alarm, phone.alarm), (Some(3), Some(3)));
        pc.unlock();
        r.run(1.0, &mut [&mut pc, &mut phone]);
        assert_eq!((pc.alarm, phone.alarm), (None, None));
        assert_eq!(phone.state(), Some(&State::Idle));
    }

    #[test]
    fn vanished_owner_stops_the_streamed_job() {
        let mut r = Rig::new();
        let mut pc = r.join("PC");
        let mut phone = r.join("Phone");
        r.run(1.0, &mut [&mut pc, &mut phone]);
        pc.start_job("square", square(40), 0.0).unwrap();
        r.run(3.0, &mut [&mut pc, &mut phone]);
        // The PC froze: the connection is open but silent
        r.run(6.0, &mut [&mut phone]);
        assert_eq!(phone.role(), Some(&Role::Free));
        assert!(!phone.status.as_ref().unwrap().torch && !matches!(phone.state(), Some(State::Run)));
    }

    #[test]
    fn upload_to_sd_works_and_cannot_be_taken_over() {
        let mut r = Rig::new();
        let mut pc = r.join("PC");
        let mut phone = r.join("Phone");
        r.run(1.0, &mut [&mut pc, &mut phone]);
        pc.sd_upload("A.NC", &square(4000).join("\n").into_bytes(), true).unwrap();
        r.run(0.3, &mut [&mut pc, &mut phone]);
        assert!(pc.uploading());
        phone.take_control(Take::Stop);
        r.run(0.1, &mut [&mut pc, &mut phone]);
        assert_eq!(phone.refusal(), Some(Refusal::Uploading));
        for _ in 0..60 {
            if !pc.uploading() {
                break;
            }
            r.run(1.0, &mut [&mut pc, &mut phone]);
        }
        r.run(2.0, &mut [&mut pc, &mut phone]);
        assert!(pc.sd_running() && phone.sd_running(), "a cut from the card shows on both: {:?}", pc.upload.as_ref().map(|u| &u.stage));
        // Taking over does not stop a cut from the card
        phone.take_control(Take::Ask);
        r.run(2.0, &mut [&mut pc, &mut phone]);
        assert!(phone.in_control() && phone.sd_running() && matches!(phone.state(), Some(State::Run)));
        assert!(pc.sd_job.as_ref().unwrap().mine && !phone.sd_job.as_ref().unwrap().mine);
        // A job started by the new owner shows as a new job on the watcher
        phone.stop();
        r.run(1.0, &mut [&mut pc, &mut phone]);
        assert!(pc.sd_job.as_ref().unwrap().stopped, "{:?}", pc.sd_job);
        phone.unlock();
        r.run(0.5, &mut [&mut pc, &mut phone]);
        phone.sd_run("A.NC").unwrap();
        r.run(2.0, &mut [&mut pc, &mut phone]);
        assert!(pc.sd_running() && !pc.sd_job.as_ref().unwrap().mine);
    }

    #[test]
    fn paired_once_then_enters_without_the_code_until_forgotten() {
        let mut r = Rig::new();
        let me = Me { id: random(), name: "Phone".into(), machines: vec![] };
        let mut c = r.link(me.clone(), None);
        r.run(0.2, &mut [&mut c]);
        assert_eq!(c.refusal(), Some(Refusal::NotPaired));
        assert!(c.link_error.is_some());
        let mut c = r.link(me.clone(), Some(r.host.secret().clone()));
        r.run(0.2, &mut [&mut c]);
        assert_eq!(c.refusal(), Some(Refusal::PairClosed));

        r.host.open_pairing(r.now);
        let mut c = r.link(me.clone(), Some(r.host.secret().clone()));
        r.run(1.0, &mut [&mut c]);
        let machine = c.paired().expect("the machine's key must be saved");
        assert_eq!(machine.name, "sts17");
        assert!(c.in_control());
        drop(c);

        let me = Me { machines: vec![machine], ..me };
        let mut c = r.link(me.clone(), None);
        r.run(1.0, &mut [&mut c]);
        assert!(c.in_control() && c.paired().is_none() && c.status.is_some());
        assert_eq!(c.devices(), [(me.id, "Phone".to_string())]);

        let mut pc = r.join("PC");
        c.forget_device(pc.devices().iter().find(|d| d.1 == "PC").unwrap().0);
        r.run(0.5, &mut [&mut c, &mut pc]);
        assert_eq!(pc.refusal(), Some(Refusal::NotPaired));
        assert_eq!(c.devices().len(), 1);
    }

    /// Removed at the machine, not from another device.
    #[test]
    fn a_removed_device_is_cut_off_and_its_job_stops() {
        let mut r = Rig::new();
        let mut pc = r.join("PC");
        let mut phone = r.join("Phone");
        r.run(1.0, &mut [&mut pc, &mut phone]);
        let seen = |r: &Rig| r.host.paired().iter().map(|d| (d.name.clone(), d.connected, d.owner)).collect::<Vec<_>>();
        assert_eq!(seen(&r), [("PC".into(), true, true), ("Phone".into(), true, false)]);
        let [pc_id, phone_id] = [0, 1].map(|i| r.host.paired()[i].id);
        assert!(!r.host.at_work(pc_id), "nothing moves yet");
        pc.start_job("square", square(40), 0.0).unwrap();
        r.run(3.0, &mut [&mut pc, &mut phone]);
        assert!(phone.status.as_ref().unwrap().torch);
        assert!(r.host.at_work(pc_id) && !r.host.at_work(phone_id));
        r.host.forget(pc_id);
        r.run(3.0, &mut [&mut pc, &mut phone]);
        assert_eq!(pc.refusal(), Some(Refusal::NotPaired));
        let s = phone.status.as_ref().unwrap();
        assert!(!s.torch && s.state == State::Idle, "{s:?}");
        assert_eq!((seen(&r), r.host.who()), (vec![("Phone".into(), true, false)], (None, 1)));
        drop(phone);
        r.run(0.5, &mut []);
        assert_eq!((seen(&r), r.host.who().1), (vec![("Phone".into(), false, false)], 0));
    }

    #[test]
    fn code_and_devices_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("sts-ag-{}", std::process::id()));
        let file = dir.join("card.bin");
        let bind = || Host::bind("127.0.0.1:0", Box::new(Demo::new()), Some(file.clone())).unwrap();
        let mut r = Rig { host: bind(), now: 0.0 };
        let me = Me { id: random(), name: "Phone".into(), machines: vec![] };
        r.host.open_pairing(0.0);
        let mut c = r.link(me.clone(), Some(r.host.secret().clone()));
        r.run(0.5, &mut [&mut c]);
        let me = Me { machines: vec![c.paired().unwrap()], ..me };
        let code = r.host.secret().clone();
        r = Rig { host: bind(), now: 0.0 };
        assert_eq!(*r.host.secret(), code);
        let mut c = r.link(me, None);
        r.run(1.0, &mut [&mut c]);
        assert!(c.in_control());
        std::fs::remove_dir_all(dir).unwrap();
    }

    use crate::demo_update::Fault;
    use sts_gate::{Update, Why};
    use sts_package::sign::{Info, build, new_key, sign};
    use sts_package::{Reject, Role as Card};

    struct Up {
        r: Rig,
        me: Me,
        key: sts_package::sign::SigningKey,
        c: Controller,
    }

    impl Up {
        fn new(fault: Fault) -> Self {
            let key = new_key();
            let keys = Keys { release: Some(key.verifying_key()), ..Keys::default() };
            let mut d = Demo::new();
            d.slots.keys = keys.clone();
            d.slots.fault = fault;
            let mut r = Rig { host: Host::bind("127.0.0.1:0", Box::new(d), None).unwrap(), now: 0.0 };
            r.host.trust(keys);
            r.host.open_pairing(0.0);
            let me = Me { id: random(), name: "PC".into(), machines: vec![] };
            let mut c = r.link(me.clone(), Some(r.host.secret().clone()));
            r.run(1.5, &mut [&mut c]);
            let me = Me { machines: vec![c.paired().unwrap()], ..me };
            Up { r, me, key, c }
        }
        fn package(&self, model: &str) -> Vec<u8> {
            let info = Info { model: model.into(), board: "r1".into(), sale: false, version: "0.2.0".into(), counter: 0 };
            let image = |n: usize| (0..n).map(|i| (i * 7 % 251).to_le_bytes()[0]).collect::<Vec<_>>();
            let mut p = build(&info, &[(Card::Main, image(5000)), (Card::Head, image(3000)), (Card::Net, image(90_000))]).unwrap();
            sign(&mut p, &self.key).unwrap();
            p
        }
        fn go(&mut self, secs: f64) {
            self.r.run(secs, &mut [&mut self.c]);
        }
        fn upload(&mut self) {
            self.c.send_package(self.package("sts17"));
            self.go(2.0);
            assert_eq!(self.c.update(), Some(&Update::Ready { version: "0.2.0".into() }));
        }
        fn again(&mut self) {
            self.c = self.r.link(self.me.clone(), None);
        }
        /// versions running on (network card, main Pico)
        fn versions(&mut self) -> (String, String) {
            self.again();
            self.go(1.5);
            (self.r.host.version.clone(), self.c.parts.clone().unwrap().package.unwrap())
        }
    }

    #[test]
    fn a_package_updates_both_cards_together() {
        let mut u = Up::new(Fault::None);
        u.upload();
        u.c.install();
        u.go(0.3);
        assert!(matches!(u.c.update(), Some(Update::Writing(_) | Update::Trying)), "{:?}", u.c.update());
        assert!(u.c.link_error.is_none());
        u.go(4.0);
        assert!(u.c.link_error.is_some(), "the network card restarted");
        assert_eq!(u.versions(), ("0.2.0".into(), "0.2.0".into()));
        assert_eq!(u.c.update(), Some(&Update::Done { version: "0.2.0".into() }));
        assert!(!u.r.host.memory.trying && u.r.host.memory.note.is_empty());
        // Permanent: still the new version after the time has passed and after a power cut
        u.go(20.0);
        let now = u.r.now;
        u.r.host.restart(now);
        assert_eq!(u.versions(), ("0.2.0".into(), "0.2.0".into()));
        assert!(u.c.in_control());
    }

    #[test]
    fn if_one_card_does_not_start_both_go_back() {
        let mut u = Up::new(Fault::Mute);
        u.upload();
        u.c.install();
        u.go(45.0);
        assert_eq!(u.versions(), ("0.1.0".into(), "0.1.0".into()));
        assert_eq!(u.c.update(), Some(&Update::Failed(Why::NotStarted)));
    }

    #[test]
    fn power_cut_during_the_trial_returns_to_the_old_version() {
        let mut u = Up::new(Fault::Mute); // let the power go before the confirmation
        u.upload();
        u.c.install();
        u.go(5.0);
        assert!(u.r.host.memory.trying);
        let now = u.r.now;
        u.r.host.restart(now);
        u.go(20.0);
        assert_eq!(u.versions(), ("0.1.0".into(), "0.1.0".into()));
        assert_eq!(u.c.update(), Some(&Update::Failed(Why::NotStarted)));
    }

    #[test]
    fn bad_flash_and_foreign_packages_change_nothing() {
        let mut u = Up::new(Fault::BadFlash);
        u.upload();
        u.c.install();
        u.go(3.0);
        assert_eq!(u.c.update(), Some(&Update::Failed(Why::Board("DIGEST".into()))));
        let p = u.package("sts25");
        u.c.send_package(p);
        u.go(0.5);
        assert_eq!(u.c.update(), Some(&Update::Failed(Why::Package(Reject::Model))));
        let mut p = u.package("sts17");
        *p.last_mut().unwrap() ^= 1;
        u.c.send_package(p);
        u.go(2.0);
        assert_eq!(u.c.update(), Some(&Update::Failed(Why::Package(Reject::Damaged))));
        assert_eq!(u.versions(), ("0.1.0".into(), "0.1.0".into()));
        // Not installed while the machine runs
        u.upload();
        u.c.jog(100.0, 0.0, 1000.0);
        u.go(0.5);
        u.c.install();
        u.go(0.3);
        assert_eq!(u.c.update(), Some(&Update::Failed(Why::Busy)));
    }

    #[test]
    fn a_dropped_upload_continues_where_it_stopped() {
        let mut u = Up::new(Fault::None);
        let p = u.package("sts17");
        u.c.send_package(p.clone());
        while !matches!(u.c.update(), Some(Update::Receiving { have, .. }) if *have > 30_000) {
            u.go(0.02);
        }
        u.again();
        u.go(0.3);
        let Some(Update::Receiving { have: before, .. }) = u.c.update().cloned() else { panic!("{:?}", u.c.update()) };
        u.c.send_package(p);
        while u.c.update().is_none() {
            u.go(0.02);
        }
        assert!(matches!(u.c.update(), Some(Update::Receiving { have, .. }) if *have >= before), "it did not start over: {before} {:?}", u.c.update());
        u.go(2.0);
        assert_eq!(u.c.update(), Some(&Update::Ready { version: "0.2.0".into() }));
    }

    /// With the real firmware (virtual Pico): `node sim/pico/bridge.mjs 2340`, then
    /// `STS_BRIDGE=127.0.0.1:2340 cargo test -p sts-core --lib bridge -- --ignored`
    #[test]
    #[ignore = "by hand, while sim/pico/bridge.mjs runs"]
    fn takeover_on_real_firmware_bridge() {
        let board = Tcp::connect(&std::env::var("STS_BRIDGE").unwrap()).unwrap();
        let mut host = Host::bind("127.0.0.1:0", Box::new(board), None).unwrap();
        let addr = host.addr().unwrap().to_string();
        let code = host.secret().clone();
        let mut join = |n: &str| {
            host.open_pairing(0.0);
            let mut c = Controller::new(Box::new(Remote::connect(&addr, Me { id: random(), name: n.into(), machines: vec![] }, Some(code.clone())).unwrap()));
            for _ in 0..50 {
                host.step(0.0).unwrap();
                c.poll(0.0);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            c
        };
        let (mut pc, mut phone) = (join("PC"), join("Phone"));
        let t0 = std::time::Instant::now();
        let mut wait = |what: &str, secs: f64, pc: &mut Controller, phone: &mut Controller, ok: &dyn Fn(&Controller, &Controller) -> bool| {
            let start = t0.elapsed().as_secs_f64();
            loop {
                let now = t0.elapsed().as_secs_f64();
                pc.poll(now);
                phone.poll(now);
                host.step(now).unwrap();
                if ok(pc, phone) {
                    return;
                }
                assert!(now - start < secs, "{what}: {:?} / {:?} / {:?}", pc.status, phone.status, pc.job.as_ref().map(|j| &j.state));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        wait("connection", 10.0, &mut pc, &mut phone, &|p, t| p.in_control() && p.settings.len() > 20 && matches!(p.state(), Some(State::Idle)) && t.parts.is_some());
        pc.start_job("square", square(60), 0.0).unwrap();
        wait("the torch fired", 20.0, &mut pc, &mut phone, &|_, t| t.status.as_ref().is_some_and(|s| s.torch));
        phone.take_control(Take::Ask);
        wait("ret", 3.0, &mut pc, &mut phone, &|p, t| p.job_running() && !t.in_control());
        phone.take_control(Take::Stop);
        wait("takeover", 5.0, &mut pc, &mut phone, &|p, t| t.in_control() && !p.job_running());
        wait("stopped, torch off", 20.0, &mut pc, &mut phone, &|_, t| t.status.as_ref().is_some_and(|s| !s.torch && s.state == State::Idle));
        let at = phone.status.as_ref().unwrap().mpos;
        assert!(at[0].hypot(at[1]) > 1.0, "the position must be kept: {at:?}");
        phone.jog(3.0, 0.0, 3000.0);
        wait("the new owner can move it", 15.0, &mut pc, &mut phone, &|p, _| p.status.as_ref().is_some_and(|s| (s.mpos[0] - at[0] - 3.0).abs() < 0.02));
        wait("stopped", 5.0, &mut pc, &mut phone, &|_, t| matches!(t.state(), Some(State::Idle)));
        assert!(phone.alarm.is_none() && phone.error_count == 0, "{:?} {:?}", phone.alarm, phone.last_error);
        // A watcher (the PC) can stop it
        phone.start_job("square", square(60), 0.0).unwrap();
        wait("cutting again", 20.0, &mut pc, &mut phone, &|p, _| p.status.as_ref().is_some_and(|s| s.torch));
        pc.stop();
        wait("stopped", 10.0, &mut pc, &mut phone, &|p, t| !t.job_running() && p.status.as_ref().is_some_and(|s| !s.torch && s.state != State::Run));
    }
}
