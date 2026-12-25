//! Turns in control: one device controls at a time, the others watch.
//!
//! Rules:
//! - Only bytes from the device in control go to grblHAL. STOP passes from every device.
//! - Control can be taken from another device. A cut from the SD card goes on; jogging is stopped first; a job sent line by
//!   line is taken over only if asked for explicitly ([`Take::Stop`]), and stops; it cannot be taken during a file upload.
//! - A computer connected to the main Pico over USB is in control and those on the network watch (the Pico reports this with `[USB:1]`).
//! - If the device in control falls silent or drops off: jogging stops at once, and a job sent line by line is held and
//!   cancelled (the torch goes off). A cut from the SD card without an area sensor is put on hold after [`ORPHAN_S`], while the torch
//!   is off (at the end of a part).
//! - A silent Pico is restarted once by the network card over its reset (RUN) line ([`FROZEN_S`]). The Picos' own watchdogs act
//!   earlier; this is for a freeze they cannot solve. Not done during a cut from the SD card: maybe only the wire is silent.
//!   If STOP comes for a silent board there is no waiting: the reset line turns the torch off too.

use crate::auth::{self, DEVICES_MAX, Device, DeviceId, Nonce, PAIR_S, PAIR_TRIES, Secret, Session};
use crate::frame::{Decoder, FromGate, Net, PROTO, Refusal, Role, Take, ToGate};
use crate::torch::{self, Report, Torch};
use crate::update::{Ask, Store, Update, Updater};
use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use num_traits::ToPrimitive;
pub use sts_package::Role as Card;

/// A device in control that is silent for this many seconds counts as disconnected.
pub const SILENT_S: f64 = 3.0;
/// Longest time a cut from the SD card goes on with nobody in control and no area sensor (until the part ends).
pub const ORPHAN_S: f64 = 30.0;
/// Longest time without a status query: nobody may be in control, or the device in control may be slow.
const POLL_S: f64 = 0.25;
/// The same while somebody watches: from reports further apart the way of the torch cannot be drawn.
const WATCHED_S: f64 = 0.15;
/// How often those who watch hear the last status again while a file is uploaded: the board tells nobody anything then.
const REPEAT_S: f64 = 1.0;
/// A Pico silent for this long counts as frozen. Its own watchdog acts after 8 seconds (`my_plugin.c`).
pub const FROZEN_S: f64 = 12.0;
/// When STOP is pressed and the board has been silent for this long, the reset line is used; the main Pico speaks every half second.
const NO_ANSWER_S: f64 = 2.0;
/// The board was restarted: the main Pico writes the same when its own watchdog restarts it, and the app knows this text.
const FROZEN_MSG: &[u8] = b"[MSG:Warning: STS17: card was frozen, restarted]\r\n";
/// The role is reported again at this interval (so that the elapsed time stays current).
const ROLE_S: f64 = 1.0;
/// A connection that has not logged in within this time is closed.
const LOGIN_S: f64 = 10.0;

const HOLD: u8 = b'!';
const STATUS: u8 = b'?';
/// A status report with everything in it. In the usual ones grblHAL leaves out what has not changed: the job zero, the torch, the alarm.
const STATUS_ALL: u8 = 0x87;
const RESET: u8 = 0x18;
const JOG_CANCEL: u8 = 0x85;

/// Commands that put the board in upload mode: coming from the network they would leave it stranded, and a cable would be needed to bring it back.
const USB_ONLY: [&str; 2] = ["$UF2", "$DFU"];

pub type Id = u32;

/// What has to go out.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// To a device (encoded messages).
    Client(Id, Vec<u8>),
    /// To grblHAL. Must be written in order.
    Board(Vec<u8>),
    /// Close the connection.
    Close(Id),
    /// The list of paired devices changed: write it to permanent memory (it is handed back to [`Gate::new`]).
    Save(Vec<u8>),
    /// Restart the network card (to try a new version or go back to the old one).
    Restart,
    /// A short pulse on the Pico's reset (RUN) line.
    Reset(Card),
    /// The Wi-Fi to join has changed: save it and connect.
    Wifi { ssid: String, pass: String },
}

struct Client {
    id: Id,
    name: String,
    device: DeviceId,
    /// Logged in.
    greeted: bool,
    since: f64,
    seen: f64,
    dec: Decoder,
    nonce: Nonce,
    /// The number sent by the device; `None` before the introduction.
    hello: Option<Nonce>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Motion {
    #[default]
    Unknown,
    Idle,
    Run,
    Jog,
    Hold {
        /// It has finished slowing down, a reset does not lose the position.
        done: bool,
    },
    Other,
}

/// A paired device as seen from the machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Paired {
    pub id: DeviceId,
    pub name: String,
    pub connected: bool,
    pub owner: bool,
}

pub struct Gate {
    secret: Secret,
    devices: Vec<Device>,
    /// Pairing is open: end time and tries left.
    pairing: Option<(f64, u8)>,
    up: Updater,
    /// Pieces of a package that arrived; written to memory by [`Gate::update`].
    packages: Vec<(usize, Vec<u8>)>,
    told: Option<Update>,
    clients: Vec<Client>,
    owner: Option<(Id, f64)>,
    now: f64,
    line: Vec<u8>,
    motion: Motion,
    torch: bool,
    seen_torch: Torch,
    /// The board is cutting from the SD card.
    sd: bool,
    sensor: bool,
    /// The main Pico is controlled by the computer on the USB cable; since when.
    usb: Option<f64>,
    net: Net,
    /// The line with the fitted parts reported by the board in `$I`; also sent to those who connect later.
    parts: Option<Vec<u8>>,
    /// When the main Pico and the head card last spoke. `None`: never, or restarted and expected to speak.
    main_heard: Option<f64>,
    head_heard: Option<f64>,
    asked_parts: bool,
    /// Lines waiting for an answer (`true`: cutting line, `false`: `$` command), and how many of the first ones belong to the previous owner.
    waiting: VecDeque<bool>,
    /// A line the device in control has not finished yet.
    typed: Vec<u8>,
    stale: usize,
    raw: bool,
    /// A job sent line by line is being cancelled: reset once the machine has stopped.
    cancel: bool,
    /// "Idle" reports in a row since the cancel: the first may have been asked for before it.
    idle_seen: u8,
    orphan_since: Option<f64>,
    last_poll: f64,
    /// Somebody does not know the whole state yet.
    ask_all: bool,
    last_status: Vec<u8>,
    last_role: f64,
    out: Vec<Out>,
}

impl Gate {
    /// `secret`: the code on the label. `saved`: content of the last [`Out::Save`], empty on the first start.
    pub fn new(secret: Secret, saved: &[u8], up: Updater) -> Self {
        Self {
            up,
            packages: Vec::new(),
            told: None,
            secret,
            devices: auth::unpack(saved),
            pairing: None,
            clients: Vec::new(),
            owner: None,
            now: 0.0,
            line: Vec::new(),
            motion: Motion::Unknown,
            torch: false,
            seen_torch: Torch::default(),
            sd: false,
            sensor: false,
            usb: None,
            net: Net::default(),
            parts: None,
            main_heard: None,
            head_heard: None,
            asked_parts: false,
            waiting: VecDeque::new(),
            typed: Vec::new(),
            stale: 0,
            raw: false,
            cancel: false,
            idle_seen: 0,
            orphan_since: None,
            last_poll: f64::NEG_INFINITY,
            ask_all: false,
            last_status: Vec::new(),
            last_role: f64::NEG_INFINITY,
            out: Vec::new(),
        }
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        core::mem::take(&mut self.out)
    }

    pub fn owner(&self) -> Option<&str> {
        self.owner.map(|(id, _)| self.name(id))
    }

    /// Devices that have logged in. A browser that is only downloading the page is not one.
    pub fn connected(&self) -> usize {
        self.clients.iter().filter(|c| c.greeted).count()
    }

    pub fn paired(&self) -> Vec<Paired> {
        let here = |d: &Device, own: bool| self.clients.iter().any(|c| c.greeted && c.device == d.id && (!own || self.owns(c.id)));
        self.devices.iter().map(|d| Paired { id: d.id, name: d.name.clone(), connected: here(d, false), owner: here(d, true) }).collect()
    }

    /// The device in control is moving the machine itself or uploading to it: that ends if its connection does. A cut from the SD card goes on.
    pub fn at_work(&self, device: DeviceId) -> bool {
        let owner = self.owner.and_then(|(o, _)| self.clients.iter().find(|c| c.id == o));
        owner.is_some_and(|c| c.device == device) && (self.raw || self.motion == Motion::Jog || self.streaming())
    }

    fn name(&self, id: Id) -> &str {
        self.clients.iter().find(|c| c.id == id).map_or("", |c| c.name.as_str())
    }

    /// The pairing button on the machine was pressed.
    pub fn open_pairing(&mut self, now: f64) {
        self.pairing = Some((now + PAIR_S, PAIR_TRIES));
    }

    /// Seconds until pairing closes (for the status light).
    pub fn pairing_left(&self, now: f64) -> Option<f64> {
        self.pairing.map(|(end, _)| end - now).filter(|s| *s > 0.0)
    }

    /// `nonce`: new for every connection, from the hardware random number generator.
    pub fn connect(&mut self, id: Id, nonce: Nonce, now: f64) {
        self.now = now;
        self.clients.push(Client { id, name: String::new(), device: [0; 8], greeted: false, since: now, seen: now, dec: Decoder::default(), nonce, hello: None });
    }

    /// Flash may be written: no job is sent line by line and no line is waiting for an answer.
    pub fn calm(&self) -> bool {
        !self.streaming() && self.waiting.is_empty()
    }

    /// The state of the network card on the network has changed.
    pub fn set_net(&mut self, net: Net) {
        if self.net != net {
            self.net = net;
            let m = FromGate::Net(self.net.clone());
            self.greeted().into_iter().for_each(|id| self.send(id, &m));
        }
    }

    /// Bytes from a device.
    pub fn from_client(&mut self, id: Id, bytes: &[u8], now: f64) {
        if let Some(c) = self.clients.iter_mut().find(|c| c.id == id) {
            c.dec.push(bytes);
        }
        while let Some(c) = self.clients.iter_mut().find(|c| c.id == id) {
            match c.dec.to_gate() {
                Ok(Some(m)) => self.message(id, m, now),
                Ok(None) => return,
                Err(_) => {
                    self.out.push(Out::Close(id));
                    return self.disconnect(id, now);
                }
            }
        }
    }

    pub fn disconnect(&mut self, id: Id, now: f64) {
        self.now = now;
        self.clients.retain(|c| c.id != id);
        if self.owns(id) {
            self.owner_lost();
        }
    }

    fn owns(&self, id: Id) -> bool {
        self.owner.is_some_and(|(o, _)| o == id)
    }

    fn message(&mut self, id: Id, m: ToGate, now: f64) {
        self.now = now;
        let Some(c) = self.clients.iter_mut().find(|c| c.id == id) else { return };
        c.seen = now;
        if !c.greeted {
            return self.login(id, m);
        }
        let mine = self.owns(id);
        match m {
            ToGate::Stop => self.stop(),
            ToGate::Data(_) | ToGate::Raw(_) | ToGate::Take(_) if self.up.state.busy() => self.send(id, &FromGate::Refused(Refusal::Updating)),
            ToGate::Take(how) => self.take(id, how),
            ToGate::Release if mine => self.owner_lost(),
            // Flash is not erased while cutting line by line: the board cannot listen to the line meanwhile
            ToGate::Package { at, data } if mine && !self.streaming() => self.packages.push((at as usize, data)),
            ToGate::Install if mine => {
                let idle = self.motion == Motion::Idle && !self.torch && !self.sd && !self.raw && self.waiting.is_empty();
                self.up.install(idle, now);
            }
            ToGate::Data(d) if mine => self.owner_data(id, d),
            ToGate::Data(_) => self.send(id, &FromGate::Refused(Refusal::NotOwner)),
            ToGate::Raw(on) if mine => self.raw = on,
            ToGate::Forget(d) if mine => self.forget(d),
            ToGate::Wifi { ssid, pass } if mine => self.out.push(Out::Wifi { ssid, pass }),
            _ => {}
        }
    }

    /// A device that has not logged in can only introduce itself, give proof or pair.
    fn login(&mut self, id: Id, m: ToGate) {
        let machine = self.machine();
        let Some(c) = self.clients.iter_mut().find(|c| c.id == id) else { return };
        match (m, c.hello) {
            (ToGate::Hello { proto, .. }, _) if proto != PROTO => self.reject(id, Refusal::Version),
            (ToGate::Hello { device, nonce, name, .. }, None) => {
                c.hello = Some(nonce);
                c.device = device;
                c.name = if name.trim().is_empty() { "Unnamed device".to_string() } else { name.trim().to_string() };
                let nonce = c.nonce;
                self.send(id, &FromGate::Challenge { machine, nonce });
            }
            (ToGate::Proof(p), Some(theirs)) => {
                let (ours, device) = (c.nonce, c.device);
                match self.devices.iter().find(|d| d.id == device).map(|d| d.key) {
                    Some(k) if auth::proves(&k, "login", &ours, &theirs, &p) => self.enter(id, &k),
                    _ => self.reject(id, Refusal::NotPaired),
                }
            }
            (ToGate::Pair(p), Some(theirs)) => {
                let Some((_, tries)) = self.pairing.filter(|(end, n)| self.now < *end && *n > 0) else {
                    return self.reject(id, Refusal::PairClosed);
                };
                let (ours, d, name) = (c.nonce, c.device, c.name.clone());
                if !auth::proves(self.secret.bytes(), "pair", &ours, &theirs, &p) {
                    self.pairing = self.pairing.map(|(end, _)| (end, tries - 1));
                    return self.reject(id, Refusal::WrongCode);
                }
                self.pairing = None; // one press, one device
                let key = auth::derive(self.secret.bytes(), "device", &ours, &theirs);
                self.devices.retain(|x| x.id != d);
                if self.devices.len() >= DEVICES_MAX {
                    self.devices.remove(0); // the oldest one goes
                }
                self.devices.push(Device { id: d, key, name });
                self.save();
                self.enter(id, &key);
            }
            _ => {}
        }
    }

    /// Identity of the machine: derived from the code without giving it away.
    fn machine(&self) -> DeviceId {
        let k = auth::derive(self.secret.bytes(), "machine", &[0; 16], &[0; 16]);
        core::array::from_fn(|i| k[i])
    }

    fn enter(&mut self, id: Id, key: &auth::Key) {
        let Some(c) = self.clients.iter_mut().find(|c| c.id == id) else { return };
        c.dec.secure(Session::new(key, &c.nonce, &c.hello.unwrap_or_default()));
        c.greeted = true;
        let model = self.up.me.model.clone();
        self.send(id, &FromGate::Welcome { model });
        self.tell_role(id);
        self.tell_devices();
        let u = self.up.state.clone();
        self.send(id, &FromGate::Update(u));
        let n = self.net.clone();
        self.send(id, &FromGate::Net(n));
        if let Some(p) = self.parts.clone() {
            self.send(id, &FromGate::Data(p));
        }
        self.ask_all = true;
    }

    fn reject(&mut self, id: Id, why: Refusal) {
        self.send(id, &FromGate::Refused(why));
        self.out.push(Out::Close(id));
        self.disconnect(id, self.now);
    }

    fn save(&mut self) {
        self.out.push(Out::Save(auth::pack(&self.devices)));
    }

    /// Removes a paired device. If it is connected its connection closes at once, and what it was moving stops as if it had dropped off.
    pub fn forget(&mut self, device: DeviceId) {
        self.devices.retain(|d| d.id != device);
        self.save();
        let gone: Vec<Id> = self.clients.iter().filter(|c| c.device == device).map(|c| c.id).collect();
        gone.into_iter().for_each(|id| self.reject(id, Refusal::NotPaired));
        self.tell_devices();
    }

    fn tell_devices(&mut self) {
        let m = FromGate::Devices(self.devices.iter().map(|d| (d.id, d.name.clone())).collect());
        self.greeted().into_iter().for_each(|id| self.send(id, &m));
    }

    fn take(&mut self, id: Id, how: Take) {
        match self.owner {
            _ if self.usb.is_some() => {
                if how != Take::IfFree {
                    self.send(id, &FromGate::Refused(Refusal::UsbOwner));
                }
                return;
            }
            Some((o, _)) if o == id || how == Take::IfFree => return,
            Some(_) if self.raw => return self.send(id, &FromGate::Refused(Refusal::Uploading)),
            Some(_) if self.streaming() && how == Take::Ask => return self.send(id, &FromGate::Refused(Refusal::Streaming)),
            Some(_) => self.leave_motion(),
            None => {}
        }
        self.stale = self.waiting.len(); // the old device's pending "ok"s must not mix with the new one's
        self.typed.clear();
        self.owner = Some((id, self.now));
        self.orphan_since = None;
        self.tell_roles();
    }

    /// A job sent line by line is running and the board is not reading from the SD card. During a pierce delay (G4) grblHAL reports
    /// "Idle" with the torch burning, so the torch and the unanswered cutting lines are looked at too.
    fn streaming(&self) -> bool {
        !self.sd && !self.cancel && (self.torch || self.waiting.contains(&true) || matches!(self.motion, Motion::Run | Motion::Hold { .. }))
    }

    /// Makes a running motion safe while the owner changes or drops off.
    fn leave_motion(&mut self) {
        if self.motion == Motion::Jog {
            self.board(&[JOG_CANCEL]);
        } else if self.streaming() {
            self.cancel = true;
            self.idle_seen = 0;
            self.board(&[HOLD]);
        }
    }

    fn owner_lost(&mut self) {
        if self.raw {
            // Half an upload: cancel YMODEM, then the board goes back to talking normally
            self.board(&[RESET, RESET]);
            self.raw = false;
        }
        self.leave_motion();
        self.owner = None;
        self.stale = self.waiting.len();
        self.orphan_since = Some(self.now);
        self.tell_roles();
    }

    fn stop(&mut self) {
        if self.raw {
            self.board(&[RESET, RESET]); // in YMODEM 0x18 is a cancel; the reset is handled after it
            self.raw = false;
        }
        self.board(&[RESET]);
        self.waiting.clear();
        self.typed.clear();
        self.stale = 0;
        self.cancel = false;
        self.torch = false;
        self.seen_torch = Torch::default();
        if !self.up.state.busy() && self.main_heard.is_some_and(|t| self.now - t > NO_ANSWER_S) {
            self.restart_main();
        }
    }

    fn restart_main(&mut self) {
        self.main_heard = None; // not tried again until it speaks
        self.out.push(Out::Reset(Card::Main));
        self.tell_all(FROZEN_MSG.to_vec());
    }

    /// Restarts a frozen Pico. A board that never spoke is not fitted or is in upload mode; and while controlled from USB
    /// that computer may be flashing software.
    fn watch_cards(&mut self) {
        if self.up.state.busy() || self.raw {
            // It may be silent while writing or uploading
            self.main_heard = self.main_heard.map(|_| self.now);
            self.head_heard = self.head_heard.map(|_| self.now);
        }
        if self.usb.is_some() || self.sd {
            return;
        }
        let frozen = |t: Option<f64>| t.is_some_and(|t| self.now - t > FROZEN_S);
        if frozen(self.main_heard) {
            self.restart_main();
        } else if frozen(self.head_heard) && self.main_heard.is_some_and(|t| self.now - t < NO_ANSWER_S) && self.motion == Motion::Idle && !self.torch {
            self.head_heard = None;
            self.out.push(Out::Reset(Card::Head));
        }
    }

    fn owner_data(&mut self, id: Id, d: Vec<u8>) {
        if self.raw {
            self.out.push(Out::Board(d));
            return;
        }
        // Real-time commands (`?`, `!`, `~`, reset, above 0x80) do not wait; lines go out when complete, so that they can be checked
        let mut out = Vec::with_capacity(d.len());
        for b in d {
            match b {
                RESET => {
                    out.push(b);
                    self.typed.clear();
                    self.waiting.clear();
                    self.stale = 0;
                    self.cancel = false;
                }
                STATUS => {
                    out.push(b);
                    self.last_poll = self.now;
                }
                HOLD | b'~' | 0x80.. => out.push(b),
                b'\n' => {
                    let l = core::mem::take(&mut self.typed);
                    let t = String::from_utf8_lossy(&l);
                    let t = t.trim();
                    self.waiting.push_back(!t.is_empty() && !t.starts_with('$'));
                    // The board drops the spaces and takes a value after the name too
                    let name: String = t.chars().filter(|c| *c != ' ').map(|c| c.to_ascii_uppercase()).collect();
                    if USB_ONLY.iter().any(|c| name.contains(c)) {
                        self.send(id, &FromGate::Refused(Refusal::UsbOnly));
                    } else {
                        out.extend_from_slice(&l);
                    }
                    out.push(b'\n'); // an empty line gets an "ok" too: the order of answers does not shift
                }
                // The board would end the line at a carriage return and take a letter back at a backspace: it would read another line than we do
                _ if b.is_ascii_control() => {}
                _ if self.typed.len() < 256 => self.typed.push(b),
                _ => {}
            }
        }
        if !out.is_empty() {
            self.out.push(Out::Board(out));
        }
    }

    /// Bytes from grblHAL.
    pub fn from_board(&mut self, d: &[u8], now: f64) {
        self.now = now;
        if !d.is_empty() {
            self.main_heard = Some(now);
        }
        if self.raw {
            // YMODEM answers are not lines, they go to the uploader as they are
            if let Some((o, _)) = self.owner {
                self.send(o, &FromGate::Data(d.to_vec()));
            }
            return;
        }
        for &b in d {
            self.line.push(b);
            if b == b'\n' || self.line.len() > 1024 {
                let line = core::mem::take(&mut self.line);
                self.board_line(line);
            }
        }
    }

    fn board_line(&mut self, line: Vec<u8>) {
        let t = String::from_utf8_lossy(&line);
        let t = t.trim();
        if self.up.state.busy() {
            self.up.board_line(t, self.now);
            if t == "ok" || t.starts_with("error:") || t.starts_with("[STSU:") {
                return; // answer to the updater's lines
            }
        }
        if t == "ok" || t.starts_with("error:") {
            if self.waiting.pop_front().is_none() && self.sd && t != "ok" {
                return self.tell_all(line); // a line of the file on the SD card: that was the end of the cut
            }
            if self.stale > 0 {
                self.stale -= 1;
                return;
            }
            return self.tell_owner(line);
        }
        if let Some(s) = t.strip_prefix('<') {
            self.status(s.trim_end_matches('>'));
            self.last_status.clone_from(&line);
            return self.tell_all(line);
        }
        if let Some(on) = t.strip_prefix("[USB:") {
            return self.usb(on.starts_with('1'));
        }
        if let Some(parts) = t.strip_prefix("[STS17:") {
            self.sensor = parts.trim_end_matches(']').split('|').any(|p| p == "SENSOR:1");
            self.parts = Some(line.clone());
            return self.tell_all(line);
        }
        if t.starts_with("GrblHAL") || t.starts_with("Grbl ") {
            // The board restarted: the pending answers will not come
            self.waiting.clear();
            self.stale = 0;
            self.cancel = false;
            self.sd = false;
            self.parts = None;
            self.asked_parts = false;
            return self.tell_all(line);
        }
        if t.starts_with("ALARM:") || t.starts_with("[MSG:") {
            return self.tell_all(line);
        }
        self.tell_owner(line)
    }

    /// The main Pico gave control to USB or took it back.
    fn usb(&mut self, on: bool) {
        if on == self.usb.is_some() {
            return;
        }
        self.usb = on.then_some(self.now);
        // The Pico switches in either direction only while the machine is idle: no job is running and no pending answer will come
        self.owner = None;
        self.waiting.clear();
        self.typed.clear();
        self.stale = 0;
        self.cancel = false;
        self.tell_roles();
    }

    fn status(&mut self, s: &str) {
        let mut parts = s.split('|');
        let state = parts.next().unwrap_or("");
        self.motion = match state.split(':').next().unwrap_or("") {
            "Idle" => Motion::Idle,
            "Run" => Motion::Run,
            "Jog" => Motion::Jog,
            "Hold" => Motion::Hold { done: state.ends_with(":0") },
            _ => Motion::Other,
        };
        self.sd = false;
        let mut r = Report { alarm: state.starts_with("Alarm"), held: state == "Hold:0", ..Default::default() };
        for p in parts {
            if p.starts_with("SD:") {
                self.sd = true;
            }
            if p.strip_prefix("HEAD:").is_some_and(|h| !h.starts_with('-')) {
                self.head_heard = Some(self.now);
            }
            if let Some(a) = p.strip_prefix("A:") {
                r.output = Some(torch::output(a));
            }
            if let Some((_, s)) = p.strip_prefix("FS:").and_then(|v| v.split_once(',')) {
                r.power = s.parse().unwrap_or(0.0);
            }
        }
        self.torch = self.seen_torch.report(r);
        self.idle_seen = if self.motion == Motion::Idle { self.idle_seen.saturating_add(1) } else { 0 };
        if self.cancel && (self.motion == (Motion::Hold { done: true }) || self.idle_seen >= 2) {
            self.cancel = false;
            self.waiting.clear();
            self.stale = 0;
            self.board(&[RESET]);
        }
        if self.owner.is_none() && self.sd && self.orphan_since.is_none() {
            self.orphan_since = Some(self.now); // the network card restarted during a cut
        }
        // Nobody in control and no sensor watching the area: stop when the current part ends
        if self.owner.is_none() && self.sd && !self.sensor && self.motion == Motion::Run && self.orphan_since.is_some_and(|t| self.now - t >= ORPHAN_S) && !self.torch {
            self.board(&[HOLD]);
        }
    }

    /// Called regularly (at least a few times a second).
    pub fn tick(&mut self, now: f64) {
        self.now = now;
        let idle: Vec<Id> = self.clients.iter().filter(|c| !c.greeted && now - c.since > LOGIN_S).map(|c| c.id).collect();
        for id in idle {
            self.out.push(Out::Close(id));
            self.disconnect(id, now);
        }
        if let Some((o, _)) = self.owner
            && self.clients.iter().find(|c| c.id == o).is_none_or(|c| now - c.seen > SILENT_S)
        {
            self.owner_lost();
        }
        self.watch_cards();
        let watched = self.greeted().into_iter().any(|id| !self.owns(id));
        if self.raw {
            self.ask_all = true; // afterwards
            if now - self.last_poll >= REPEAT_S && !self.last_status.is_empty() {
                self.last_poll = now;
                let m = FromGate::Data(self.last_status.clone());
                self.greeted().into_iter().filter(|id| !self.owns(*id)).collect::<Vec<_>>().into_iter().for_each(|id| self.send(id, &m));
            }
        } else if self.ask_all || now - self.last_poll >= if watched { WATCHED_S } else { POLL_S } {
            // Not needed while the device in control asks itself; if it is silent or there is none, we follow the status
            self.last_poll = now;
            let all = core::mem::take(&mut self.ask_all);
            self.board(&[if all { STATUS_ALL } else { STATUS }]);
        }
        if !self.up.state.busy()
            && self.parts.is_none()
            && !self.asked_parts
            && self.usb.is_none()
            && self.owner.is_none()
            && self.waiting.is_empty()
            && !self.sd
            && matches!(self.motion, Motion::Idle | Motion::Other)
        {
            // Whether there is an area sensor: must be known before anyone connects. No line is sent while cutting from the SD card (it would stop the job).
            self.asked_parts = true;
            self.waiting.push_back(false);
            self.stale = 1;
            self.board(b"$I\n");
        }
        if now - self.last_role >= ROLE_S {
            self.tell_roles();
        }
    }

    /// Once at start-up, after the network is up: carry on a half-finished update.
    pub fn boot(&mut self, store: &mut dyn Store, now: f64) {
        self.up.boot(store, now);
    }

    /// The update work: the only place that touches memory. Called on every round together with [`Gate::tick`].
    pub fn update(&mut self, store: &mut dyn Store, now: f64) {
        for (at, d) in core::mem::take(&mut self.packages) {
            self.up.package(at, &d, store);
            self.told = None; // the sender waits for an answer: when a half-sent package is carried on the state may not have changed
        }
        self.up.step(store, now);
        for a in self.up.take_asks() {
            match a {
                Ask::Board(l) => self.board(&[l.as_bytes(), b"\n"].concat()),
                Ask::Restart => self.out.push(Out::Restart),
            }
        }
        if self.told.as_ref() != Some(&self.up.state) {
            self.told = Some(self.up.state.clone());
            let m = FromGate::Update(self.up.state.clone());
            self.greeted().into_iter().for_each(|id| self.send(id, &m));
        }
    }

    fn board(&mut self, d: &[u8]) {
        self.out.push(Out::Board(d.to_vec()));
    }

    fn send(&mut self, id: Id, m: &FromGate) {
        let mut b = Vec::new();
        m.encode(&mut b);
        self.out.push(Out::Client(id, b));
    }

    fn tell_owner(&mut self, line: Vec<u8>) {
        if let Some((id, _)) = self.owner {
            self.send(id, &FromGate::Data(line));
        }
    }

    fn tell_all(&mut self, line: Vec<u8>) {
        let m = FromGate::Data(line);
        self.greeted().into_iter().for_each(|id| self.send(id, &m));
    }

    fn greeted(&self) -> Vec<Id> {
        self.clients.iter().filter(|c| c.greeted).map(|c| c.id).collect()
    }

    fn role_of(&self, id: Id) -> Role {
        match self.owner {
            None => self.usb.map_or(Role::Free, |since| Role::Other { name: "USB".into(), secs: (self.now - since).max(0.0).to_u32().unwrap_or(u32::MAX) }),
            Some((o, _)) if o == id => Role::Mine,
            Some((o, since)) => Role::Other { name: self.name(o).to_string(), secs: (self.now - since).max(0.0).to_u32().unwrap_or(u32::MAX) },
        }
    }

    fn tell_role(&mut self, id: Id) {
        let r = self.role_of(id);
        self.send(id, &FromGate::Role(r));
    }

    fn tell_roles(&mut self) {
        self.last_role = self.now;
        self.greeted().into_iter().for_each(|id| self.tell_role(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up() -> Updater {
        let me = sts_package::Identity::test_machine();
        Updater::new(me, sts_package::Keys::default(), "1.0.0")
    }

    struct Rig {
        g: Gate,
        t: f64,
        board: Vec<u8>,
        got: Vec<(Id, FromGate)>,
        closed: Vec<Id>,
        saved: Option<Vec<u8>>,
        reset: Vec<Card>,
    }

    impl Rig {
        fn new() -> Self {
            let devices: Vec<Device> = (1..=9).map(|n| Device { id: [n; 8], key: [n; 32], name: String::new() }).collect();
            Self { g: Gate::new(Secret::new([7; 10]), &auth::pack(&devices), up()), saved: None, reset: Vec::new(), t: 0.0, board: Vec::new(), got: Vec::new(), closed: Vec::new() }
        }
        fn drain(&mut self) {
            for o in self.g.take_out() {
                match o {
                    Out::Board(b) => self.board.extend(b),
                    Out::Close(id) => self.closed.push(id),
                    Out::Save(b) => self.saved = Some(b),
                    Out::Reset(c) => self.reset.push(c),
                    Out::Restart | Out::Wifi { .. } => {}
                    Out::Client(id, b) => {
                        let mut d = Decoder::default();
                        d.push(&b);
                        while let Some(m) = d.from_gate().unwrap() {
                            self.got.push((id, m));
                        }
                    }
                }
            }
        }
        fn msg(&mut self, id: Id, m: ToGate) {
            self.g.message(id, m, self.t);
            self.drain();
        }
        fn hello(&mut self, id: Id, name: &str) {
            self.g.connect(id, [id.to_le_bytes()[0]; 16], self.t);
            self.msg(id, ToGate::Hello { proto: PROTO, device: [id.to_le_bytes()[0]; 8], nonce: [42; 16], name: name.into() });
        }
        fn join(&mut self, id: Id, name: &str) {
            self.hello(id, name);
            self.msg(id, ToGate::Proof(auth::derive(&[id.to_le_bytes()[0]; 32], "login", &[id.to_le_bytes()[0]; 16], &[42; 16])));
        }
        fn pair(&mut self, id: Id, secret: &[u8]) {
            self.hello(id, "New phone");
            self.msg(id, ToGate::Pair(auth::derive(secret, "pair", &[id.to_le_bytes()[0]; 16], &[42; 16])));
        }
        fn board_says(&mut self, s: &str) {
            self.g.from_board(s.as_bytes(), self.t);
            self.drain();
        }
        /// Devices advance time by sending signs of life.
        fn wait(&mut self, secs: f64, alive: &[Id]) {
            let end = self.t + secs;
            while self.t < end {
                self.t += 0.1;
                alive.iter().for_each(|&id| self.g.message(id, ToGate::Beat, self.t));
                self.g.tick(self.t);
                self.drain();
            }
        }
        fn board_sent(&mut self) -> Vec<u8> {
            core::mem::take(&mut self.board).into_iter().filter(|b| ![STATUS, STATUS_ALL].contains(b)).collect()
        }
        fn last_role(&self, id: Id) -> Role {
            self.got.iter().rev().find_map(|(i, m)| if let (true, FromGate::Role(r)) = (*i == id, m) { Some(r.clone()) } else { None }).unwrap()
        }
        fn data(&mut self, id: Id) -> String {
            let v: Vec<u8> = self.got.iter().filter(|(i, _)| *i == id).filter_map(|(_, m)| if let FromGate::Data(d) = m { Some(d.clone()) } else { None }).flatten().collect();
            self.got.clear();
            String::from_utf8(v).unwrap()
        }
    }

    fn two() -> Rig {
        let mut r = Rig::new();
        r.join(1, "PC");
        r.join(2, "Atölye telefonu");
        r.msg(1, ToGate::Take(Take::Ask));
        r
    }

    #[test]
    fn only_the_owner_reaches_the_board() {
        let mut r = two();
        assert_eq!(r.last_role(1), Role::Mine);
        assert_eq!(r.last_role(2), Role::Other { name: "PC".into(), secs: 0 });
        r.msg(1, ToGate::Data(b"G0 X1\n".to_vec()));
        r.msg(2, ToGate::Data(b"G0 X99\n".to_vec()));
        assert_eq!(r.board_sent(), b"G0 X1\n");
        assert_eq!(r.got.last(), Some(&(2, FromGate::Refused(Refusal::NotOwner))));
    }

    #[test]
    fn everybody_sees_the_status_only_the_owner_gets_answers() {
        let mut r = two();
        r.data(1);
        r.msg(1, ToGate::Data(b"$$\n".to_vec()));
        r.board_says("$100=271.186\r\nok\r\n<Idle|MPos:1,2,0>\r\nALARM:10\r\n");
        assert_eq!(r.data(2), "<Idle|MPos:1,2,0>\r\nALARM:10\r\n");
        r.board_says("ok\r\n");
        assert_eq!(r.data(2), "");
    }

    #[test]
    fn a_newcomer_is_told_everything_but_nothing_is_asked_during_an_upload() {
        let mut r = two();
        r.wait(1.0, &[1, 2]);
        r.board_says("<Idle|MPos:1,2,0>\r\n");
        r.msg(1, ToGate::Raw(true));
        r.board.clear();
        r.got.clear();
        r.join(3, "Tablet");
        r.wait(2.5, &[1, 2, 3]);
        assert!(r.board.is_empty(), "every byte would end up in the file: {:?}", r.board);
        assert!(r.got.iter().all(|(id, m)| *id != 1 || !matches!(m, FromGate::Data(_))), "the uploader waits for other answers");
        assert_eq!(r.data(3), "<Idle|MPos:1,2,0>\r\n".repeat(2), "the others see that the machine is there");
        r.msg(1, ToGate::Raw(false));
        r.wait(0.2, &[1, 2, 3]);
        assert_eq!(r.board.first(), Some(&STATUS_ALL));
    }

    #[test]
    fn a_frozen_board_is_reset_once() {
        let mut r = two();
        r.wait(20.0, &[1, 2]);
        assert!(r.reset.is_empty(), "a board that never spoke is not fitted");
        r.board_says("<Idle|MPos:1,2,0>\r\n");
        r.wait(FROZEN_S - 0.5, &[1, 2]);
        assert!(r.reset.is_empty());
        r.data(2);
        r.wait(30.0, &[1, 2]);
        assert_eq!(r.reset, [Card::Main], "not tried a second time until it speaks again");
        assert!(r.data(2).contains("STS17: card was frozen, restarted"));
        r.board_says("GrblHAL 1.1f\r\n<Idle|MPos:0,0,0>\r\n");
        r.wait(FROZEN_S + 1.0, &[1, 2]);
        assert_eq!(r.reset.len(), 2);
    }

    #[test]
    fn a_silent_board_is_left_alone_while_cutting_from_sd_or_led_by_usb() {
        for s in ["<Run|MPos:1,1,0|A:S|SD:42.0,/A.NC>\r\n", "<Idle|MPos:0,0,0>\r\n[USB:1]\r\n"] {
            let mut r = two();
            r.board_says(s);
            r.wait(60.0, &[1, 2]);
            assert!(r.reset.is_empty(), "{s}");
        }
    }

    #[test]
    fn stop_resets_a_board_that_does_not_answer() {
        let mut r = two();
        r.board_says("<Run|MPos:1,1,0|A:S|SD:42.0,/A.NC>\r\n");
        r.wait(1.0, &[1, 2]);
        r.msg(2, ToGate::Stop);
        assert!(r.reset.is_empty(), "for a board that talks a command is enough");
        r.wait(2.0, &[1, 2]);
        r.msg(2, ToGate::Stop);
        r.msg(2, ToGate::Stop);
        assert_eq!(r.reset, [Card::Main]);
    }

    #[test]
    fn a_silent_head_card_is_reset_while_the_machine_rests() {
        let mut r = two();
        let say = |r: &mut Rig, s: &str, secs: usize| {
            for _ in 0..secs {
                r.board_says(s);
                r.wait(1.0, &[1, 2]);
            }
        };
        say(&mut r, "<Idle|HEAD:-1,7,->\r\n", 20);
        assert!(r.reset.is_empty(), "not known to be fitted");
        say(&mut r, "<Idle|HEAD:1,0,->\r\n", 2);
        say(&mut r, "<Run|HEAD:-1,7,->\r\n", 20);
        assert!(r.reset.is_empty(), "wait while the machine runs");
        say(&mut r, "<Idle|HEAD:-1,7,->\r\n", 20);
        assert_eq!(r.reset, [Card::Head]);
    }

    #[test]
    fn the_computer_on_the_cable_comes_first() {
        let mut r = two();
        r.board_says("[USB:1]\r\n[USB:1]\r\n");
        assert_eq!(r.last_role(1), Role::Other { name: "USB".into(), secs: 0 });
        r.msg(1, ToGate::Data(b"G0 X1\n".to_vec()));
        r.msg(2, ToGate::Take(Take::Stop));
        assert_eq!(r.got.last(), Some(&(2, FromGate::Refused(Refusal::UsbOwner))));
        assert!(r.board_sent().is_empty());
        r.msg(2, ToGate::Stop);
        assert_eq!(r.board_sent(), [RESET], "STOP always passes");
        r.board_says("[USB:0]\r\n");
        r.msg(2, ToGate::Take(Take::IfFree));
        assert_eq!(r.last_role(2), Role::Mine);
    }

    #[test]
    fn anyone_can_stop() {
        let mut r = two();
        r.msg(2, ToGate::Stop);
        assert_eq!(r.board_sent(), [RESET]);
    }

    #[test]
    fn strangers_can_do_nothing() {
        let mut r = two();
        r.g.connect(9, [0; 16], 0.0);
        for m in [ToGate::Stop, ToGate::Take(Take::Stop), ToGate::Data(b"M3\n".to_vec())] {
            r.msg(9, m);
        }
        assert!(r.board_sent().is_empty());
        r.board_says("<Idle>\r\n");
        assert!(!r.got.iter().any(|(i, _)| *i == 9));
        r.msg(9, ToGate::Hello { proto: 1, device: [0; 8], nonce: [0; 16], name: "eski".into() });
        assert_eq!(r.closed, [9]);
    }

    #[test]
    fn taking_over_an_sd_cut_does_not_stop_it() {
        let mut r = two();
        r.board_says("<Run|MPos:1,1,0|A:S|SD:42.0,/A.NC>\r\n");
        r.wait(5.0, &[1, 2]);
        r.board_sent();
        r.msg(2, ToGate::Take(Take::Ask));
        assert!(r.board_sent().is_empty(), "the cut should go on");
        assert_eq!(r.last_role(2), Role::Mine);
        assert_eq!(r.last_role(1), Role::Other { name: "Atölye telefonu".into(), secs: 0 });
    }

    #[test]
    fn taking_over_a_jog_stops_it_first() {
        let mut r = two();
        r.board_says("<Jog|MPos:1,1,0>\r\n");
        r.msg(2, ToGate::Take(Take::Ask));
        assert_eq!(r.board_sent(), [JOG_CANCEL]);
    }

    #[test]
    fn a_streamed_job_is_taken_only_on_purpose_and_then_ends_safely() {
        let mut r = two();
        r.msg(1, ToGate::Data(b"G1 X1\nG1 X2\n".to_vec()));
        r.board_says("<Run|MPos:1,1,0|A:S>\r\n");
        r.board_sent();
        r.msg(2, ToGate::Take(Take::Ask));
        assert_eq!(r.got.last(), Some(&(2, FromGate::Refused(Refusal::Streaming))));
        assert!(r.board_sent().is_empty());
        r.msg(2, ToGate::Take(Take::Stop));
        assert_eq!(r.board_sent(), [HOLD], "slow down first: a reset during motion loses the position");
        r.board_says("<Hold:1|MPos:1,1,0>\r\n");
        assert!(r.board_sent().is_empty());
        r.board_says("<Hold:0|MPos:1,1,0>\r\n");
        assert_eq!(r.board_sent(), [RESET]);
    }

    #[test]
    fn old_answers_do_not_leak_to_the_new_owner() {
        let mut r = two();
        r.msg(1, ToGate::Data(b"$G\n$#\n".to_vec()));
        r.board_says("ok\r\n<Idle>\r\n");
        r.msg(2, ToGate::Take(Take::Ask));
        r.data(2);
        r.msg(2, ToGate::Data(b"$I\n".to_vec()));
        r.board_says("ok\r\nok\r\n");
        assert_eq!(r.data(2), "ok\r\n", "the first ok belonged to the old device's $# line");
    }

    #[test]
    fn losing_the_owner_stops_jogs_and_streamed_jobs() {
        let mut r = two();
        r.board_says("<Jog|MPos:1,1,0>\r\n");
        r.board_sent();
        r.g.disconnect(1, r.t);
        r.drain();
        assert_eq!(r.board_sent(), [JOG_CANCEL]);
        assert_eq!(r.last_role(2), Role::Free);

        let mut r = two();
        r.board_says("<Run|MPos:1,1,0|A:S>\r\n");
        r.board_sent();
        r.wait(SILENT_S + 0.5, &[2]); // number 1 fell silent, its connection did not close
        assert_eq!(r.board_sent(), [HOLD]);
        r.board_says("<Hold:0|MPos:1,1,0>\r\n");
        assert_eq!(r.board_sent(), [RESET]);
    }

    #[test]
    fn orphaned_sd_cut_finishes_the_part_then_waits_without_a_sensor() {
        let cut = |sensor: &str| {
            let mut r = two();
            r.board_says(sensor);
            r.board_says("<Run|A:S|SD:10,/A.NC>\r\n");
            r.g.disconnect(1, r.t);
            r.drain();
            r.board_sent();
            r.board_says("<Run|A:|SD:11,/A.NC>\r\n<Run|A:S|SD:12,/A.NC>\r\n"); // the part ended before the 30 s were up
            assert!(r.board_sent().is_empty());
            r.wait(ORPHAN_S + 1.0, &[2]);
            r.board_says("<Run|A:S|SD:20,/A.NC>\r\n");
            assert!(r.board_sent().is_empty(), "does not stop in the middle of a part");
            r.board_says("<Run|A:|SD:21,/A.NC>\r\n");
            r.board_sent()
        };
        assert_eq!(cut("[STS17:HEAD:0|SENSOR:0|NET:1]\r\n"), [HOLD]);
        assert!(cut("[STS17:HEAD:0|SENSOR:1|NET:1]\r\n").is_empty(), "with an area sensor it cuts to the end of the job");
    }

    #[test]
    fn an_upload_is_not_disturbed() {
        let mut r = two();
        r.msg(1, ToGate::Raw(true));
        r.wait(2.0, &[1, 2]);
        assert!(r.board.is_empty(), "no status query gets in during an upload");
        r.msg(2, ToGate::Take(Take::Stop));
        assert_eq!(r.got.last(), Some(&(2, FromGate::Refused(Refusal::Uploading))));
        r.board_says("\x06");
        assert_eq!(r.data(1), "\x06");
        r.msg(2, ToGate::Stop);
        assert_eq!(r.board_sent(), [RESET, RESET, RESET]);
    }

    #[test]
    fn takeover_during_a_pierce_dwell_still_stops_the_job() {
        // While waiting in a G4 grblHAL says "Idle"; the torch is burning and lines are queued
        let mut r = two();
        r.msg(1, ToGate::Data(b"M3\nG4 P0.5\nG1 X100 F1000\n".to_vec()));
        r.board_says("ok\r\n<Idle|MPos:0,0,0|A:S>\r\n<Idle|MPos:0,0,0>\r\n");
        r.board_sent();
        r.msg(2, ToGate::Take(Take::Ask));
        assert!(r.got.contains(&(2, FromGate::Refused(Refusal::Streaming))));
        r.msg(2, ToGate::Take(Take::Stop));
        assert_eq!(r.board_sent(), [HOLD]);
        r.board_says("<Idle|MPos:0,0,0>\r\n");
        assert_eq!(r.board_sent(), [], "this report may have been asked for before the hold command");
        r.board_says("<Hold:0|MPos:1,0,0>\r\n");
        assert_eq!(r.board_sent(), [RESET]);
    }

    #[test]
    fn orphaned_sd_cut_stops_after_the_part_even_with_pierce_dwells() {
        let mut r = two();
        r.board_says("<Run|MPos:0,0,0|SD:5,A.NC|A:S>\r\n");
        r.board_sent();
        r.g.disconnect(1, r.t);
        r.board_says("<Idle|MPos:0,0,0|SD:5,A.NC>\r\n<Run|MPos:1,0,0|SD:6,A.NC>\r\n");
        r.wait(ORPHAN_S + 1.0, &[2]);
        r.board_says("<Run|MPos:5,0,0|SD:7,A.NC>\r\n");
        assert_eq!(r.board_sent(), [], "does not stop in the middle of a part while the torch burns");
        r.board_says("<Run|MPos:9,0,0|SD:8,A.NC|A:>\r\n");
        assert_eq!(r.board_sent(), [HOLD]);
    }

    #[test]
    fn bootloader_command_never_goes_over_the_network() {
        let mut r = two();
        r.msg(1, ToGate::Data(b"$I\n$u".to_vec()));
        r.msg(1, ToGate::Data(b"f2\n$$\n".to_vec()));
        assert_eq!(r.board_sent(), b"$I\n\n$$\n");
        assert!(r.got.contains(&(1, FromGate::Refused(Refusal::UsbOnly))));
        // Everything that grblHAL would read as the same command
        for typed in ["$ UF2\n", "$dfu=1\n", "$UX\x08F2\n", "G4\r$UF2\n"] {
            r.msg(1, ToGate::Data(typed.as_bytes().to_vec()));
            let sent = String::from_utf8(r.board_sent()).unwrap().to_ascii_uppercase().replace(' ', "");
            assert!(!sent.contains(['\r', '\x08']) && !USB_ONLY.iter().any(|c| sent.contains(c)), "{typed:?}: {sent:?}");
        }
        r.got.clear();
        r.msg(2, ToGate::Data(b"$UF2\n$110=9000\n".to_vec())); // the watcher
        assert_eq!(r.board_sent(), b"");
    }

    #[test]
    fn a_device_without_the_key_is_turned_away() {
        let mut r = two();
        r.hello(3, "PC");
        r.msg(3, ToGate::Proof([0; 32]));
        assert_eq!(r.got.last(), Some(&(3, FromGate::Refused(Refusal::NotPaired))));
        assert_eq!(r.closed, [3]);
        r.g.connect(4, [4; 16], r.t);
        r.wait(LOGIN_S + 0.5, &[1, 2]);
        assert_eq!(r.closed, [3, 4], "a connection that does not log in does not hold a place");
    }

    #[test]
    fn pairing_needs_the_button_and_the_label_code() {
        let mut r = Rig::new();
        r.pair(20, &[7; 10]);
        assert_eq!(r.got.last(), Some(&(20, FromGate::Refused(Refusal::PairClosed))));
        r.g.open_pairing(r.t);
        r.pair(21, &[8; 10]);
        assert_eq!(r.got.last(), Some(&(21, FromGate::Refused(Refusal::WrongCode))));
        r.pair(22, &[7; 10]);
        assert_eq!(r.last_role(22), Role::Free);
        assert!(r.got.iter().any(|(i, m)| *i == 22 && matches!(m, FromGate::Devices(d) if d.last().is_some_and(|d| d.1 == "New phone"))));
        r.pair(23, &[7; 10]);
        assert_eq!(r.got.last(), Some(&(23, FromGate::Refused(Refusal::PairClosed))), "one press, one device");
        // The card restarts: the device now logs in with its own key, independent of the code
        let key = auth::derive(&[7; 10], "device", &[22; 16], &[42; 16]);
        let mut again = Gate::new(Secret::new([7; 10]), &r.saved.take().unwrap(), up());
        again.connect(1, [5; 16], 0.0);
        let mut wire = Vec::new();
        ToGate::Hello { proto: PROTO, device: [22; 8], nonce: [6; 16], name: "x".into() }.encode(None, &mut wire);
        ToGate::Proof(auth::derive(&key, "login", &[5; 16], &[6; 16])).encode(None, &mut wire);
        let mut s = Session::new(&key, &[5; 16], &[6; 16]);
        ToGate::Take(Take::IfFree).encode(Some(&mut s), &mut wire);
        again.from_client(1, &wire, 0.0);
        assert_eq!(again.owner(), Some("x"));
        let mut fake = Vec::new();
        ToGate::Data(b"M3\n".to_vec()).encode(None, &mut fake);
        again.take_out();
        again.from_client(1, &fake, 0.0);
        assert!(again.take_out().contains(&Out::Close(1)), "an unsigned command closes the connection");
    }

    #[test]
    fn too_many_wrong_codes_close_pairing() {
        let mut r = Rig::new();
        r.g.open_pairing(r.t);
        for i in 0..PAIR_TRIES {
            r.pair(30 + Id::from(i), &[1; 10]);
        }
        r.pair(40, &[7; 10]);
        assert_eq!(r.got.last(), Some(&(40, FromGate::Refused(Refusal::PairClosed))));
    }

    #[test]
    fn a_forgotten_device_is_cut_off() {
        let mut r = two();
        r.msg(2, ToGate::Forget([1; 8]));
        assert!(r.closed.is_empty(), "izleyen device silemez");
        r.msg(1, ToGate::Forget([2; 8]));
        assert_eq!(r.closed, [2]);
        r.join(2, "Atölye telefonu");
        assert_eq!(r.got.last(), Some(&(2, FromGate::Refused(Refusal::NotPaired))));
    }
}
