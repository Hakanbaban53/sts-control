//! Several devices on one network card: what a watcher sees must be what the machine does and what the device in control sees, whenever it
//! came and whatever happened to its connection. It can stop the machine and nothing else.

use std::io;
use std::sync::{Arc, Mutex};
use sts_core::controller::Transport;
use sts_core::demo::Demo;
use sts_core::desk::Desk;
use sts_core::grbl::State;
use sts_core::host::Host;
use sts_core::job::CutIndex;
use sts_core::remote::random;
use sts_core::rules::Act;
use sts_core::settings::Settings;
use sts_core::tcp::Tcp;
use sts_core::{Lang, P, Take};

/// 100 x 100 mm and a circle of 50 mm in it, pierced twice.
const PART: &str = "G21 G90\nG0 X0 Y0\nM3\nG4 P0.3\nG1 Y100 F3000\nX100\nY0\nX0\nM5\nG0 X75 Y50\nM3\nG4 P0.3\nG2 X75 Y50 I-25 J0\nM5\nM30\n";

/// The virtual machine, still within reach after the host took it.
#[derive(Clone)]
struct Machine(Arc<Mutex<Demo>>);

impl Machine {
    fn estop(&self, pressed: bool) {
        self.0.lock().unwrap().set_estop(pressed);
    }
}

impl Transport for Machine {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().write(data)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.lock().unwrap().read(buf)
    }
    fn tick(&mut self, now: f64) {
        self.0.lock().unwrap().tick(now);
    }
    fn name(&self) -> String {
        "test".into()
    }
}

/// Connects without a thread: the clock is not a real one and would run on while the thread waits for its turn.
fn open(set: Settings) -> Desk {
    let mut d = Desk::new(set);
    d.pending = None;
    d.dial = Some(|a| Ok(Box::new(Tcp::connect(a)?)));
    d
}

struct Shop {
    machine: Machine,
    host: Host,
    /// The first one controls the machine.
    desks: Vec<Desk>,
    /// Devices whose app does not run: a page behind another one, a phone in a pocket.
    asleep: Vec<usize>,
    now: f64,
}

impl Shop {
    fn new(names: &[&str]) -> Self {
        let machine = Machine(Arc::new(Mutex::new(Demo::new())));
        let host = Host::bind("127.0.0.1:0", Box::new(machine.clone()), None).unwrap();
        let mut s = Self { machine, host, desks: vec![], asleep: vec![], now: 0.0 };
        for n in names {
            s.join(n);
        }
        s
    }

    fn join(&mut self, name: &str) -> usize {
        let set = Settings { lang: Lang::En, wifi_addr: self.host.addr().unwrap().to_string(), device_id: random(), device_name: name.into(), auto_connect: false, ..Default::default() };
        let mut d = open(set);
        self.host.open_pairing(self.now);
        d.pair_code = self.host.secret().text();
        d.connect_net();
        self.desks.push(d);
        let i = self.desks.len() - 1;
        self.until("the device is in", |s| s.desks[i].status().is_some());
        i
    }

    /// A page that is loaded again: only the settings are left.
    fn reload(&mut self, i: usize) {
        let set = self.desks[i].set.clone();
        let mut d = open(set);
        d.connect_net();
        self.desks[i] = d;
        self.until("the page is back", |s| s.desks[i].status().is_some());
    }

    fn step(&mut self) {
        self.now += 0.02;
        for (i, d) in self.desks.iter_mut().enumerate() {
            if !self.asleep.contains(&i) {
                d.poll(self.now);
                d.tick();
            }
        }
        self.host.step(self.now).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1)); // the network is a real one, the clock is not
    }

    fn run(&mut self, secs: f64) {
        let end = self.now + secs;
        while self.now < end {
            self.step();
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..8000 {
            if done(self) {
                return;
            }
            self.step();
        }
        panic!("did not happen: {what}\n{}", self.desks.iter().map(|d| format!("{:?} {:?}\n", d.state(), d.msg)).collect::<String>());
    }

    /// The first device cuts [`PART`].
    fn cut(&mut self, sd: bool) {
        self.until("the card was looked up", |s| s.desks[0].sd_ready());
        let d = &mut self.desks[0];
        assert!(d.load("part.nc", PART.as_bytes()));
        d.use_sd = sd;
        d.start_job();
        assert!(d.running(), "{:?}", d.msg);
        self.until("the torch burns", |s| s.desks[0].torch());
    }

    fn finish(&mut self) {
        self.until("the cut ends", |s| !s.desks[0].running());
        self.run(1.0);
    }

    /// All devices show the same.
    fn same(&self, when: &str) {
        let show = |d: &Desk| {
            let (c, s) = (d.ctl.as_ref().expect(when), d.status().expect(when));
            let sd = c.sd_job.as_ref().map(|j| (j.done, j.stopped));
            (c.headline(), d.state(), d.torch_text(), c.alarm, d.estop(), s.feed_ov, sd)
        };
        let first = show(&self.desks[0]);
        for (i, d) in self.desks.iter().enumerate().skip(1) {
            assert_eq!(show(d), first, "{when}: device {i}");
            let away = d.tool_pos().unwrap().dist(self.desks[0].tool_pos().unwrap());
            assert!(away < if d.state() == Some(State::Run) { 10.0 } else { 0.01 }, "{when}: device {i} shows a place {away} mm off");
        }
    }

    /// The trail of a device is on the path of [`PART`] everywhere, and `part` of the path is on the trail.
    fn trail(&self, i: usize, part: f64, when: &str) {
        let p = sts_core::load("part.nc", PART.as_bytes());
        let ix = CutIndex::new(&p, false);
        let segs = self.desks[i].trail.segments();
        let dense: Vec<P> = segs.iter().flat_map(|s| s.windows(2)).flat_map(|w| (0..=20).map(move |k| w[0].lerp(w[1], f64::from(k) / 20.0))).collect();
        let far = dense.iter().map(|q| ix.nearest(*q).unwrap().1).fold(0.0, f64::max);
        assert!(far < 1.5, "{when}: device {i} shows a cut {far:.1} mm off the path: {segs:?}");
        let n = 500;
        let seen = (0..n).filter(|k| {
            let q = ix.point_at(ix.total() * f64::from(*k) / f64::from(n)).unwrap();
            dense.iter().any(|d| d.dist(q) < 3.0)
        });
        let seen = seen.count() as f64 / f64::from(n);
        assert!(seen > part, "{when}: device {i} shows {:.0}% of the cut: {segs:?}", seen * 100.0);
        let long: f64 = segs.iter().flat_map(|s| s.windows(2)).map(|w| w[0].dist(w[1])).sum();
        assert!(long < ix.total() * 1.03, "{when}: device {i} shows {long:.0} mm cut, the job has {:.0}", ix.total());
    }
}

#[test]
fn everybody_sees_the_same_cut() {
    for sd in [true, false] {
        let mut s = Shop::new(&["Phone", "PC", "Tablet"]);
        s.cut(sd);
        for _ in 0..20 {
            s.run(0.5);
            s.same("while it cuts");
        }
        s.finish();
        s.same("at the end");
        (1..3).for_each(|i| s.trail(i, 0.97, "watched from the start"));
        // The next cut starts on a clean sheet
        s.run(5.0);
        s.cut(sd);
        s.run(3.0);
        let (first, seen) = (s.desks[0].trail.segments().len(), s.desks[1].trail.segments().len());
        assert_eq!(first, seen, "sd {sd}: the last job is still there");
        s.finish();
        (1..3).for_each(|i| s.trail(i, 0.97, "the second cut"));
    }
}

/// Comes in the middle, loads the page again, loses the connection, stays behind another page.
#[test]
fn a_watcher_that_misses_a_part_shows_no_cut_that_was_not() {
    for sd in [true, false] {
        let mut s = Shop::new(&["Phone", "PC"]);
        s.cut(sd);
        s.run(2.0);
        let late = s.join("Tablet");
        s.run(0.5);
        s.same("a third one joined");
        s.run(1.0);
        s.trail(late, 0.05, "joined late");
        s.reload(1);
        s.run(0.5);
        s.same("the page was loaded again");
        s.run(2.0);
        s.desks[1].disconnect();
        s.run(1.5);
        s.desks[1].connect_net();
        s.until("back", |s| s.desks[1].status().is_some());
        s.finish();
        s.same("all three at the end");
        // After it was disconnected by hand the card may be cutting another job: the sheet starts clean
        s.trail(1, if sd { 0.3 } else { 0.4 }, "loaded again and dropped off");
        s.trail(late, 0.7, "joined late");
    }
    let mut s = Shop::new(&["Phone", "PC"]);
    s.cut(true);
    s.run(1.0);
    s.asleep = vec![1];
    s.run(5.0);
    s.asleep.clear();
    s.run(0.5);
    s.same("the page came to the front");
    s.finish();
    s.trail(1, 0.97, "stayed behind another page: everything that came meanwhile is drawn");
}

/// The first report of a new connection shows that it is another job, but mostly not yet the place on the sheet.
#[test]
fn a_job_begun_while_a_watcher_was_away_starts_on_a_clean_sheet() {
    for late in 0..3 {
        let mut s = Shop::new(&["Phone", "PC"]);
        s.cut(true);
        s.run(1.0);
        s.desks[1].disconnect();
        s.finish();
        s.cut(true);
        s.run(f64::from(late) * 0.15);
        s.desks[1].connect_net();
        s.until("back", |s| s.desks[1].status().is_some());
        s.run(0.5);
        assert_eq!(s.desks[1].trail.segments().len(), 1, "{late}: the last job is still there");
    }
}

/// The device in control sleeps or drops off: the network card asks the machine itself, often enough for the ones that watch.
#[test]
fn the_cut_is_followed_without_the_device_in_control() {
    let mut s = Shop::new(&["Phone", "PC"]);
    s.cut(true);
    s.asleep = vec![0];
    s.run(5.0);
    assert!(s.desks[1].other_device().is_none() && s.desks[1].watching(), "nobody controls it now");
    s.until("the cut ends", |s| !s.desks[1].running());
    s.trail(1, 0.97, "the phone slept");
    s.asleep.clear();
    s.until("the phone is back", |s| s.desks[0].link_lost().is_none() && s.desks[0].status().is_some());
    s.run(5.0);
    s.same("the phone is back");
}

#[test]
fn a_watcher_only_stops() {
    for sd in [true, false] {
        let mut s = Shop::new(&["Phone", "PC", "Tablet"]);
        s.cut(sd);
        s.run(1.0);
        let acts = [Act::Move, Act::Jog, Act::Steer, Act::BoardSettings, Act::Console, Act::Firmware, Act::ReleaseControl, Act::Devices, Act::Wifi, Act::Package];
        assert!(acts.iter().all(|a| !s.desks[1].can(*a)));
        // Past the screen, straight at the controller
        let c = s.desks[1].ctl.as_mut().unwrap();
        c.hold();
        c.feed_override(1);
        c.send("G0 X50");
        c.unlock();
        let phone = s.desks[0].set.device_id;
        s.desks[1].ctl.as_mut().unwrap().forget_device(phone);
        s.run(1.0);
        assert!(s.desks[0].cutting() && s.desks[0].torch() && s.host.paired().len() == 3, "nothing of it may arrive");
        assert_eq!(s.desks[1].status().unwrap().feed_ov, Some(100));

        // Pausing, the speed and going on show everywhere
        let c = s.desks[0].ctl.as_mut().unwrap();
        c.hold();
        c.feed_override(-1);
        s.run(1.0);
        assert!(matches!(s.desks[1].state(), Some(State::Hold(_))) && !s.desks[1].torch());
        s.same("paused");
        s.desks[0].ctl.as_mut().unwrap().resume();
        s.run(1.0);
        assert!(s.desks[1].torch() && s.desks[1].status().unwrap().feed_ov == Some(90));
        s.same("goes on");

        s.desks[1].stop();
        s.run(1.0);
        assert!(!s.desks[0].running() && !s.desks[0].torch(), "STOP works from a watcher");
        s.same("stopped by a watcher");
        s.desks[0].ctl.as_mut().unwrap().unlock();
        s.run(1.0);
        assert_eq!(s.desks[2].state(), Some(State::Idle));
        s.same("unlocked");
    }
}

#[test]
fn control_goes_round_during_a_cut() {
    let mut s = Shop::new(&["Phone", "PC", "Tablet"]);
    s.cut(true);
    s.run(1.0);
    s.desks[1].take_control(Take::Ask);
    s.run(1.0);
    assert!(s.desks[0].watching() && !s.desks[1].watching() && s.desks[0].other_device() == Some("PC") && s.desks[2].other_device() == Some("PC"));
    assert!(s.desks.iter().all(|d| d.cutting()));
    s.same("the PC took it");
    s.desks[0].take_control(Take::Ask);
    s.run(1.0);
    s.same("the phone took it back");
    s.finish();
    s.same("finished");
    (1..3).for_each(|i| s.trail(i, 0.97, "control went round"));
    // Given back, and taken by whoever wants it
    s.desks[0].ctl.as_mut().unwrap().release_control();
    s.run(1.0);
    assert!(s.desks.iter().all(|d| d.watching() && d.other_device().is_none()));
    s.desks[2].take_control(Take::Ask);
    s.run(1.0);
    assert!(!s.desks[2].watching() && s.desks[2].can(Act::Move));
}

#[test]
fn alarms_and_a_bad_line_show_everywhere() {
    let mut s = Shop::new(&["Phone", "PC"]);
    s.cut(true);
    s.run(1.0);
    s.machine.estop(true);
    s.run(1.0);
    assert!(s.desks[1].estop() && !s.desks[1].torch());
    s.same("emergency stop");
    let late = s.join("Tablet");
    s.run(0.5);
    assert_eq!(s.desks[late].ctl.as_ref().unwrap().headline().0, "EMERGENCY STOP");
    s.machine.estop(false);
    s.run(0.5);
    s.desks[0].ctl.as_mut().unwrap().unlock();
    s.run(1.0);
    assert!(s.desks.iter().all(|d| d.state() == Some(State::Idle) && d.ctl.as_ref().unwrap().alarm.is_none()));

    // The board refuses a line in the middle of the file: that is not "done"
    s.machine.0.lock().unwrap().files.insert("/BAD.NC".into(), format!("G21 G90\n{}G2 X90 Y0 I1 J0\nG1 X50\nM30\n", "G1 X10 F3000\nG1 X0\n".repeat(20)).into_bytes());
    s.desks[0].ctl.as_mut().unwrap().sd_run("/BAD.NC").unwrap();
    s.run(20.0);
    assert!(s.desks[0].ctl.as_ref().unwrap().sd_job.as_ref().is_some_and(|j| j.stopped), "the device in control knows");
    assert!(s.desks[1].ctl.as_ref().unwrap().sd_job.as_ref().is_some_and(|j| j.stopped), "and so does the one that watches");
}

/// While a file goes to the card the machine answers nobody else.
#[test]
fn an_upload_does_not_look_like_a_dead_machine() {
    let mut s = Shop::new(&["Phone", "PC"]);
    s.until("the card was looked up", |s| s.desks[0].sd_ready());
    let long: String = (0..60_000).map(|i| format!("G1 X{} F3000\n", i % 90)).collect();
    s.desks[0].ctl.as_mut().unwrap().sd_upload("LONG.NC", long.as_bytes(), false).unwrap();
    let from = s.now;
    while s.desks[0].ctl.as_ref().unwrap().uploading() {
        s.run(0.5);
        assert_eq!(s.desks[1].ctl.as_ref().unwrap().headline().0, "Ready", "after {:.0} s", s.now - from);
        let late = (s.now - from > 6.0 && s.desks.len() == 2).then(|| s.join("Tablet"));
        assert!(late.is_none_or(|i| s.desks[i].status().is_some()));
    }
    assert!(s.now - from > 10.0, "too short to say anything: {:.1} s", s.now - from);
}

/// The network card knows the machine well enough to tell a newcomer everything at once: not every report says where the job zero is.
#[test]
fn a_newcomer_sees_the_right_place_at_once() {
    let mut s = Shop::new(&["Phone"]);
    let c = s.desks[0].ctl.as_mut().unwrap();
    c.send("G0 X30 Y40");
    s.run(3.0);
    s.desks[0].zero_here();
    s.run(3.0);
    let i = s.join("PC");
    s.run(0.3);
    assert!(s.desks[i].tool_pos().unwrap().dist(P::default()) < 0.01, "{:?}", s.desks[i].tool_pos());
    s.same("just joined");
}

/// Reports come late and in heaps: slow Wi-Fi, or a browser that lets a page work once a second.
#[test]
fn a_slow_connection_loses_nothing() {
    let mut s = Shop::new(&["Phone", "PC", "Tablet"]);
    s.cut(true);
    for i in 0.. {
        // The phone in control is slow as well, but never silent long enough to be given up
        s.asleep = vec![0, 1, 2];
        s.run(if i % 3 == 0 { 2.0 } else { 0.9 });
        s.asleep.clear();
        s.run(0.1);
        s.same("in steps");
        if !s.desks[0].running() {
            break;
        }
    }
    assert!(!s.desks[0].watching());
    (0..3).for_each(|i| s.trail(i, 0.97, "slow"));
}

/// The device in control drops off or loses control while it sends the lines itself: the machine stops, and the others see it stand.
#[test]
fn a_job_sent_line_by_line_ends_with_its_device() {
    for how in ["dropped", "taken"] {
        let mut s = Shop::new(&["Phone", "PC", "Tablet"]);
        s.cut(false);
        s.run(2.0);
        if how == "dropped" {
            s.desks[0].disconnect();
            s.desks.remove(0);
        } else {
            s.desks[1].take_control(Take::Ask);
            s.run(0.5);
            assert!(s.desks[1].take_ask && s.desks[0].cutting(), "it asks first");
            s.desks[1].take_control(Take::Stop);
        }
        s.run(5.0);
        assert!(s.desks.iter().all(|d| d.state() == Some(State::Idle) && !d.torch() && !d.running()), "{how}");
        s.same(how);
        let i = s.desks.len() - 1;
        s.trail(i, 0.1, how);
    }
}

/// The device in control opens another file, moves the job zero and jogs.
#[test]
fn what_the_other_device_does_shows_without_touching_the_plan_here() {
    let mut s = Shop::new(&["Phone", "PC"]);
    assert!(s.desks[1].load("mine.nc", b"G21 G90\nM3\nG1 X20 F1000\nM5\n"));
    s.cut(true);
    s.finish();
    assert_eq!(s.desks[1].program.as_ref().unwrap().name, "mine.nc", "the file on this device stays");
    let burnt = s.desks[1].trail.segments()[0][0];
    s.desks[0].ctl.as_mut().unwrap().send("G0 X20 Y10");
    s.run(3.0);
    s.desks[0].zero_here();
    s.run(3.0);
    s.same("job zero moved");
    let now = s.desks[1].trail.segments()[0][0];
    assert!(now.dist(burnt - P::new(20.0, 10.0)) < 0.01, "what was cut stays where it is on the sheet: {burnt:?} {now:?}");
    s.desks[0].ctl.as_mut().unwrap().send("$J=G91 X200 F1000");
    s.run(1.0);
    assert_eq!(s.desks[1].state(), Some(State::Jog));
    s.desks[1].stop();
    s.run(0.5);
    s.same("a watcher stopped the jog");
    assert!(s.desks[0].load("other.nc", b"G21 G90\nM3\nG1 X30 F1000\nM5\n"));
    s.run(1.0);
    s.same("another file");
}
