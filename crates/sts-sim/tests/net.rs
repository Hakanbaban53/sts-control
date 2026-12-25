//! Network card, end to end: app → rules of the network card (`sts_core::host`, the same `sts-gate` as on the card) → two phone
//! → the real firmware (`sts17_net.c`). Skipped if the native firmware has not been built.

use std::io::Write;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use sts_core::P;
use sts_core::controller::{Controller, UploadStage};
use sts_core::desk::Desk;
use sts_core::grbl::State;
use sts_core::remote::{Me, Remote, random};
use sts_core::settings::Settings;
use sts_core::tcp::Tcp;
use sts_gate::Role;
use sts_sim::bench::{Bench, Options};
use sts_sim::motor::find_firmware;
use sts_sim::spec::Spec;

static TURN: Mutex<()> = Mutex::new(());

struct Trial {
    t: Bench,
    t0: Instant,
    /// Longest expected time (s).
    timeout_s: u64,
    _turn: MutexGuard<'static, ()>,
}

impl Trial {
    fn new() -> Option<Self> {
        Self::fitted(true)
    }

    fn fitted(net: bool) -> Option<Self> {
        let order = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let firmware = find_firmware();
        if !firmware.exists() {
            eprintln!("skipped: {} is missing", firmware.display());
            return None;
        }
        let s = Options { firmware, address: "127.0.0.1:0".into(), speed: 1.0, sd: true, net: net.then(|| "127.0.0.1:0".into()) };
        Some(Self { t: Bench::new(Spec::cldmstr1(), s).unwrap(), t0: Instant::now(), timeout_s: 12, _turn: order })
    }

    /// Pairs and connects over the network.
    fn over_net(&mut self, name: &str) -> Controller {
        self.t.pair();
        let h = self.t.net().unwrap();
        let (address, code) = (h.addr().unwrap().to_string(), h.secret().clone());
        Controller::new(Box::new(Remote::connect(&address, Me { id: random(), name: name.into(), machines: vec![] }, Some(code)).unwrap()))
    }

    fn wait(&mut self, what: &str, cs: &mut [&mut Controller], until: impl Fn(&[&mut Controller], &Bench) -> bool) {
        let last = Instant::now() + Duration::from_secs(self.timeout_s);
        while !until(cs, &self.t) {
            assert!(Instant::now() < last, "{what}: {:?}", cs.iter().map(|c| (c.state().cloned(), c.role().cloned(), c.link_error.clone(), c.sd_error.clone())).collect::<Vec<_>>());
            let busy = self.t.step();
            let current = self.t0.elapsed().as_secs_f64();
            cs.iter_mut().for_each(|c| {
                c.poll(current);
                c.sd_probe();
            });
            if !busy {
                std::thread::sleep(Duration::from_micros(300));
            }
        }
    }
}

fn ready(c: &Controller) -> bool {
    c.in_control() && c.settings.len() > 20 && c.settled() && c.state() == Some(&State::Idle)
}

#[test]
fn driven_over_the_network_until_usb_takes_over() {
    let Some(mut d) = Trial::new() else { return };
    let mut phone = d.over_net("Phone");
    d.wait("connected over the network", &mut [&mut phone], |c, _| ready(c[0]));
    assert!(phone.parts.is_some() && phone.board.is_some());
    assert_eq!(phone.firmware_label().as_deref(), Some("grblHAL 1.1f"));
    phone.jog(20.0, 0.0, 3000.0);
    d.wait("moved", &mut [&mut phone], |c, t| t.d.x > 19.9 && c[0].state() == Some(&State::Idle));

    // A computer is plugged in while the machine moves: the job is not interrupted, and control goes to the computer once the machine stops
    phone.jog(-15.0, 0.0, 1500.0);
    let mut pc = Controller::new(Box::new(Tcp::connect(&d.t.address().to_string()).unwrap()));
    d.wait("USB is in control", &mut [&mut phone, &mut pc], |c, t| ready(c[1]) && matches!(c[0].role(), Some(Role::Other { name, .. }) if name == "USB") && (t.d.x - 5.0).abs() < 0.1);
    assert!(!phone.send("G0 X100"));
    pc.jog(10.0, 0.0, 3000.0);
    d.wait("the computer moved it and the phone saw it", &mut [&mut phone, &mut pc], |c, _| c[0].status.as_ref().is_some_and(|s| (s.mpos[0] - 15.0).abs() < 0.1));
    // The phone can stop it while watching too
    pc.jog(200.0, 0.0, 1500.0);
    d.wait("moving", &mut [&mut phone, &mut pc], |_, t| t.d.x > 20.0);
    phone.stop();
    d.wait("stopped", &mut [&mut phone, &mut pc], |c, _| c[0].state() != Some(&State::Jog));
    assert!(d.t.d.x < 150.0);

    drop(pc);
    d.wait("control went back to the network", &mut [&mut phone], |c, _| c[0].role() == Some(&Role::Free));
}

/// With the process suspended the firmware is as good as frozen: the line is open but silent.
#[cfg(unix)]
#[test]
fn a_frozen_pico_restarts_and_stop_does_not_wait() {
    let Some(mut d) = Trial::new() else { return };
    let mut phone = d.over_net("Phone");
    d.wait("connected", &mut [&mut phone], |c, _| ready(c[0]));
    let orbit = |d: &Trial| assert!(std::process::Command::new("kill").args(["-STOP", &d.t.firmware_pid().unwrap().to_string()]).status().unwrap().success());

    // Like a cut: it freezes with the torch burning. Pressing STOP makes the network card pull the reset line, and the torch goes off
    phone.send("M3");
    let burning = |c: &Controller| c.status.as_ref().is_some_and(|s| s.torch);
    d.wait("the torch fired", &mut [&mut phone], |c, t| t.d.torch && burning(c[0]));
    orbit(&d);
    d.wait("no answer", &mut [&mut phone], |c, _| c[0].silent_for() > 2.5);
    phone.stop();
    d.wait("stopped", &mut [&mut phone], |c, t| !t.d.torch && !burning(c[0]) && ready(c[0]) && c[0].was_frozen);

    // Freezes while idle: the network card restarts it by itself and the connection is not lost
    phone.was_frozen = false;
    let old = d.t.firmware_pid();
    orbit(&d);
    d.timeout_s = 20;
    d.wait("restarted by itself", &mut [&mut phone], |c, t| t.firmware_pid() != old && ready(c[0]) && c[0].was_frozen);
}

#[test]
fn a_file_written_to_the_card_over_the_network_is_in_the_list() {
    let Some(mut d) = Trial::new() else { return };
    let mut phone = d.over_net("Phone");
    d.wait("connected", &mut [&mut phone], |c, _| ready(c[0]) && c[0].sd_ready());
    phone.sd_upload("PLATE.NC", b"G21 G90\nG0 X10\n", false).unwrap();
    d.wait("listed", &mut [&mut phone], |c, _| !c[0].uploading() && !c[0].sd_busy() && c[0].sd_files.as_ref().is_some_and(|f| f.iter().any(|f| f.name() == "PLATE.NC")));
}

/// The receiver of grblHAL does not know a packet it already has.
#[test]
fn a_packet_that_reaches_the_card_twice_does_not_move_the_machine() {
    let Some(mut d) = Trial::new() else { return };
    let mut pc = Controller::new(Box::new(Tcp::connect(&d.t.address().to_string()).unwrap()));
    d.wait("connected", &mut [&mut pc], |c, _| ready(c[0]));
    drop(pc);
    let mut usb = std::net::TcpStream::connect(d.t.address()).unwrap();
    let packets = sts_core::ymodem::packets("A.NC", "G1 X9 F900\n".repeat(350).as_bytes());
    assert_eq!(packets.last().unwrap()[1], 4, "the number that is also the end of a file");
    for p in packets.iter().chain(packets.last()) {
        usb.write_all(p).unwrap();
        let sent = Instant::now();
        d.wait("taken", &mut [], |_, _| sent.elapsed() > Duration::from_millis(300));
    }
    assert_eq!(d.t.d.x, 0.0);
}

#[test]
fn a_slow_card_gets_the_whole_file_and_half_a_file_does_not_lock_the_board() {
    let Some(mut d) = Trial::fitted(false) else { return };
    let connect = |d: &Trial| Controller::new(Box::new(Tcp::connect(&d.t.address().to_string()).unwrap()));
    let file = "G1 X9 F900\n".repeat(900);
    let mut pc = connect(&d);
    d.wait("connected", &mut [&mut pc], |c, _| ready(c[0]) && c[0].sd_ready());
    d.t.set_speed(0.2);
    d.timeout_s = 40; // a few seconds here, more than twice that on a small CI machine
    pc.sd_upload("A.NC", file.as_bytes(), false).unwrap();
    d.wait("written", &mut [&mut pc], |c, _| c[0].upload.as_ref().is_some_and(|u| u.stage == UploadStage::Done));
    d.t.set_speed(1.0);

    // The app is closed halfway and opened again at once
    d.wait("ready again", &mut [&mut pc], |c, _| ready(c[0]) && !c[0].sd_busy());
    pc.sd_upload("B.NC", file.as_bytes(), false).unwrap();
    d.wait("halfway", &mut [&mut pc], |c, _| c[0].upload.as_ref().is_some_and(|u| u.progress() > 0.3));
    drop(pc);
    let mut pc = connect(&d);
    d.wait("answers", &mut [&mut pc], |c, _| ready(c[0]));
}

fn frame() -> Vec<String> {
    "G21 G90|G0 X10 Y10|M3|G4 P0.5|G1 X60 Y10 F1500|G1 X60 Y60|G1 X10 Y60|G1 X10 Y10|M5|G0 X100 Y10|M3|G4 P0.5|G1 X150 F1500|M5|G0 X160|M3|G4 P0.5|G1 X200 F1500|M5|M30"
        .split('|')
        .map(String::from)
        .collect()
}

#[test]
fn when_the_net_card_goes_silent_the_sd_job_pauses_after_the_part_and_jogging_stops() {
    let Some(mut d) = Trial::new() else { return };
    let mut phone = d.over_net("Phone");
    d.wait("connected", &mut [&mut phone], |c, _| ready(c[0]));
    phone.jog(60.0, 60.0, 6000.0);
    d.wait("over the sheet", &mut [&mut phone], |c, t| t.d.x > 59.9 && c[0].state() == Some(&State::Idle));
    phone.zero_xy();
    d.wait("SD card", &mut [&mut phone], |c, _| ready(c[0]) && c[0].sd_ready());
    // A long job: the same square many times
    let lines: Vec<String> = frame().iter().take(19).cycle().take(19 * 12).cloned().chain(["M30".into()]).collect();
    phone.cut("square", lines, 0.0, true).unwrap();
    d.wait("cutting from the card", &mut [&mut phone], |_, t| t.d.torch && t.d.totals.cut_mm > 5.0);
    drop(phone);
    d.t.set_net_cable();
    d.t.set_speed(0.0);
    let start = d.t.d.us;
    d.wait("stopped at the end of the part", &mut [], |_, t| t.d.us - start > 45_000_000 && !t.d.torch);
    let (us, mm) = (d.t.d.us, d.t.d.totals.cut_mm);
    d.wait("stayed on hold", &mut [], |_, t| t.d.us - us > 20_000_000);
    assert_eq!(d.t.d.totals.cut_mm, mm, "after 30 s it should stop at the end of the first part");
    assert!(mm > 400.0, "it should keep cutting for 30 s: {mm}");

    d.t.set_speed(1.0);
    d.t.power(true).unwrap();
    let mut phone = d.over_net("Phone");
    d.wait("reconnected", &mut [&mut phone], |c, _| ready(c[0]));
    let x = d.t.d.x;
    phone.jog(300.0, 0.0, 3000.0);
    d.wait("moving", &mut [&mut phone], |_, t| t.d.x > x + 10.0);
    d.t.set_net_cable();
    let us = d.t.d.us;
    d.wait("stopped", &mut [], |_, t| t.d.us - us > 4_000_000);
    assert!(d.t.d.x < x + 120.0, "jogging should stop when the network card goes silent: {}", d.t.d.x - x);
}

/// A phone behind another app: the network card still hears it, so the app itself has to stop what needs somebody looking.
#[test]
fn a_phone_that_shows_another_app_stops_the_machine_but_keeps_control() {
    let Some(mut d) = Trial::new() else { return };
    sts_core::DATA_DIR.get_or_init(|| std::env::temp_dir().join(format!("sts-net-{}", std::process::id())));
    let mut desk = Desk::new(Settings::default());
    desk.connect(Box::new(Tcp::connect(&d.t.address().to_string()).unwrap()));
    // `seen`: on the screen, `tick` runs too
    let go = |d: &mut Trial, desk: &mut Desk, what: &str, seen: bool, until: &dyn Fn(&Desk, &Bench) -> bool| {
        let last = Instant::now() + Duration::from_secs(d.timeout_s);
        while !until(desk, &d.t) {
            assert!(Instant::now() < last, "{what}: {:?} {:?}", desk.state(), d.t.d.x);
            if !d.t.step() {
                std::thread::sleep(Duration::from_micros(300));
            }
            let now = d.t0.elapsed().as_secs_f64();
            if seen {
                desk.poll(now);
                desk.tick();
            } else if now - desk.now >= 0.25 {
                desk.poll_away(now);
            }
        }
    };
    let ready = |k: &Desk, _: &Bench| ready(k.ctl.as_ref().unwrap());
    go(&mut d, &mut desk, "connected", true, &ready);

    // One long step, and the way to a place in the drawing
    desk.ctl.as_mut().unwrap().jog(400.0, 0.0, 3000.0);
    go(&mut d, &mut desk, "moving", true, &|_, t| t.d.x > 10.0);
    desk.leave();
    go(&mut d, &mut desk, "the step ended", false, &|k, _| k.state() == Some(State::Idle));
    assert!(d.t.d.x < 100.0, "{}", d.t.d.x);
    go(&mut d, &mut desk, "back", true, &ready);
    desk.go_to(P::new(450.0, 0.0));
    let from = d.t.d.x;
    go(&mut d, &mut desk, "on its way", true, &|_, t| t.d.x > from + 10.0);
    desk.leave();
    go(&mut d, &mut desk, "paused", false, &|k, _| k.state() == Some(State::Hold(0)));
    assert!(d.t.d.x < 400.0, "{}", d.t.d.x);
    go(&mut d, &mut desk, "back", true, &|k, _| k.msg.as_ref().is_some_and(|m| m.text.contains("background")));
    desk.ctl.as_mut().unwrap().resume();
    go(&mut d, &mut desk, "arrived", true, &|k, t| t.d.x > 449.9 && k.state() == Some(State::Idle));

    // A cut sent line by line
    desk.use_sd = false;
    desk.load("part.nc", b"G0 X400 Y10\nM3\nG1 X100 F1500\nM5\n");
    go(&mut d, &mut desk, "ready to cut", true, &ready);
    desk.start_job();
    go(&mut d, &mut desk, "cutting", true, &|_, t| t.d.torch && t.d.x < 390.0);
    desk.leave();
    go(&mut d, &mut desk, "paused, torch out", false, &|k, t| !t.d.torch && k.state() == Some(State::Hold(0)));
    let (x, until) = (d.t.d.x, desk.now + 6.0);
    go(&mut d, &mut desk, "it stays so", false, &|k, _| k.now > until);
    assert!(d.t.d.x == x && !d.t.d.torch && desk.streaming());
    d.timeout_s = 40;
    go(&mut d, &mut desk, "back", true, &|k, _| k.msg.is_some());
    desk.ctl.as_mut().unwrap().resume();
    go(&mut d, &mut desk, "finished", true, &|k, _| !k.running());
    assert!(desk.pending.is_none() && d.t.d.x < 100.1, "{}", d.t.d.x);
}
