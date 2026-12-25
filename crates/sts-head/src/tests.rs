extern crate std;
use super::*;
use crate::link::{Line, Msg, Reader};
use crate::update::{PAGE, SECTOR, Slots, Updater};
use num_traits::ToPrimitive;
use std::vec::Vec;

/// Mechanics of the head: the sheet is `SHEET` mm down, the torch height follows from the steps.
struct Rig {
    h: Head,
    i: Inputs,
    o: Outputs,
    /// From the top (mm).
    z: f32,
    order: Order,
    arc: bool,
    linked: bool,
    has_sheet: bool,
    torch_seen: bool,
    top_stuck: bool,
}

const SHEET: f32 = -60.0;

impl Rig {
    fn new() -> Self {
        let mut r =
            Self { h: Head::default(), i: Inputs::default(), o: Outputs::default(), z: -30.0, order: Order::default(), arc: true, linked: true, has_sheet: true, torch_seen: false, top_stuck: false };
        r.run(20.0, |r| r.h.state() == State::Idle);
        r
    }
    /// Runs for at most `s` seconds; stops when the condition holds and returns the time spent.
    fn run(&mut self, s: f32, until: impl Fn(&Self) -> bool) -> f32 {
        let n = (s * 1e6 / TICK_US as f32).to_u32().unwrap();
        for k in 0..n {
            if until(self) {
                return k as f32 * TICK_US as f32 / 1e6;
            }
            if self.linked && k % ms(link::LINE_MS) == 0 {
                self.h.order(self.order);
            }
            self.i.top = self.z >= 0.0 || self.top_stuck;
            self.i.sheet = self.has_sheet && self.z <= SHEET;
            self.i.arc_ok = self.arc && self.o.torch && self.z - SHEET < 6.0;
            self.o = self.h.tick(&self.i);
            self.z += self.o.step as f32 / self.order.steps_mm;
            self.torch_seen |= self.o.torch;
            assert!(self.z > SHEET - 0.1 || !self.has_sheet, "the torch dug into the sheet: {}", self.z);
        }
        s
    }
    fn height(&self) -> f32 {
        self.z - SHEET
    }
    fn near(&self, h: f32) -> bool {
        (self.height() - h).abs() < 0.05
    }
    fn cut(&mut self) {
        self.i.cut = true;
        self.run(20.0, |r| r.o.ready || !r.o.healthy);
    }
}

#[test]
fn one_cut_from_start_to_end() {
    let mut r = Rig::new();
    assert!(r.z >= 0.0 && r.o.healthy && !r.torch_seen);
    r.i.cut = true;
    r.run(20.0, |r| r.o.torch);
    assert!(r.near(3.8), "the torch fires at the pierce height: {}", r.height());
    r.run(1.0, |r| r.o.ready);
    r.run(0.5, |_| false);
    assert!(r.o.ready && r.near(3.8), "waits at the pierce height until the main board moves");
    r.order.moving = true;
    let t = r.run(1.0, |r| r.near(1.5));
    assert!(t < 0.25, "goes down to the cutting height quickly: {t}");
    r.run(1.0, |_| false);
    assert!(r.near(1.5) && r.o.torch);
    r.i.cut = false;
    r.order.moving = false;
    r.run(0.01, |_| false);
    assert!(!r.o.torch && !r.o.ready);
    r.run(3.0, |_| false);
    assert!(r.near(15.0), "waits 15 mm above the sheet: {}", r.height());
    // On the second cut it goes down fast to the surface
    r.i.cut = true;
    let t = r.run(20.0, |r| r.o.ready);
    assert!(t < 2.5 && r.near(3.8), "{t}");
}

#[test]
fn every_failure_puts_the_torch_out() {
    let fails = |set: fn(&mut Rig), want: Fault| {
        let mut r = Rig::new();
        r.cut();
        assert!(r.o.torch && r.o.ready);
        set(&mut r);
        r.run(1.0, |r| !r.o.healthy);
        assert_eq!(r.h.fault(), want);
        assert_eq!(r.h.report().fault, want as u8);
        assert!(!r.o.torch && !r.o.ready, "{want:?}");
        r.run(5.0, |_| false);
        assert!(!r.o.healthy && !r.o.torch, "the fault does not clear before CUT drops: {want:?}");
        r
    };
    let mut r = fails(|r| r.arc = false, Fault::ArcLost);
    assert!(r.z >= -0.01, "goes up");
    (r.arc, r.i.cut) = (true, false);
    r.run(0.1, |_| false);
    assert!(r.o.healthy && r.h.report().fault == Fault::ArcLost as u8, "the fault clears, its reason can still be read");
    r.cut();
    assert!(r.o.ready && r.h.report().fault == 0, "can cut again once CUT drops");
    fails(|r| r.i.crash = true, Fault::Crash);
    fails(|r| r.linked = false, Fault::NoLink);

    let mut r = fails(|r| r.i.estop = true, Fault::Estop);
    let z = r.z;
    (r.i.estop, r.i.cut) = (false, false);
    r.run(0.01, |_| false);
    assert!((r.z - z).abs() < 0.2 && r.h.state() == State::Homing, "the upper limit is searched again after an emergency stop");
}

#[test]
fn never_fires_without_sheet_or_arc() {
    let mut r = Rig::new();
    r.has_sheet = false;
    r.cut();
    assert_eq!((r.h.fault(), r.torch_seen), (Fault::NoSheet, false));
    let mut r = Rig::new();
    r.top_stuck = true;
    r.cut();
    assert_eq!((r.h.fault(), r.torch_seen), (Fault::NoTop, false), "the wire of the upper limit is broken");
    let mut r = Rig::new();
    r.arc = false;
    r.cut();
    assert_eq!((r.h.fault(), r.o.torch), (Fault::NoArc, false));
    // If no "arc OK" input is fitted it waits and takes the arc as transferred
    let mut r = Rig::new();
    (r.arc, r.order.arc_input) = (false, false);
    r.cut();
    assert!(r.o.ready && r.o.torch);
    // A short flicker is not a fault
    let mut r = Rig::new();
    r.cut();
    r.arc = false;
    r.run(0.05, |_| false);
    r.arc = true;
    r.run(1.0, |_| false);
    assert!(r.o.ready);
}

#[test]
fn does_not_move_before_hearing_the_main_card() {
    let mut h = Head::default();
    let i = Inputs { cut: true, ..Default::default() };
    assert!((0..ms(2000)).all(|_| h.tick(&i) == Outputs { healthy: true, ..Default::default() }));
}

#[test]
fn lines_survive_noise() {
    let o = Order { moving: true, pierce: 4.25, cut: 1.5, travel: 20.0, steps_mm: 1066.667, speed: 1800.0, arc_input: false };
    let mut rd = Reader::default();
    let mut feed = |b: &[u8]| b.iter().filter_map(|&b| if let Some(Msg::Order(o)) = rd.get(b) { Some(o) } else { None }).collect::<Vec<_>>();
    let l = Line::from(&o);
    let got = feed(l.bytes());
    assert!(got.len() == 1 && got[0].pierce == 4.25 && (got[0].steps_mm - 1066.667).abs() < 0.01 && got[0].moving);
    let mut bad = l.bytes().to_vec();
    bad[8] ^= 1;
    assert!(feed(&bad).is_empty(), "a damaged line is not taken");
    assert!(feed(&[b'x'; 500]).is_empty() && feed(b"\n").is_empty());
    assert_eq!(feed(l.bytes()).len(), 1);
    assert!(Line::report(&Report { state: 6, fault: 0, height: Some(1.5) }, "0.1.0").bytes().starts_with(b"K 6 0 1500 0.1.0*"));
    assert!(Line::report(&Report { state: 7, fault: 2, height: None }, "0.1.0").bytes().starts_with(b"K 7 2 - 0.1.0*"));
    // The C code on the main board (sts17_head.c) sends exactly this with the default settings
    assert_eq!(Line::from(&Order::default()).bytes(), b"H 0 3800 1500 15000 400000 2500 1*51\n");
}

/// Counterpart of the two-slot memory; `flip`: writes this byte wrongly.
#[derive(Default)]
struct Flash {
    mem: std::vec::Vec<u8>,
    flip: Option<usize>,
    started: Option<std::string::String>,
    kept: bool,
    restarted: bool,
}

impl Slots for Flash {
    fn size(&self) -> u32 {
        u32::try_from(self.mem.len()).unwrap()
    }
    fn write(&mut self, at: u32, page: &[u8; PAGE]) {
        let at = at as usize;
        if u32::try_from(at).unwrap().is_multiple_of(SECTOR) {
            self.mem[at..at + SECTOR as usize].fill(0xFF);
        }
        self.mem[at..at + PAGE].copy_from_slice(page);
        if let Some(b) = self.flip.filter(|f| (at..at + PAGE).contains(f)) {
            self.mem[b] ^= 1;
        }
    }
    fn read(&self, at: u32, page: &mut [u8; PAGE]) {
        page.copy_from_slice(&self.mem[at as usize..at as usize + PAGE]);
    }
    fn start(&mut self, version: &str) {
        self.started = Some(version.into());
    }
    fn keep(&mut self) -> bool {
        self.kept = true;
        true
    }
    fn restart(&mut self) {
        self.restarted = true;
    }
}

/// Sends a command as a line; returns the byte count of the answer and its reason.
fn ask(u: &mut Updater, f: &mut Flash, c: &str) -> (u32, std::string::String) {
    let l = u.command(c, false, f);
    let l = core::str::from_utf8(l.bytes()).unwrap();
    let (got, why) = l[3..].split_once('*').unwrap().0.split_once(' ').unwrap();
    assert_eq!(&l[..3], &std::format!("G {}", &c[..1]));
    (u32::from_str_radix(got, 16).unwrap(), why.into())
}

fn hex(b: &[u8]) -> std::string::String {
    b.iter().map(|b| std::format!("{b:02x}")).collect()
}

/// Sends the software piece by piece, each piece twice: a line whose answer is lost comes again. Returns the answer to `E`.
fn send(u: &mut Updater, f: &mut Flash, image: &[u8]) -> std::string::String {
    use sha2::Digest;
    let begin = std::format!("B{:08x}{}0.2.0", image.len(), hex(&sha2::Sha256::digest(image)));
    assert_eq!(ask(u, f, &begin).1, "-");
    for (i, c) in image.chunks(112).enumerate() {
        let line = std::format!("D{:08x}{}", i * 112, hex(c));
        assert!(line.len() + 6 <= 240, "the line should fit");
        for _ in 0..2 {
            assert_eq!(ask(u, f, &line), (u32::try_from(i * 112 + c.len()).unwrap(), "-".into()));
        }
    }
    ask(u, f, "E").1
}

#[test]
fn update_is_written_checked_tried_and_kept() {
    let image: std::vec::Vec<u8> = (0..9001u32).map(|i| (i * 7 % 251) as u8).collect();
    let (mut u, mut f) = (Updater::new(false), Flash { mem: std::vec![0; 16384], ..Default::default() });
    assert_eq!(ask(&mut u, &mut f, "R").1, "PACKAGE", "not tried before it is written");
    assert_eq!(send(&mut u, &mut f, &image), "-");
    assert_eq!(f.mem[..9001], image);
    assert_eq!(ask(&mut u, &mut f, "D00003000ff").1, "ORDER");
    assert_eq!(ask(&mut u, &mut f, "R").1, "-");
    assert_eq!(f.started.as_deref(), Some("0.2.0"));

    // The new version started: it stays if confirmed, and the old one comes back if not
    let mut u = Updater::new(true);
    assert_eq!(ask(&mut u, &mut f, "O").1, "-");
    (0..ms(20_000)).for_each(|_| u.tick(&mut f));
    assert!(f.kept && !f.restarted);
    let mut u = Updater::new(true);
    (0..ms(15_900)).for_each(|_| u.tick(&mut f));
    assert!(!f.restarted);
    (0..ms(200)).for_each(|_| u.tick(&mut f));
    assert!(f.restarted);
}

#[test]
fn bad_update_is_refused() {
    let image = [5; 700];
    let (mut u, mut f) = (Updater::new(false), Flash { mem: std::vec![0; 8192], flip: Some(300), ..Default::default() });
    assert_eq!(send(&mut u, &mut f, &image), "DIGEST", "the memory wrote wrongly");
    assert_eq!(ask(&mut u, &mut f, "R").1, "PACKAGE");
    for (c, why) in [("B00003000", "COMMAND"), ("Dzz", "COMMAND"), ("X", "COMMAND"), ("D000002bc00", "ORDER")] {
        assert_eq!(ask(&mut u, &mut f, c).1, why, "{c}");
    }
    let big = std::format!("B{:08x}{}1", 8193, "00".repeat(32));
    assert_eq!(ask(&mut u, &mut f, &big).1, "SLOT");
    assert_eq!(core::str::from_utf8(u.command("E", true, &mut f).bytes()).unwrap().split(['*', ' ']).nth(2), Some("BUSY"));
}
