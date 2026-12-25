//! Connecting to the machine: USB, network, the virtual bench; losing it, finding it again and who is in control.

use super::Desk;
use crate::controller::{Tone, Transport};
use crate::demo::Demo;
use crate::remote::{Remote, refusal_text};
use crate::tcp::Tcp;
use crate::{Controller, Refusal, Role, Secret, Take, auth, t};
use std::sync::mpsc::{Receiver, channel};

/// Last connection made: if it breaks it is tried again with one tap.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Serial(String),
    Wifi(String),
    Virtual,
    /// `sts-bench`: counts as USB.
    Bench,
}

/// A port on USB (for the connect dialog).
#[derive(Clone, Debug, PartialEq)]
pub struct PortItem {
    pub path: String,
    pub label: String,
    /// A Pico: a candidate for connecting by itself.
    pub ours: bool,
    /// Android asks the user before the app may use the cable.
    pub allowed: bool,
}

/// Connecting by itself to a board on USB. Off in tests and with `--demo`.
#[derive(Clone, Debug, Default)]
pub struct AutoLink {
    pub on: bool,
    next_scan: f64,
    /// A port that could not be opened, or that the user closed: not tried again until the cable is unplugged and plugged in.
    skip: Option<String>,
    /// A port that Android is asking the user about; connected when the answer is yes.
    pub(super) asked: Option<String>,
}

/// Seconds between two tries to set up a broken connection again.
const RELINK_S: f64 = 2.0;
/// How long a device with the code waits for the button on the machine.
const BUTTON_S: f64 = 300.0;

/// How long the machine may take to let this device in.
const LOGIN_S: f64 = 8.0;

/// A network connection that is being made. It takes the place of the old one only once the machine has let this device in, so that
/// a try that fails, or that is made again and again, changes nothing on the screen.
pub(super) struct Calling {
    /// See [`Desk::quiet`].
    quiet: bool,
    step: Step,
}

enum Step {
    Dial(Receiver<std::io::Result<Tcp>>),
    /// Until when the machine may answer.
    Login(Box<Remote>, f64),
}

/// How to reach the network card; a browser supplies its own WebSocket.
pub type Dial = fn(&str) -> std::io::Result<Box<dyn Transport>>;

/// Port to connect to by itself: the only Pico that has not been tried.
pub(super) fn auto_pick(ports: &[PortItem], skip: Option<&str>) -> Option<String> {
    let mut ours = ports.iter().filter(|p| p.ours);
    let one = ours.next()?;
    (ours.next().is_none() && Some(one.path.as_str()) != skip).then(|| one.path.clone())
}

pub fn list_ports() -> Vec<PortItem> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use crate::serial::{PortKind, ports};
        ports().into_iter().map(|p| PortItem { label: p.label().into(), ours: p.kind == PortKind::Pico, allowed: p.allowed, path: p.path }).collect()
    }
    #[cfg(target_arch = "wasm32")]
    {
        Vec::new()
    }
}

impl Desk {
    pub fn connect(&mut self, t: Box<dyn Transport>) {
        let cutting = self.ctl.as_ref().and_then(|c| c.sd_job.as_ref()).filter(|j| !j.done).map(|j| (j.name.clone(), j.percent));
        self.close_link();
        self.calling = None;
        let mut c = Controller::new(t);
        c.sd_before = cutting;
        self.ctl = Some(c);
        self.trail.pause();
        self.wco = None;
        self.seen_errors = 0;
        self.was_uploading = false;
        self.jog_dir = None;
        self.edits.clear();
        self.restore = None;
        self.writing.clear();
        self.sample = None;
        if let Some(r) = self.running_job.as_mut() {
            r.behind = true;
        }
        self.connect_open = false;
        self.pair_why = None;
        self.button_wait = None;
        self.code_only = false;
        self.auto.asked = None;
        self.confirm = None;
        self.take_ask = false;
        self.was_watching = None;
        self.found_again = false;
        self.left = false; // a new connection has no paused job
    }

    pub fn close_link(&mut self) {
        if let Some(text) = self.ctl.take().and_then(|mut c| c.record(false)) {
            self.recording = Some(text);
        }
    }

    /// The user closed the connection: do not reconnect to the same board at once.
    pub fn disconnect(&mut self) {
        if let Some(Link::Serial(p)) = &self.link {
            self.auto.skip = Some(p.clone());
        }
        self.calling = None;
        self.relink = None;
        self.close_link();
    }

    /// Looks at the ports and at a board in upload mode.
    pub fn scan_ports(&mut self) {
        self.ports = list_ports();
        {
            self.boot_drive = crate::flash::find_drive().is_some();
            self.bench_here = self.connect_open && (Tcp::bundled_bench().is_some() || Tcp::bench_open());
        }
        if self.auto.skip.as_ref().is_some_and(|s| !self.ports.iter().any(|p| p.path == *s)) {
            self.auto.skip = None; // the cable was pulled out
        }
        if self.auto.asked.as_ref().is_some_and(|s| !self.ports.iter().any(|p| p.path == *s)) {
            self.auto.asked = None;
        }
    }

    /// Looks at USB every two seconds while disconnected. Connects if a single Pico is plugged in; with several it leaves the choice to the user.
    pub(super) fn watch_usb(&mut self) {
        if self.ctl.is_some() && self.auto.asked.is_none() || !self.waiting() {
            return;
        }
        if self.now < self.auto.next_scan {
            return;
        }
        self.auto.next_scan = self.now + if self.bench_wait.is_some() || self.auto.asked.is_some() { 0.3 } else { 2.0 };
        self.scan_ports();
        if let Some(path) = self.auto.asked.take_if(|a| self.ports.iter().any(|p| p.path == *a && p.allowed)) {
            self.set.last_port = path;
            return self.connect_serial();
        }
        if let Some(until) = self.bench_wait {
            if self.now > until || Tcp::bench_open() {
                self.bench_wait = None;
                self.attach_bench();
            }
            return;
        }
        if !self.auto.on || !self.set.auto_connect || self.connect_open || self.calling() {
            return;
        }
        if let Some(path) = auto_pick(&self.ports, self.auto.skip.as_deref()) {
            self.set.last_port = path.clone();
            self.connect_serial();
            if self.ctl.is_none() {
                self.auto.skip = Some(path);
            }
        }
    }

    pub fn connect_virtual(&mut self) {
        self.link = Some(Link::Virtual);
        self.connect(Box::new(Demo::new()));
    }

    pub fn connect_bench(&mut self) {
        if !Tcp::bench_open() && Tcp::launch_bench().is_ok() {
            self.bench_wait = Some(self.now + 15.0);
            self.auto.next_scan = self.now;
        } else {
            self.attach_bench();
        }
    }

    fn attach_bench(&mut self) {
        match Tcp::bench() {
            Ok(t) => {
                self.link = Some(Link::Bench);
                self.connect(Box::new(t));
            }
            Err(_) => self.alert(t!("The virtual bench is not running. Start sts-bench first.")),
        }
    }

    /// Sets up a broken connection again at the same place.
    pub fn reconnect(&mut self) {
        self.lost_at = self.status().map(|s| s.mpos).or(self.lost_at);
        match self.link.clone() {
            Some(Link::Serial(p)) => {
                // A board that was unplugged may come back under another name
                self.scan_ports();
                self.set.last_port = if self.ports.iter().any(|x| x.path == p) { p } else { auto_pick(&self.ports, None).unwrap_or(p) };
                self.connect_serial();
            }
            Some(Link::Wifi(a)) => {
                self.set.wifi_addr = a;
                self.connect_net();
            }
            Some(Link::Virtual) => self.connect_virtual(),
            Some(Link::Bench) => self.connect_bench(),
            _ => self.connect_open = true,
        }
    }

    /// If the connection broke, the reason.
    pub fn link_lost(&self) -> Option<&str> {
        self.ctl.as_ref().and_then(|c| c.link_error.as_deref())
    }

    /// What to do while the connection is broken.
    pub fn lost_hint(&self) -> &'static str {
        if self.ctl.as_ref().is_some_and(Controller::sd_running) {
            t!("The machine is cutting from the SD card and goes on without this device. To stop it, press the red emergency stop button.")
        } else if self.pending.as_ref().is_some_and(|j| j.end.is_some()) {
            t!("The machine cuts the lines it already has and may still be moving with the torch on. To stop it, press the red emergency stop button.")
        } else {
            t!("The position shown is the last known one. If the machine is still moving, press the red emergency stop button.")
        }
    }

    /// Control is with another device or with nobody: this screen only watches, no command but STOP goes out.
    pub fn watching(&self) -> bool {
        self.ctl.as_ref().is_some_and(|c| !c.in_control())
    }

    /// Name of the other device that controls the machine.
    pub fn other_device(&self) -> Option<&str> {
        match self.ctl.as_ref()?.role()? {
            Role::Other { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn take_control(&mut self, how: Take) {
        self.take_ask = false;
        if let Some(c) = self.ctl.as_mut() {
            c.take_control(how);
        }
    }

    /// A connection that worked and broke (noise on the cable, a phone that slept, a card restarting for an update) is set up again
    /// by itself. Connecting does not move the machine, and over the network the device comes back as a watcher: whoever was in control
    /// is not known to be looking at the machine now.
    pub(super) fn watch_link(&mut self) {
        let lost = self.link_lost().is_some();
        if self.ctl.is_none() || !lost && self.status().is_some() {
            self.relink = None;
        } else if lost
            && self.status().is_some()
            && match self.link {
                // A board that is only silent keeps its port: opening it again would not help
                Some(Link::Serial(_)) => self.set.auto_connect && self.ctl.as_ref().is_some_and(|c| c.broken),
                Some(Link::Wifi(_)) => true,
                _ => false,
            }
        {
            self.relink.get_or_insert(self.now + RELINK_S);
        }
        if lost && !self.connect_open && !self.calling() && self.auto.asked.is_none() && self.relink.is_some_and(|at| self.now >= at) {
            self.relink = Some(self.now + RELINK_S);
            self.quiet = true;
            self.reconnect();
            self.quiet = false;
        }
    }

    /// Says so when control changed hands or a request was turned down.
    pub(super) fn watch_control(&mut self) {
        let watching = self.watching();
        let other = self.other_device().map(str::to_string);
        let Some(c) = self.ctl.as_mut().filter(|c| c.role().is_some()) else { return };
        if let Some(m) = c.paired() {
            let mut me = self.set.me();
            me.add(m);
            self.set.machines = auth::pack(&me.machines);
            self.pair_code.clear();
            return self.ok(t!("Paired, this device now connects without a code"));
        }
        let refusal = c.refusal();
        if self.status().is_some() && !self.calling() {
            self.pair_code.clear(); // it was not needed: the machine knows this device
        }
        match refusal {
            Some(r @ (Refusal::NotPaired | Refusal::PairClosed | Refusal::WrongCode)) => return self.not_let_in(r, false),
            Some(Refusal::Streaming) => self.take_ask = true,
            Some(r @ (Refusal::UsbOnly | Refusal::UsbOwner | Refusal::Uploading)) => self.warn(refusal_text(r)),
            _ => {}
        }
        if self.was_watching.is_some_and(|w| w != watching) {
            self.confirm_start = false;
            self.resume = None;
            self.confirm = None;
            self.jog_dir = None;
            self.take_ask = false;
            let text = match &other {
                Some(n) => t!("{} took control", n),
                None if watching => t!("Control released").into(),
                None => t!("This device now has control").into(),
            };
            self.events.add(Tone::Quiet, text.as_str());
            self.warn(text);
        }
        // Right after connecting it looks "free" for a moment; count from the first real role
        if !watching || other.is_some() || self.was_watching.is_some() {
            self.was_watching = Some(watching);
        }
        if other.is_none() {
            self.take_ask = false;
        }
    }

    /// The browser has no serial ports.
    #[cfg(target_arch = "wasm32")]
    pub fn connect_serial(&mut self) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub fn connect_serial(&mut self) {
        if let Some(c) = self.ctl.as_mut().filter(|c| c.link_error.is_some()) {
            c.hang_up(); // the system does not open a port that is still held
        }
        log::info!(target: "app", "opening {}", self.set.last_port); // the system can take long over it
        match crate::serial::Serial::open(&self.set.last_port) {
            Ok(s) => {
                self.link = Some(Link::Serial(self.set.last_port.clone()));
                self.connect(Box::new(s));
            }
            Err(e) => {
                let asked = self.ports.iter().any(|p| p.path == self.set.last_port && !p.allowed);
                self.auto.asked = asked.then(|| self.set.last_port.clone());
                if !self.quiet {
                    self.alert(crate::serial::open_error(&self.set.last_port, &e));
                }
            }
        }
    }

    /// Connects to a machine on the network. If a code was typed, pairs this device.
    pub fn connect_net(&mut self) {
        if self.pair_secret().is_err() {
            return self.alert(t!("The code has 16 letters and digits, enter the one on the label"));
        }
        if !self.quiet {
            self.button_wait = None;
            self.code_only = false;
        }
        self.dial(self.quiet);
    }

    fn dial(&mut self, quiet: bool) {
        let addr = self.set.wifi_addr.trim().to_string();
        self.asked = (addr.clone(), self.pair_code.clone());
        if let Some(dial) = self.dial {
            let link = dial(&addr);
            return self.answered(link, quiet);
        }
        let (tx, rx) = channel();
        self.calling = Some(Calling { quiet, step: Step::Dial(rx) });
        std::thread::spawn(move || tx.send(Tcp::open(&addr, sts_gate::PORT)));
    }

    /// A network connection is being made.
    pub fn calling(&self) -> bool {
        self.calling.is_some()
    }

    /// The user asked for a network connection and it is being made. Waiting for the button is not that: it goes on unseen.
    pub fn connecting(&self) -> bool {
        self.calling() && !self.for_the_button()
    }

    pub(super) fn watch_call(&mut self) {
        if self.connect_open && (self.set.wifi_addr.trim(), &self.pair_code) != (self.asked.0.as_str(), &self.asked.1) {
            // The user is typing something else
            self.calling = None;
            self.button_wait = None;
        }
        let Some(mut c) = self.calling.take() else { return };
        let done = match &mut c.step {
            Step::Dial(rx) => match rx.try_recv() {
                Ok(link) => return self.answered(link.map(|t| Box::new(t) as Box<dyn Transport>), c.quiet),
                Err(_) => Ok(false),
            },
            Step::Login(r, until) => match r.login(self.now) {
                Ok(false) if self.now > *until => Err(std::io::ErrorKind::TimedOut.into()),
                Err(e) => match r.refusal() {
                    Some(Refusal::Version) | None => Err(e),
                    Some(r) => return self.not_let_in(r, c.quiet),
                },
                x => x,
            },
        };
        match (done, c.step) {
            (Ok(true), Step::Login(r, _)) => {
                self.link = Some(Link::Wifi(self.asked.0.clone()));
                let again = self.again(c.quiet);
                self.connect(r);
                self.found_again = again;
            }
            (Ok(_), step) => self.calling = Some(Calling { step, ..c }),
            (Err(e), _) => self.no_answer(&e, c.quiet),
        }
    }

    fn answered(&mut self, link: std::io::Result<Box<dyn Transport>>, quiet: bool) {
        let code = self.pair_secret().unwrap_or_default();
        let mut me = self.set.me();
        if self.code_only {
            me.machines.clear();
        }
        match link.and_then(|t| Remote::new(t, me, code)) {
            Ok(r) => {
                let r = if self.again(quiet) { r.only_watch() } else { r };
                self.calling = Some(Calling { quiet, step: Step::Login(Box::new(r), self.now + LOGIN_S) });
            }
            Err(e) => self.no_answer(&e, quiet),
        }
    }

    /// Coming back by itself; waiting for the button is a connection the user asked for.
    fn again(&self, quiet: bool) -> bool {
        quiet && !self.for_the_button()
    }

    fn no_answer(&mut self, e: &std::io::Error, quiet: bool) {
        if !quiet {
            self.pair_why = None;
            self.alert(crate::tcp::open_error(&self.asked.0, e));
        }
    }

    /// The machine does not let this device in.
    fn not_let_in(&mut self, why: Refusal, quiet: bool) {
        self.close_link();
        let code = matches!(self.pair_secret(), Ok(Some(_)));
        if why == Refusal::NotPaired && code && !self.code_only {
            self.code_only = true; // the machine has forgotten this device, but the code is here
            return self.dial(quiet);
        }
        self.pair_why = Some(why);
        self.connect_open = true;
        if why == Refusal::PairClosed {
            self.button_wait.get_or_insert((self.now + RELINK_S, self.now + BUTTON_S));
        }
    }

    /// The device has the code and waits for the button on the machine to be pressed.
    pub fn for_the_button(&self) -> bool {
        self.pair_why == Some(Refusal::PairClosed) && self.button_wait.is_some()
    }

    /// Pairing was closed: asks again every two seconds, so that after the button is pressed nothing has to be typed or tapped here.
    /// The machine decides as before, a code is of no use to it until then.
    pub(super) fn watch_button(&mut self) {
        let Some((at, end)) = self.button_wait else { return };
        if !self.for_the_button() || !self.connect_open || self.now > end || !matches!(self.pair_secret(), Ok(Some(_))) {
            self.button_wait = None;
        } else if self.now >= at && !self.calling() {
            self.button_wait = Some((self.now + RELINK_S, end));
            self.dial(true);
        }
    }

    /// Gives up the connection that is being made.
    pub fn stop_calling(&mut self) {
        self.calling = None;
        self.button_wait = None;
        self.pair_why = None;
    }

    /// The connect dialog was closed.
    pub fn close_connect(&mut self) {
        self.connect_open = false;
        self.stop_calling();
    }

    /// Takes the address and the code out of the link in the QR ("http://192.168.1.20:7717/#e=…"). `false`: it is some other text.
    pub fn take_link(&mut self, text: &str) -> bool {
        let Some((at, code)) = text.rsplit_once(Secret::LINK) else { return false };
        let at = at.rsplit_once("://").map_or(at, |(_, a)| a).split('/').next().unwrap_or("").trim();
        if !at.is_empty() {
            self.set.wifi_addr = at.into();
        }
        self.pair_code = Secret::letters(code).take(Secret::LEN).collect();
        true
    }

    /// The code typed from the label; none if the field is empty.
    fn pair_secret(&self) -> Result<Option<Secret>, ()> {
        match self.pair_code.trim() {
            "" => Ok(None),
            s => Secret::parse(s).map(Some).ok_or(()),
        }
    }
}
