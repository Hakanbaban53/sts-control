//! What is typed while `sts net-card` runs: the paired devices are listed and removed.

use sts_core::host::Host;
use sts_core::{DeviceId, Paired, t};

#[derive(Default)]
pub struct Devices {
    /// The devices in the last list. A number means the device it stood beside there, whoever has paired or gone since.
    listed: Vec<DeviceId>,
    /// Removing this one stops the machine: it was asked for once.
    asked: Option<DeviceId>,
}

impl Devices {
    pub fn command(&mut self, line: &str, host: &mut Host) -> String {
        let asked = self.asked.take();
        let mut words = line.split_whitespace();
        match (words.next(), words.next().map(str::parse::<usize>), words.next()) {
            (Some("list"), None, _) => self.list(&host.paired()),
            (Some("remove"), Some(Ok(n)), None) => self.remove(n, asked, host),
            _ => t!("Commands: Enter opens pairing, list shows the paired devices, remove 2 removes the second one, Ctrl+C quits.").into(),
        }
    }

    fn list(&mut self, devices: &[Paired]) -> String {
        self.listed = devices.iter().map(|d| d.id).collect();
        if devices.is_empty() {
            return t!("No paired devices.").into();
        }
        let row = |(n, d): (usize, &Paired)| {
            let state = match (d.owner, d.connected) {
                (true, _) => t!("connected, in control"),
                (_, true) => t!("connected"),
                _ => t!("not connected"),
            };
            format!("{n:>3}  {}  ({state})", shown(&d.name))
        };
        (1..).zip(devices).map(row).collect::<Vec<_>>().join("\n")
    }

    fn remove(&mut self, n: usize, asked: Option<DeviceId>, host: &mut Host) -> String {
        let devices = host.paired();
        if self.listed.is_empty() {
            // There is no list the number could be from
            return format!("{}\n{}", self.list(&devices), t!("Nothing was removed. Pick the number from this list."));
        }
        let Some(id) = n.checked_sub(1).and_then(|i| self.listed.get(i)).copied() else {
            return t!("There is no number {} in the last list. Type list to see it again.", n);
        };
        let Some(d) = devices.iter().find(|d| d.id == id) else {
            return t!("Number {} was already removed. Type list for the devices there are now.", n);
        };
        let name = shown(&d.name);
        if host.at_work(id) && asked != Some(id) {
            self.asked = Some(id);
            return t!("{} is moving the machine or uploading to it. Removing it stops that, with the torch off. To go ahead type remove {} again.", name, n);
        }
        host.forget(id);
        t!("Removed: {}. It cannot connect without pairing again.", name)
    }
}

/// The device chose its name itself: nothing in it may steer the terminal.
fn shown(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sts_core::Controller;
    use sts_core::demo::Demo;
    use sts_core::remote::{Me, Remote, random};

    struct Rig {
        host: Host,
        now: f64,
    }

    impl Rig {
        fn join(&mut self, name: &str) -> Controller {
            self.host.open_pairing(self.now);
            let me = Me { id: random(), name: name.into(), machines: vec![] };
            let mut c = Controller::new(Box::new(Remote::connect(&self.host.addr().unwrap().to_string(), me, Some(self.host.secret().clone())).unwrap()));
            self.run(0.5, &mut [&mut c]);
            c
        }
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

    fn rig() -> Rig {
        Rig { host: Host::bind("127.0.0.1:0", Box::new(Demo::new()), None).unwrap(), now: 0.0 }
    }

    #[test]
    fn a_number_stays_with_the_device_it_was_listed_for() {
        let (mut r, mut d) = (rig(), Devices::default());
        assert_eq!(d.command("list", &mut r.host), "No paired devices.");
        let mut pc = r.join("PC\u{1b}[2J");
        let mut phone = r.join("Phone");
        r.run(0.5, &mut [&mut pc, &mut phone]);
        // Nothing is removed by a number nobody has seen
        assert!(d.command("remove 1", &mut r.host).ends_with("Pick the number from this list."));
        assert_eq!(r.host.paired().len(), 2);
        assert_eq!(d.command("list", &mut r.host), "  1  PC[2J  (connected, in control)\n  2  Phone  (connected)");
        assert!(d.command("remove 1", &mut r.host).starts_with("Removed: PC"));
        // The phone is the first one now, but 2 is still the phone; another one that came since is not hit
        let mut tablet = r.join("Tablet");
        assert!(d.command("remove 1", &mut r.host).starts_with("Number 1 was already removed"));
        assert!(d.command("remove 3", &mut r.host).starts_with("There is no number 3"));
        assert!(d.command("remove 2", &mut r.host).starts_with("Removed: Phone"));
        r.run(0.5, &mut [&mut phone, &mut tablet]);
        assert!(phone.link_error.is_some() && tablet.link_error.is_none(), "it is cut off at once");
        assert_eq!(d.command(" list ", &mut r.host), "  1  Tablet  (connected, in control)");
        for wrong in ["remove", "remove two", "remove 0x1", "remove 1 2", "list 1", "devices", "remove -1"] {
            assert!(d.command(wrong, &mut r.host).starts_with("Commands: "), "{wrong}");
        }
        assert!(d.command("remove 0", &mut r.host).starts_with("There is no number 0"));
        assert_eq!(r.host.paired().len(), 1);
    }

    #[test]
    fn a_device_that_is_cutting_is_removed_when_asked_twice() {
        let (mut r, mut d) = (rig(), Devices::default());
        let mut pc = r.join("PC");
        r.run(1.0, &mut [&mut pc]);
        d.command("list", &mut r.host);
        pc.start_job("line", vec!["G21 G90".into(), "M3".into(), "G1 X200 F1000".into(), "M5".into()], 0.0).unwrap();
        r.run(1.5, &mut [&mut pc]);
        assert!(d.command("remove 1", &mut r.host).starts_with("PC is moving the machine"));
        d.command("list", &mut r.host); // something else in between takes it back
        assert!(d.command("remove 1", &mut r.host).starts_with("PC is moving the machine"));
        assert_eq!(r.host.paired().len(), 1);
        assert!(d.command("remove 1", &mut r.host).starts_with("Removed: PC"));
        r.run(0.5, &mut [&mut pc]);
        assert!(pc.link_error.is_some() && r.host.who() == (None, 0));
    }
}
