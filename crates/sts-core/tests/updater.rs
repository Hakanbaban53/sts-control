//! New versions of the app, from the list of releases to the program in its place, against a small server on this computer.
#![cfg(unix)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sts_core::desk::Desk;
use sts_core::rules::{Act, Lock};
use sts_core::updater::{Fault, How, Source, Step};
use sts_package::app::{File, LIST, Release, sign};
use sts_package::sha256;
use sts_package::sign::{SigningKey, new_key};

/// A web server that can behave badly.
#[derive(Default)]
struct Web {
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// Hangs up after this many bytes, as often as there are entries.
    cuts: Mutex<Vec<usize>>,
    /// Does not know how to begin in the middle.
    whole: bool,
    ranges: AtomicUsize,
    asked: AtomicUsize,
}

fn serve(web: Web) -> (Arc<Web>, String) {
    let web = Arc::new(web);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let w = web.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let w = w.clone();
            std::thread::spawn(move || answer(&w, s));
        }
    });
    (web, base)
}

fn answer(w: &Web, mut s: std::net::TcpStream) {
    let head: Vec<String> = BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
    let Some(path) = head.first().and_then(|l| l.split(' ').nth(1)) else { return };
    w.asked.fetch_add(1, SeqCst);
    let Some(body) = w.files.lock().unwrap().get(path).cloned() else {
        let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let from = head.iter().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=")?.trim_end_matches('-').parse::<usize>().ok()).filter(|_| !w.whole);
    let part = &body[from.unwrap_or(0)..];
    let status = if from.is_some() { "206 Partial Content" } else { "200 OK" };
    w.ranges.fetch_add(usize::from(from.is_some()), SeqCst);
    let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", part.len());
    let cut = if path.ends_with(".AppImage") { w.cuts.lock().unwrap().pop() } else { None };
    let _ = s.write_all(&part[..cut.unwrap_or(part.len()).min(part.len())]);
}

struct World {
    web: Arc<Web>,
    base: String,
    key: SigningKey,
    dir: PathBuf,
    app: PathBuf,
}

/// A program that says `version` when it is asked, padded to be worth downloading.
fn program(version: &str) -> Vec<u8> {
    let mut p = format!("#!/bin/sh\n[ \"$1\" = --self-check ] && echo {version}\nexit 0\n").into_bytes();
    p.resize(300_000, b'#');
    p
}

impl World {
    fn new(name: &str, web: Web) -> Self {
        let dir = std::env::temp_dir().join(format!("sts-updater-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("Plazma.AppImage");
        std::fs::write(&app, program("0.1.0")).unwrap();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (web, base) = serve(web);
        Self { web, base, key: new_key(), dir, app }
    }

    /// Puts releases on the server: version, marked as a trial, what the program says its version is.
    fn publish(&self, releases: &[(&str, bool, &str)]) {
        let mut all = Vec::new();
        for (version, trial, says) in releases {
            let (name, body) = (format!("app-{version}.AppImage"), program(says));
            let file = File { kind: How::AppImage(PathBuf::new()).key(), name: name.clone(), len: body.len() as u64, sha256: sha256(&body) };
            let list = sign(&Release { version: (*version).into(), files: vec![file] }, &self.key).unwrap();
            let asset = |n: &str| format!(r#"{{"name":"{n}","browser_download_url":"{}/{version}/{n}"}}"#, self.base);
            all.push(format!(
                r###"{{"tag_name":"v{version}","draft":false,"prerelease":{trial},"html_url":"page","body":"## New\r\n- **things** and `more`","assets":[{},{}]}}"###,
                asset(&name),
                asset(LIST)
            ));
            self.put(&format!("/{version}/{name}"), body);
            self.put(&format!("/{version}/{LIST}"), list.into_bytes());
        }
        self.put("/releases", format!("[{}]", all.join(",")).into_bytes());
    }

    fn put(&self, path: &str, body: Vec<u8>) {
        self.web.files.lock().unwrap().insert(path.into(), body);
    }

    fn source(&self, version: &str) -> Source {
        Source { url: format!("{}/releases", self.base), keys: vec![self.key.verifying_key()], version: version.parse().unwrap() }
    }

    fn desk(&self, version: &str) -> Desk {
        let mut d = Desk::default();
        d.set.look_for_versions = false; // these tests press the button
        d.updater.start(Some(self.source(version)), self.dir.join("update"), Some(How::AppImage(self.app.clone())));
        d
    }

    fn installed(&self) -> Vec<u8> {
        std::fs::read(&self.app).unwrap()
    }
}

/// Lets the work in the background end.
fn wait(d: &mut Desk) {
    let until = Instant::now() + Duration::from_secs(20);
    while d.updater.busy() {
        assert!(Instant::now() < until, "still {:?}", d.updater.step);
        d.poll(1.0);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn look(d: &mut Desk) {
    d.updater.look(d.set.trial_versions, true);
    wait(d);
}

fn version(d: &Desk) -> Option<String> {
    d.updater.newer.as_ref().map(|n| n.version.to_string())
}

#[test]
fn a_new_version_is_found_downloaded_and_put_in_place() {
    let w = World::new("whole", Web::default());
    w.publish(&[("0.1.0", false, "0.1.0"), ("0.10.0", false, "0.10.0"), ("0.9.0", false, "0.9.0")]);
    let mut d = w.desk("0.1.0");
    look(&mut d);
    assert_eq!(version(&d).as_deref(), Some("0.10.0"), "the newest, not the first or the last");
    assert_eq!(d.updater.newer.as_ref().unwrap().notes, "New\n- things and more");
    assert!(d.msg.as_ref().unwrap().text.contains("0.10.0"));
    d.install_version();
    assert_eq!(d.updater.step, Step::Rest, "nothing to install before it is downloaded");

    d.updater.load();
    wait(&mut d);
    assert_eq!((d.updater.step, w.installed()), (Step::Ready, program("0.1.0")), "a download changes nothing");
    d.install_version();
    assert_eq!(d.lock(Act::Move), Some(Lock::NoLink));
    assert!(d.facts().updating, "from here on no cut can be started");
    wait(&mut d);
    assert!(d.leaving() && d.facts().updating);
    assert_eq!(w.installed(), program("0.10.0"));
    assert_eq!(w.app.metadata().unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 2, "nothing is left next to the app but the folder of the downloads");

    // The new version says so once and clears up
    let mut new = w.desk("0.10.0");
    new.poll(1.0);
    assert!(new.msg.take().unwrap().text.contains("0.10.0"));
    assert!(!w.dir.join("update").exists());
    let mut again = w.desk("0.10.0");
    again.poll(1.0);
    assert!(again.msg.is_none());
    look(&mut again);
    assert!(version(&again).is_none() && again.updater.looked.is_some());
}

#[test]
fn an_older_or_unfinished_version_is_never_offered() {
    let w = World::new("old", Web::default());
    w.publish(&[("0.2.0", false, "0.2.0"), ("0.3.0-beta.1", true, "0.3.0-beta.1"), ("0.3.0-beta.2", false, "x")]);
    let offered = |ours: &str, trial: bool| {
        let mut d = w.desk(ours);
        d.set.trial_versions = trial;
        look(&mut d);
        version(&d)
    };
    assert_eq!(offered("0.1.0", false).as_deref(), Some("0.2.0"));
    assert_eq!(offered("0.1.0", true).as_deref(), Some("0.3.0-beta.2"));
    assert_eq!(offered("0.2.0", false), None);
    assert_eq!(offered("0.3.0-beta.1", false), None, "leaving the trial versions does not go back");
    assert_eq!(offered("0.3.0", true), None);
    // A draft, a release without our list, tags of something else
    let r = |rest: &str| w.put("/releases", format!(r#"[{{"tag_name":"v9.0.0",{rest}}},{{"tag_name":"firmware-9","assets":[]}},{{}}]"#).into_bytes());
    r(&format!(r#""draft":true,"assets":[{{"name":"{LIST}","browser_download_url":"x"}}]"#));
    assert_eq!(offered("0.1.0", true), None);
    r(r#""assets":[]"#);
    assert_eq!(offered("0.1.0", true), None);
}

#[test]
fn what_is_not_signed_by_us_is_refused() {
    let w = World::new("sign", Web::default());
    w.publish(&[("0.2.0", false, "0.2.0")]);
    let list = || String::from_utf8(w.web.files.lock().unwrap()[&format!("/0.2.0/{LIST}")].clone()).unwrap();
    let good = list();

    let refused = |list: String| {
        w.put(&format!("/0.2.0/{LIST}"), list.into_bytes());
        let mut d = w.desk("0.1.0");
        look(&mut d);
        assert!(version(&d).is_none() && matches!(d.updater.fault, Some(Fault::Loud(_))), "{:?}", d.updater.fault);
    };
    refused(good.replace("0.2.0", "0.2.1"));
    let stranger = Release { version: "0.2.0".into(), files: vec![] };
    refused(sign(&stranger, &new_key()).unwrap());
    // A list of ours, but of another version: the old hole would come back under a new number
    refused(sign(&Release { version: "0.0.9".into(), files: vec![] }, &w.key).unwrap());

    // The list is right, the file is not
    w.put(&format!("/0.2.0/{LIST}"), good.into_bytes());
    let name = "/0.2.0/app-0.2.0.AppImage";
    let mut bad = program("0.2.0");
    bad[1000] ^= 1;
    let longer = [program("0.2.0"), vec![b'#'; 200_000]].concat();
    for file in [bad, longer] {
        w.put(name, file);
        let mut d = w.desk("0.1.0");
        look(&mut d);
        d.updater.load();
        wait(&mut d);
        assert!(d.updater.step == Step::Rest && matches!(d.updater.fault, Some(Fault::Loud(_))));
        assert_eq!(std::fs::read_dir(w.dir.join("update")).unwrap().count(), 0, "it is not kept");
    }
    // Changed on this disk after the download
    w.put(name, program("0.2.0"));
    let mut d = w.desk("0.1.0");
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    std::fs::write(w.dir.join("update/app-0.2.0.AppImage"), program("6.6.6")).unwrap();
    d.install_version();
    wait(&mut d);
    assert!(!d.leaving() && d.updater.step == Step::Rest && d.updater.fault.is_some());
    assert_eq!(w.installed(), program("0.1.0"));
}

#[test]
fn a_download_that_breaks_off_goes_on() {
    let w = World::new("cut", Web { cuts: Mutex::new(vec![50_000, 90_000, 70_000]), ..Default::default() });
    w.publish(&[("0.2.0", false, "0.2.0")]);
    let mut d = w.desk("0.1.0");
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    assert_eq!((d.updater.step, w.web.ranges.load(SeqCst)), (Step::Ready, 3));

    // Nothing arrives any more: it is told, what is there stays, and the next try goes on from it
    std::fs::remove_dir_all(w.dir.join("update")).unwrap();
    *w.web.cuts.lock().unwrap() = vec![0, 100_000];
    let mut d = w.desk("0.1.0");
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    assert!(d.updater.step == Step::Rest && matches!(d.updater.fault, Some(Fault::Quiet(_))));
    assert_eq!(w.dir.join("update/app-0.2.0.AppImage.part").metadata().unwrap().len(), 100_000);
    let before = w.web.ranges.load(SeqCst);
    let mut d = w.desk("0.1.0"); // the app was closed meanwhile
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    assert_eq!((d.updater.step, w.web.ranges.load(SeqCst)), (Step::Ready, before + 1));
}

#[test]
fn a_server_that_cannot_go_on_starts_again() {
    let w = World::new("nofrom", Web { whole: true, cuts: Mutex::new(vec![100_000]), ..Default::default() });
    w.publish(&[("0.2.0", false, "0.2.0")]);
    let mut d = w.desk("0.1.0");
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    assert_eq!(d.updater.step, Step::Ready);
}

#[test]
fn without_internet_the_app_goes_on_without_a_word() {
    let w = World::new("offline", Web::default());
    let mut nobody = w.source("0.1.0");
    nobody.url = "http://127.0.0.1:9/releases".into();
    let mut d = Desk::default();
    d.updater.start(Some(nobody), w.dir.join("update"), Some(How::AppImage(w.app.clone())));
    d.poll(1.0);
    assert!(!d.updater.busy(), "not in the first seconds");
    d.poll(6.0);
    assert!(d.updater.busy());
    wait(&mut d);
    assert!(d.msg.is_none() && d.updater.fault.is_none(), "nobody asked");
    d.poll(600.0);
    assert!(!d.updater.busy(), "it is not tried all the time");
    d.poll(3700.0);
    assert!(d.updater.busy());
    wait(&mut d);
    look(&mut d);
    assert!(d.msg.is_some() && matches!(d.updater.fault, Some(Fault::Quiet(_))), "whoever presses the button gets an answer");
    // Not switched on, or a build without a key: never
    let asked = w.web.asked.load(SeqCst);
    let mut off = w.desk("0.1.0");
    off.poll(1e6);
    assert!(!off.updater.busy());
    let mut none = Desk::default();
    none.updater.start(None, w.dir.clone(), None);
    none.poll(1e6);
    none.updater.look(true, true);
    assert!(!none.updater.on() && !none.updater.busy() && w.web.asked.load(SeqCst) == asked);
}

#[test]
fn nothing_is_installed_while_the_machine_works() {
    let w = World::new("cutting", Web::default());
    w.publish(&[("0.2.0", false, "0.2.0")]);
    let mut d = w.desk("0.1.0");
    d.connect_virtual();
    let mut now = 1.0;
    let mut run = |d: &mut Desk, s: f64| {
        let end = now + s;
        while now < end {
            now += 0.05;
            d.poll(now);
            d.tick();
        }
    };
    run(&mut d, 3.0);
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    d.ctl.as_mut().unwrap().send("$J=G91 X400 F600");
    run(&mut d, 0.5);
    assert_eq!(d.lock(Act::Upgrade), Some(Lock::Moving), "{:?}", d.state());
    d.install_version();
    assert_eq!((d.updater.step, w.installed()), (Step::Ready, program("0.1.0")));
    run(&mut d, 60.0);
    assert_eq!(d.lock(Act::Upgrade), None);
    d.install_version();
    assert_eq!(d.lock(Act::Move), Some(Lock::Updating));
    wait(&mut d);
    assert!(d.leaving());
}

#[test]
fn a_version_that_does_not_start_here_changes_nothing() {
    let w = World::new("broken", Web::default());
    w.publish(&[("0.2.0", false, "")]);
    let mut d = w.desk("0.1.0");
    look(&mut d);
    d.updater.load();
    wait(&mut d);
    d.install_version();
    wait(&mut d);
    assert!(!d.leaving() && d.updater.step == Step::Ready && d.updater.fault.is_some() && !d.facts().updating);
    assert_eq!(w.installed(), program("0.1.0"));
    assert_eq!(std::fs::read_dir(&w.dir).unwrap().count(), 2);

    // The app ended in the middle of installing, whatever the reason: it is told
    std::fs::write(w.dir.join("update/installing.txt"), "0.2.0").unwrap();
    let mut d = w.desk("0.1.0");
    d.poll(1.0);
    assert!(d.msg.unwrap().text.contains("0.2.0"));
}

#[test]
fn a_copy_that_cannot_be_replaced_says_why() {
    let w = World::new("why", Web::default());
    w.publish(&[("0.2.0", false, "0.2.0")]);
    let why = |how: Option<How>| {
        let mut d = Desk::default();
        d.updater.start(Some(w.source("0.1.0")), w.dir.join("update"), how);
        look(&mut d);
        d.updater.load();
        assert_eq!(d.updater.step, Step::Rest);
        d.updater.newer.unwrap().file.unwrap_err()
    };
    assert!(why(Some(How::Rpm)).contains("rpm-"), "no such package in this release");
    assert!(why(Some(How::AppImage(Path::new("/nowhere/a.AppImage").into()))).contains("folder"));
    // The test program itself came from no package
    assert!(why(None).contains("packages"));
}
