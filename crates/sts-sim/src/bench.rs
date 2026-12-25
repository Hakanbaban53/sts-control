//! Virtual bench: firmware (or a machine recording) + physics + "USB cable" + fault buttons.
//! The window and the headless mode use the same thing: [`Bench::step`] is called often.

use crate::motor::{Incoming, Motor, read_from};
use crate::spec::Spec;
use crate::world::{Sample, Severity, World};
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Instant;
use sts_core::Card;
use sts_core::host::{Cable, Host};
use sts_core::record::Recording;
use sts_core::t;
use sts_core::tcp::Tcp;

pub struct Options {
    pub firmware: PathBuf,
    /// Address the app connects to; `sts_core::tcp::BENCH`.
    pub address: String,
    /// 1 = real time, 0 = as fast as possible.
    pub speed: f32,
    /// Whether an SD card is in.
    pub sd: bool,
    /// Network card fitted: apps can also connect at this address (Connect > Network). Its rules are in `sts_core::host`.
    pub net: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self { firmware: crate::motor::find_firmware(), address: sts_core::tcp::BENCH.into(), speed: 1.0, sd: true, net: None }
    }
}

struct Playback {
    recording: Recording,
    us: u64,
    /// Position at the start of the recording: steps are counted from here.
    first: [f64; 3],
    event: usize,
    last: Instant,
}

enum Source {
    Off,
    Firmware(Box<Motor>),
    Recorded(Box<Playback>),
}

pub struct Bench {
    pub d: World,
    s: Options,
    source: Source,
    usb: TcpListener,
    /// What the firmware is told: the computer holds the USB port open.
    usb_plugged: bool,
    client: Option<TcpStream>,
    net: Option<Host>,
    net_pressed: Instant,
    estop: bool,
    cable: bool,
    /// The board's memory and SD card; deleted when the program closes, kept when the power is cut.
    scratch: PathBuf,
}

impl Bench {
    pub fn new(t: Spec, s: Options) -> Result<Self, String> {
        let usb = TcpListener::bind(&s.address).map_err(|e| format!("{} could not be opened, another virtual bench may be running: {e}", s.address))?;
        usb.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = usb.local_addr().map_err(|e| e.to_string())?.port();
        let scratch = std::env::temp_dir().join(format!("sts-bench-{}-{port}", std::process::id()));
        std::fs::create_dir_all(scratch.join("sd")).map_err(|e| format!("{}: {e}", scratch.display()))?;
        let mut z = Self { d: World::new(t), s, source: Source::Off, usb, usb_plugged: false, client: None, net: None, net_pressed: Instant::now(), estop: false, cable: true, scratch };
        z.power(true)?;
        Ok(z)
    }

    pub fn address(&self) -> SocketAddr {
        self.usb.local_addr().expect("listening address")
    }

    // ---- Faults and trials ----

    pub fn has_power(&self) -> bool {
        matches!(self.source, Source::Firmware(_))
    }
    /// Cuts or restores the power: the board restarts, the head stays where it is.
    pub fn power(&mut self, on: bool) -> Result<(), String> {
        self.source = Source::Off;
        self.client = None;
        self.net = None;
        self.d.disconnected();
        if !on {
            self.d.event(Severity::Warning, t!("Power cut"));
            return Ok(());
        }
        if let (Some(address), Some(line)) = (self.s.net.clone(), self.start_pico()?) {
            self.net = Some(Host::bind(&address, line, Some(self.scratch.join("net-card.bin"))).map_err(|e| format!("{address}: {e}"))?);
        }
        Ok(())
    }

    /// Starts the main Pico; returns the line to the network card if one is fitted.
    fn start_pico(&mut self) -> Result<Option<Box<Cable>>, String> {
        self.usb_plugged = false;
        let sd = self.scratch.join("sd");
        let mut m = Motor::start_process(&self.s.firmware, &self.scratch.join("nvram"), self.s.sd.then_some(&*sd), self.estop, self.s.net.is_some())?;
        m.speed(self.s.speed);
        let line = m.net.take().map(|h| Tcp::from_stream(h, "main Pico")).transpose().map_err(|e| e.to_string())?;
        self.source = Source::Firmware(Box::new(m));
        self.d.event(Severity::Info, t!("The board started"));
        Ok(line.map(|h| Box::new(Cable::new(Box::new(h)))))
    }

    /// The network card pulled the reset line of the main Pico.
    fn reset_pico(&mut self) -> Result<(), String> {
        self.d.event(Severity::Warning, t!("The network card restarted the main Pico"));
        self.source = Source::Off;
        self.client = None;
        self.d.disconnected();
        if let (Some(line), Some(h)) = (self.start_pico()?, &mut self.net) {
            h.plug(line);
        }
        Ok(())
    }

    /// Process of the running firmware (for the freeze test).
    pub fn firmware_pid(&self) -> Option<u32> {
        if let Source::Firmware(m) = &self.source { Some(m.pid()) } else { None }
    }

    /// Restarts with a new firmware file.
    pub fn firmware(&mut self, path: PathBuf) -> Result<(), String> {
        self.s.firmware = path;
        self.power(true)
    }

    /// Switches to another model: sheet and board start from scratch.
    pub fn machine(&mut self, t: Spec) -> Result<(), String> {
        self.d = World::new(t);
        self.d.estop = self.estop;
        self.power(true)
    }

    pub fn estop_pressed(&self) -> bool {
        self.estop
    }
    pub fn estop(&mut self, pressed: bool) {
        (self.estop, self.d.estop) = (pressed, pressed);
        if let Source::Firmware(m) = &mut self.source {
            m.pin("estop", pressed);
        }
        self.d.event(Severity::Warning, if pressed { t!("The emergency stop was pressed") } else { t!("The emergency stop was released") });
    }

    pub fn cable_plugged(&self) -> bool {
        self.cable
    }
    pub fn cable(&mut self, plugged: bool) {
        self.cable = plugged;
        if !plugged {
            self.client = None;
        }
        self.d.event(Severity::Warning, if plugged { t!("The USB cable was plugged in") } else { t!("The USB cable was pulled out") });
    }

    pub fn break_arc(&mut self) {
        self.d.arc_faulty = true;
    }

    /// One gantry motor loses `mm` worth of steps.
    pub fn jam(&mut self, mm: f64) {
        self.d.skip_steps += (mm * self.d.t.motor.x_steps_mm).round() as i64;
        self.d.event(Severity::Warning, t!("One gantry motor is slipping by {} mm", mm));
    }

    pub fn person(&mut self, in_area: bool) {
        self.d.person = in_area;
        // The firmware has no area sensor yet (STS17_SENSOR 0): that the machine does not react shows here
        let label = if in_area { t!("Someone entered the area and the machine does not know (no area sensor fitted)") } else { t!("The area is clear again") };
        self.d.event(Severity::Warning, label);
    }

    pub fn speed(&self) -> f32 {
        self.s.speed
    }
    pub fn set_speed(&mut self, factor: f32) {
        self.s.speed = factor;
        if let Source::Firmware(m) = &mut self.source {
            m.speed(factor);
        }
    }

    pub fn app_connected(&self) -> bool {
        self.client.is_some()
    }

    /// The fitted network card.
    pub fn net(&mut self) -> Option<&mut Host> {
        self.net.as_mut()
    }
    /// The code on the label of the fitted network card, and whether pairing is open.
    pub fn net_code(&self) -> Option<(String, bool)> {
        let h = self.net.as_ref()?;
        Some((h.secret().text(), h.pairing_left(self.net_pressed.elapsed().as_secs_f64()).is_some()))
    }
    /// Removes the network card (as if it froze: its wire goes silent).
    pub fn set_net_cable(&mut self) {
        self.net = None;
        self.d.event(Severity::Warning, t!("The network card went silent"));
    }
    /// Pairing button of the network card.
    pub fn pair(&mut self) {
        let current = self.net_pressed.elapsed().as_secs_f64();
        if let Some(h) = &mut self.net {
            h.open_pairing(current);
        }
    }

    // ---- Machine recording ----

    /// Plays the recording of a real machine: the firmware is shut down and a new sheet is placed.
    pub fn play(&mut self, recording: Recording) {
        self.source = Source::Off;
        self.client = None;
        self.d.disconnected();
        self.d.new_sheet(self.d.t.sheet);
        let first = recording.at(0).pos;
        self.d.move_to(first[0], first[1]);
        self.d.event(Severity::Info, t!("Playing a machine recording"));
        self.source = Source::Recorded(Box::new(Playback { recording, us: 0, first, event: 0, last: Instant::now() }));
    }

    /// Where the recording is: (now, end) in ms.
    pub fn playback(&self) -> Option<(u64, u64)> {
        match &self.source {
            Source::Recorded(o) => Some((o.us / 1000, o.recording.end_ms())),
            _ => None,
        }
    }

    // ---- Loop ----

    /// Handles everything that is waiting. `false`: there was nothing to do, the caller may sleep a little.
    pub fn step(&mut self) -> bool {
        self.accept_usb();
        if let Some(Err(e)) = self.net.as_mut().map(|h| h.step(self.net_pressed.elapsed().as_secs_f64())) {
            self.d.event(Severity::Error, t!("The network card stopped: {}", e));
            self.net = None;
        }
        if self.net.as_mut().is_some_and(|h| h.take_resets().contains(&Card::Main))
            && let Err(e) = self.reset_pico()
        {
            self.d.event(Severity::Error, e);
        }
        let busy = match &mut self.source {
            Source::Off => Ok(false),
            Source::Recorded(o) => Ok(o.advance(&mut self.d, self.s.speed)),
            Source::Firmware(m) => {
                let d = &mut self.d;
                let arrived = m.read_from(|g| match g {
                    Incoming::Sample(o) => d.sample(o),
                    Incoming::HeadCard(s) => d.head_line(s),
                });
                if let (Ok(true), Some(k)) = (&arrived, &mut d.head) {
                    m.head(k);
                }
                let r = arrived.and_then(|a| Ok(a | relay(m, &mut self.client)?));
                if self.s.net.is_some() && self.usb_plugged != self.client.is_some() {
                    self.usb_plugged = self.client.is_some();
                    m.pin("usb", self.usb_plugged);
                }
                r
            }
        };
        busy.unwrap_or_else(|_| {
            self.source = Source::Off;
            self.client = None;
            self.d.disconnected();
            self.d.event(Severity::Error, t!("The firmware closed by itself"));
            false
        })
    }

    fn accept_usb(&mut self) {
        while let Ok((s, _)) = self.usb.accept() {
            // There is one cable: when it is unplugged or the board is off the connection closes at once, and a new one replaces the old
            if self.cable && self.has_power() && s.set_nonblocking(true).is_ok() {
                let _ = s.set_nodelay(true);
                self.client = Some(s);
            }
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.source = Source::Off;
        let _ = std::fs::remove_dir_all(&self.scratch);
    }
}

/// Bytes between the app and the board. An error only when the firmware has closed.
fn relay(m: &mut Motor, client: &mut Option<TcpStream>) -> std::io::Result<bool> {
    let mut b = [0u8; 4096];
    let n = read_from(&mut m.serial, &mut b)?;
    let mut var = n > 0;
    if let Some(s) = client {
        let sent_steps = write_fully(s, &b[..n]).and_then(|()| read_from(s, &mut b));
        match sent_steps {
            Ok(k) => {
                write_fully(&mut m.serial, &b[..k])?;
                var |= k > 0;
            }
            Err(_) => *client = None,
        }
    }
    Ok(var)
}

fn write_fully(s: &mut TcpStream, mut v: &[u8]) -> std::io::Result<()> {
    let last = Instant::now() + std::time::Duration::from_secs(1);
    while !v.is_empty() {
        match s.write(v) {
            Ok(n) => v = &v[n..],
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < last => std::thread::yield_now(),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

impl Playback {
    fn advance(&mut self, d: &mut World, speed: f32) -> bool {
        let elapsed_s = self.last.elapsed().as_micros() as u64;
        self.last = Instant::now();
        let last_us = self.recording.end_ms() * 1000;
        let target = if speed <= 0.0 { self.us + 200_000 } else { self.us + (elapsed_s as f64 * speed as f64) as u64 }.min(last_us);
        let m = d.t.motor;
        let var = self.us < last_us;
        while self.us < target {
            self.us = (self.us + 1000).min(target);
            while let Some((_, label)) = self.recording.events.get(self.event).filter(|e| e.0 * 1000 <= self.us) {
                d.event(Severity::Info, t!("Machine: {}", label));
                self.event += 1;
            }
            let f = self.recording.at(self.us / 1000);
            let step = |i: usize, k: f64| ((f.pos[i] - self.first[i]) * k).round() as i64;
            let x = step(0, m.x_steps_mm);
            d.sample(Sample { us: self.us, x, x2: x, y: step(1, m.y_steps_mm), z: step(2, m.z_steps_mm), torch: f.torch });
        }
        var
    }
}
