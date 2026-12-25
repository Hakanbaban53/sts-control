//! The log file as a whole: what a day at the machine leaves in it, and what must never get into it.
//! One test, because a process has one log.

use sts_core::demo::Demo;
use sts_core::desk::Desk;
use sts_core::host::Host;
use sts_core::remote::random;
use sts_core::settings::Settings;
use sts_core::{Lang, applog};

const PIN: &str = "73918264";
const WRONG_PIN: &str = "55501937";
const WIFI: &str = "workshop-wifi-password";

struct Rig {
    desk: Desk,
    host: Host,
    now: f64,
}

impl Rig {
    fn run(&mut self, secs: f64) {
        let end = self.now + secs;
        while self.now < end {
            self.now += 0.02;
            self.desk.poll(self.now);
            self.desk.tick();
            self.host.step(self.now).unwrap();
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    /// The address is looked up in a thread, so the answer takes real time.
    fn connect(&mut self) {
        self.desk.connect_net();
        for _ in 0..500 {
            if self.desk.status().is_some() {
                break;
            }
            self.run(0.02);
        }
        self.run(3.0);
        assert!(self.desk.status().is_some() && !self.desk.watching(), "{:?}", self.desk.msg);
    }
}

#[test]
fn the_log_tells_the_story_but_no_secret() {
    let dir = std::env::temp_dir().join(format!("sts-applog-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    sts_core::DATA_DIR.set(dir.clone()).unwrap();
    applog::start("test");

    let host = Host::bind("127.0.0.1:0", Box::new(Demo::new()), None).unwrap();
    let addr = host.addr().unwrap().to_string();
    let code = host.secret().clone();
    let set = Settings { lang: Lang::En, wifi_addr: addr, device_id: random(), auto_connect: false, ..Default::default() };
    let mut r = Rig { desk: Desk::new(set), host, now: 0.0 };

    // A new device pairs with the code of the label, later it enters with its key
    r.host.open_pairing(r.now);
    r.desk.pair_code = code.text();
    r.connect();
    let machines = r.desk.set.me().machines;
    assert_eq!(machines.len(), 1, "the device is paired");
    r.desk.disconnect();
    r.connect();

    assert!(r.desk.set_pin(PIN) && r.desk.unlock(PIN) && !r.desk.unlock(WRONG_PIN));
    r.desk.ctl.as_mut().unwrap().set_wifi("Workshop".into(), WIFI.into());
    r.run(0.5);

    assert!(r.desk.load("part.nc", b"G21 G90\nG0 X10 Y10\nM3\nG1 X60 Y10 F3000\nX60 Y40\nM5\nM30\n"));
    r.desk.use_sd = false;
    r.desk.start_job();
    r.run(0.5);
    r.desk.ctl.as_mut().unwrap().hold();
    r.run(1.0);
    r.desk.stop();
    r.run(1.0);
    let crash = std::thread::Builder::new().name("driver".into()).spawn(|| panic!("the picture broke")).unwrap();
    assert!(crash.join().is_err());
    applog::close();

    let log = applog::text();
    for part in [
        "started: Steel's Plazma ST-S",
        std::env::consts::ARCH,
        "file part.nc: 54 bytes",
        "cut: part.nc",
        "line by line",
        "pierce_s: 0.5",
        "> M3",
        "< $110=",
        "torch on",
        "took 10 of 10 lines",
        "> 0x21 hold",
        "STOP",
        "Wrong PIN",
        "CRASH in thread driver",
        "the picture broke",
        "applog.rs",
        "closed",
    ] {
        assert!(log.contains(part), "{part} is missing:\n{log}");
    }
    assert!(!log.contains("> 0x3F") && !log.lines().any(|l| l.ends_with(" ok")), "status requests and answers would drown the rest");

    // Text, hexadecimal, and what `{:?}` makes of the bytes
    let mut secrets: Vec<String> = [PIN, WRONG_PIN, WIFI, &code.text(), &code.text().replace('-', "")].map(String::from).into();
    for bytes in [code.bytes(), &machines[0].key[..], &r.desk.set.pin[..]] {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        secrets.extend([hex.clone(), hex.to_uppercase(), format!("{bytes:?}").trim_matches(['[', ']']).into()]);
    }
    for s in secrets {
        assert!(s.len() >= 8 && !log.contains(&s), "{s} is in the log");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
