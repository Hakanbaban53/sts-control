//! New versions of the app itself. Modelled on the updater of RClone Manager: the releases on GitHub, a signed list of their files, and for
//! each kind of installation its own installer. Whether the machine allows it is decided by the desk (`desk/upgrade.rs`).
//!
//! Everything that waits (network, disk, the password) happens in a thread; the window only looks whether it has finished.
//! The browser version has none of this: its interface comes from the machine.

mod android;
mod install;
mod net;
mod windows;

pub use install::{After, How, SELF_CHECK};
pub use net::{Newer, Source};
pub use windows::HELPER;
#[cfg(windows)]
pub use windows::after_update;

use net::Going;
use semver::Version;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

/// Marks the process that `sts-ui` opens to try the other way of drawing. A new version starts from the beginning.
pub const SECOND_RENDERER: &str = "STS_SECOND_RENDERER";

/// Looked for this long after the start (s), then once a day; without an answer every hour.
const FIRST_S: f64 = 5.0;
const DAY_S: f64 = 86_400.0;
const HOUR_S: f64 = 3_600.0;

/// What this app is.
pub fn ours() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0))
}

fn args() -> impl Iterator<Item = OsString> {
    std::env::args_os().skip(1)
}

/// Something that did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No internet and the like: told only to somebody who asked.
    Quiet(String),
    /// Somebody should know: a wrong signature, a full disk.
    Loud(String),
}

impl Fault {
    pub fn text(&self) -> &str {
        match self {
            Fault::Quiet(s) | Fault::Loud(s) => s,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Rest,
    Looking,
    Loading,
    /// The file is on the disk and is the signed one.
    Ready,
    Installing,
    /// The app has to end now.
    Leaving,
}

/// Something for the user to know.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Found(Version),
    Ready(Version),
    Failed(String),
    /// This is the version that was being installed when the app ended.
    Updated(Version),
    /// This is not it.
    NotUpdated(String),
}

enum Done {
    Looked(Result<Option<Newer>, Fault>),
    Loaded(Result<PathBuf, Fault>),
    Installed(Result<After, String>),
}

#[derive(Default)]
pub struct Updater {
    /// None: nothing is ever looked for (tests, a build without a key).
    from: Option<Source>,
    /// Folder of the downloads.
    dir: PathBuf,
    /// The package this copy came from; asked of the system if not given.
    how: Option<How>,
    pub step: Step,
    pub newer: Option<Newer>,
    /// Why the last step failed.
    pub fault: Option<Fault>,
    /// Time of the last answer, for the screen.
    pub looked: Option<String>,
    next: f64,
    /// The user pressed the button: they are told when nothing came of it.
    asked: bool,
    file: Option<PathBuf>,
    going: Arc<Going>,
    work: Option<Receiver<Done>>,
    past: Option<News>,
}

impl Updater {
    /// Starts looking. `how`: only for tests, otherwise the system is asked.
    pub fn start(&mut self, from: Option<Source>, dir: PathBuf, how: Option<How>) {
        let Some(from) = from else { return };
        // What the last run began
        if let Ok(version) = std::fs::read_to_string(dir.join(MARK)) {
            let done = version == from.version.to_string();
            self.past = Some(if done { News::Updated(from.version.clone()) } else { News::NotUpdated(version) });
            let _ = if done { std::fs::remove_dir_all(&dir) } else { std::fs::remove_file(dir.join(MARK)) };
        }
        (self.from, self.dir, self.how, self.next) = (Some(from), dir, how, FIRST_S);
    }

    /// There is somewhere to look.
    pub fn on(&self) -> bool {
        self.from.is_some()
    }

    pub fn busy(&self) -> bool {
        self.work.is_some()
    }

    /// Between the button and the end of the app nothing else may begin.
    pub fn replacing(&self) -> bool {
        matches!(self.step, Step::Installing | Step::Leaving)
    }

    /// The part of the download that is there.
    pub fn progress(&self) -> Option<f32> {
        let (item, _) = self.newer.as_ref().filter(|_| self.step == Step::Loading)?.file.as_ref().ok()?;
        Some(self.going.got.load(Relaxed) as f32 / item.len.max(1) as f32)
    }

    fn begin(&mut self, step: Step, work: impl FnOnce() -> Done + Send + 'static) {
        let (tx, rx) = channel();
        self.step = step;
        self.fault = None;
        self.work = Some(rx);
        std::thread::spawn(move || drop(tx.send(work())));
    }

    pub fn look(&mut self, trial: bool, asked: bool) {
        let Some(from) = self.from.clone().filter(|_| self.step == Step::Rest && !self.busy()) else { return };
        self.asked = asked;
        let how = self.how.clone();
        self.begin(Step::Looking, move || Done::Looked(net::look(&from, trial, how.or_else(How::find))));
    }

    pub fn load(&mut self) {
        let Some((from, Ok((item, url)))) = self.from.clone().zip(self.newer.as_ref().map(|n| n.file.clone())).filter(|_| self.step == Step::Rest) else { return };
        self.going = Arc::default();
        let (dir, going) = (self.dir.clone(), self.going.clone());
        self.begin(Step::Loading, move || Done::Loaded(net::download(&from, &item, &url, &dir, &going)));
    }

    /// Ends the download; what is there stays.
    pub fn cancel(&mut self) {
        self.going.stop.store(true, Relaxed);
    }

    /// Only the desk calls this, after asking its rules.
    pub(super) fn install(&mut self) {
        let Some(newer) = self.newer.clone().filter(|_| self.step == Step::Ready) else { return };
        let (Some(file), Ok((item, _)), Some(how)) = (self.file.clone(), newer.file, newer.how) else { return };
        let mark = self.dir.join(MARK);
        self.begin(Step::Installing, move || {
            // The file has been lying there; it is looked at once more
            let result = match net::intact(&file, &item) {
                Ok(true) => std::fs::write(&mark, newer.version.to_string()).map_err(|e| e.to_string()).and_then(|()| install::install(&how, &file, &newer.version.to_string())),
                _ => {
                    let _ = std::fs::remove_file(&file);
                    Err(crate::t!("The downloaded file is not the signed one, it was deleted. Try again.").into())
                }
            };
            if result.is_err() {
                let _ = std::fs::remove_file(&mark);
            }
            Done::Installed(result)
        });
    }

    /// Called several times a second. `auto`: look now and then without being asked.
    pub fn poll(&mut self, now: f64, auto: bool, trial: bool) -> Option<News> {
        if let Some(news) = self.past.take() {
            return Some(news);
        }
        let Some(work) = &self.work else {
            if auto && now >= self.next {
                self.look(trial, false);
            }
            return None;
        };
        let done = match work.try_recv() {
            Ok(d) => d,
            Err(TryRecvError::Empty) => return None,
            // The thread ended without an answer: a panic, which is in the log file
            Err(TryRecvError::Disconnected) => {
                self.work = None;
                self.step = Step::Rest;
                return None;
            }
        };
        self.work = None;
        self.finished(done, now)
    }

    fn finished(&mut self, done: Done, now: f64) -> Option<News> {
        match done {
            Done::Looked(r) => {
                self.step = Step::Rest;
                self.next = now + if r.is_ok() { DAY_S } else { HOUR_S };
                match r {
                    Ok(newer) => {
                        self.looked = Some(crate::events::clock_in(0.0));
                        // Told once
                        let news = newer.as_ref().filter(|n| self.newer.as_ref().is_none_or(|old| old.version != n.version)).map(|n| News::Found(n.version.clone()));
                        self.newer = newer;
                        news
                    }
                    Err(f) => {
                        let tell = self.asked || matches!(f, Fault::Loud(_));
                        self.fault = tell.then(|| f.clone());
                        tell.then(|| News::Failed(f.text().into()))
                    }
                }
            }
            Done::Loaded(Ok(file)) => {
                self.step = Step::Ready;
                self.file = Some(file);
                self.newer.as_ref().map(|n| News::Ready(n.version.clone()))
            }
            Done::Loaded(Err(f)) => {
                self.step = Step::Rest;
                self.failed(f)
            }
            Done::Installed(Ok(After::Asked)) => {
                self.step = Step::Ready;
                None
            }
            Done::Installed(Ok(after)) => {
                self.step = Step::Leaving;
                if let After::Reopen(exe) = after {
                    *REOPEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(exe);
                }
                None
            }
            Done::Installed(Err(e)) => {
                self.step = if self.file.as_ref().is_some_and(|f| f.exists()) { Step::Ready } else { Step::Rest };
                self.failed(Fault::Loud(e))
            }
        }
    }

    fn failed(&mut self, f: Fault) -> Option<News> {
        let text = f.text().to_string();
        // Empty: the user cancelled
        self.fault = (!text.is_empty()).then_some(f);
        (!text.is_empty()).then_some(News::Failed(text))
    }
}

/// Holds the version while it is being installed.
const MARK: &str = "installing.txt";

/// What to open when the window has closed and the settings are saved.
static REOPEN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Called last in `main`: opens the new version if one was installed, with what this one was started with.
pub fn reopen() {
    if let Some(exe) = REOPEN.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let opened = Command::new(&exe).args(args()).env_remove(SECOND_RENDERER).spawn();
        if let Err(e) = opened {
            log::error!("{} could not be opened: {e}", exe.display());
        }
    }
}
