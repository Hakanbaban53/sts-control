//! Log file: the conversation with the board, errors and crashes, for finding the cause of a fault afterwards.
//!
//! Everything is written with the macros of the `log` crate, so what the libraries underneath warn about lands here too.
//! What the user needs to know is in the event log ([`crate::events`]); its lines are copied here, so this file alone tells the whole story.
//! A thread of its own writes to the disk: the window and the lines to the board never wait for it, and a full disk only costs log lines.
//! In a browser there is neither a file nor a thread; the newest lines are kept in memory.
//!
//! Passwords, pairing codes, keys and the PIN must never get here: `tests/applog.rs` looks for them.

use crate::t;
use chrono::{DateTime, Local};
use log::{Level, Log, Metadata, Record};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The file starts anew at this size; the one before it is kept, so there are at most twice as many bytes.
const LIMIT: u64 = 5 << 20;
/// Lines waiting for the disk. If it hangs, what comes after them is dropped and counted.
const WAITING_MAX: usize = 20_000;
/// Lines kept in a browser.
const PAGE_LINES: usize = 20_000;
/// If the interface has not moved for this long, that is written while it still stands (ms).
const FROZEN_MS: u64 = 3000;

/// Gets a copy of every line; on Android the system's own log.
pub static ECHO: OnceLock<Box<dyn Log>> = OnceLock::new();

static OUT: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
static PAGE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static WAITING: AtomicUsize = AtomicUsize::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static TROUBLE: Mutex<Option<String>> = Mutex::new(None);
/// When the interface last moved ([`clock`]); 0: nobody expects it to.
static MOVED: AtomicU64 = AtomicU64::new(0);

enum Msg {
    Line(DateTime<Local>, String),
    /// Answered once everything before it is on the disk.
    Flush(Sender<()>),
}

struct AppLog;

impl Log for AppLog {
    fn enabled(&self, m: &Metadata) -> bool {
        m.level() <= Level::Warn || ["app", "board", "screen"].contains(&m.target()) || m.target().starts_with("sts_")
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let Some(e) = ECHO.get() {
            e.log(r);
        }
        put(format!("{:<5} {:<6} {}", r.level(), r.target(), r.args()));
    }

    fn flush(&self) {
        flush();
    }
}

fn put(text: String) {
    let Some(out) = OUT.get() else {
        let mut page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        if page.len() >= PAGE_LINES {
            page.pop_front();
        }
        return page.push_back(line(Local::now(), &text));
    };
    if WAITING.load(Relaxed) >= WAITING_MAX {
        DROPPED.fetch_add(1, Relaxed);
        return;
    }
    WAITING.fetch_add(1, Relaxed);
    let _ = out.lock().unwrap_or_else(PoisonError::into_inner).send(Msg::Line(Local::now(), text));
}

/// The number is the process: two windows may be open together and write to the same file.
fn line(at: DateTime<Local>, text: &str) -> String {
    let process = if cfg!(target_arch = "wasm32") { 0 } else { std::process::id() }; // a browser has no number and std would panic
    format!("{} [{process}] {}\n", at.format("%Y-%m-%d %H:%M:%S%.3f"), text.trim_end().replace('\n', "\n    "))
}

/// Begins the log. `program`: what is running, "window" or "browser". Without this call nothing is written (tests).
pub fn start(program: &str) {
    if log::set_logger(&AppLog).is_err() {
        return;
    }
    log::set_max_level(log::LevelFilter::Debug);
    let about = format!("Steel's Plazma ST-S {} ({}), {program}", env!("CARGO_PKG_VERSION"), env!("STS_COMMIT"));
    if let Some(path) = file() {
        let (tx, rx) = channel();
        let _ = OUT.set(Mutex::new(tx));
        std::thread::spawn(move || writer(File { path, limit: LIMIT, about: format!("{about}, {}", system()), last: String::new(), again: 0, missing: 0 }, &rx));
    } else {
        log::info!(target: "app", "started: {about}");
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let thread = std::thread::current();
        log::error!(target: "app", "CRASH in thread {}: {p}\n{}", thread.name().unwrap_or("without a name"), std::backtrace::Backtrace::force_capture());
        flush();
        before(p);
    }));
}

/// The app ends as it should. A run without this line was killed, crashed in a driver, or lost its power.
pub fn close() {
    log::info!(target: "app", "closed");
    flush();
}

/// Waits until everything is written, for at most two seconds.
pub fn flush() {
    if let Some(out) = OUT.get() {
        let (tx, rx) = channel();
        let _ = out.lock().unwrap_or_else(PoisonError::into_inner).send(Msg::Flush(tx));
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

/// The log file; the older one has the ending `.old.log`. None in a browser.
pub fn file() -> Option<PathBuf> {
    crate::data_dir().map(|d| d.join("sts.log"))
}

fn older(path: &Path) -> PathBuf {
    path.with_extension("old.log")
}

/// The whole log, oldest line first.
pub fn text() -> String {
    flush();
    match file() {
        Some(f) => [older(&f), f].iter().filter_map(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).collect(),
        None => PAGE.lock().unwrap_or_else(PoisonError::into_inner).iter().map(String::as_str).collect(),
    }
}

/// Name offered for a copy of the log.
pub fn copy_name() -> String {
    format!("sts-log-{}.txt", crate::events::today())
}

/// Puts the lines of an earlier visit in front (browser: what a crashed page left behind).
pub fn recall(text: &str) {
    PAGE.lock().unwrap_or_else(PoisonError::into_inner).extend(text.split_inclusive('\n').map(String::from));
}

/// What the log is for and where it is, or why it cannot be written.
pub fn note() -> String {
    if let Some(e) = TROUBLE.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return t!("The log cannot be written: {}", e);
    }
    let what = t!("Conversation with the board, errors and crashes, to find out why something went wrong");
    match file().filter(|_| !cfg!(target_os = "android")) {
        Some(f) => format!("{what}: {}", f.display()),
        None => what.into(),
    }
}

/// Milliseconds since the first call.
fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX).max(1)
}

/// The interface moves. `expected`: it will move again within a moment, so a long pause means that it froze.
pub fn moved(expected: bool) {
    if OUT.get().is_some() {
        MOVED.store(if expected { clock() } else { 0 }, Relaxed);
    }
}

/// The operating system and its version; for a window on Linux also the desktop.
fn system() -> String {
    use std::env::consts::{ARCH, OS};
    let (program, args): (_, &[&str]) = match OS {
        "windows" => ("cmd", &["/c", "ver"]),
        "macos" => ("sw_vers", &["-productVersion"]),
        "android" => ("getprop", &["ro.build.version.release"]),
        _ => ("uname", &["-r"]),
    };
    let mut c = std::process::Command::new(program);
    c.args(args);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let version = c.output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let desktop = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"].iter().filter_map(|k| std::env::var(k).ok());
    [format!("{OS} {ARCH}"), version].into_iter().chain(desktop).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

struct File {
    path: PathBuf,
    limit: u64,
    /// Which program writes, and where it runs. Also the first line of a file that was started anew, because the line of the start may be gone soon.
    about: String,
    /// The last line without its time, and how often it came again since.
    last: String,
    again: u32,
    /// Lines that could not be written.
    missing: usize,
}

impl File {
    /// Opened for every write: another process may have started the file anew meanwhile, or someone deleted it.
    fn write(&mut self, text: &str) -> std::io::Result<()> {
        use std::io::Write;
        let full = std::fs::metadata(&self.path).is_ok_and(|m| m.len() >= self.limit);
        if full {
            std::fs::rename(&self.path, older(&self.path))?;
        }
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let head = if full { line(Local::now(), &format!("INFO  app    log of {}", self.about)) } else { String::new() };
        let gap = if self.missing > 0 { line(Local::now(), &format!("WARN  app    {} lines are missing here: the disk could not be written", self.missing)) } else { String::new() };
        std::fs::OpenOptions::new().append(true).create(true).open(&self.path)?.write_all([head.as_str(), &gap, text].concat().as_bytes())
    }

    fn save(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let r = self.write(text);
        self.missing = if r.is_ok() { 0 } else { self.missing + text.lines().count() };
        *TROUBLE.lock().unwrap_or_else(PoisonError::into_inner) = r.err().map(|e| e.to_string());
    }

    /// Adds a line to `text`. The same line over and over (a library that warns in every frame) is only counted.
    fn add(&mut self, text: &mut String, at: DateTime<Local>, new: String) {
        if new == self.last {
            self.again += 1;
            return;
        }
        self.repeated(text);
        text.push_str(&line(at, &new));
        self.last = new;
    }

    fn repeated(&mut self, text: &mut String) {
        if self.again > 0 {
            text.push_str(&line(Local::now(), &format!("INFO  app    the last line repeated {} times", self.again)));
            self.again = 0;
        }
    }
}

/// Writes what arrives until the program ends, and notices when the interface stands still.
fn writer(mut f: File, rx: &Receiver<Msg>) {
    let mut frozen: Option<u64> = None;
    let started = format!("INFO  app    started: {}", f.about);
    f.save(&line(Local::now(), &started));
    loop {
        let first = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let (mut text, mut asked) = (String::new(), Vec::new());
        for m in first.into_iter().chain(rx.try_iter().take(WAITING_MAX)) {
            match m {
                Msg::Line(at, s) => {
                    WAITING.fetch_sub(1, Relaxed);
                    f.add(&mut text, at, s);
                }
                Msg::Flush(tx) => {
                    f.repeated(&mut text);
                    asked.push(tx);
                }
            }
        }
        let dropped = DROPPED.swap(0, Relaxed);
        if dropped > 0 {
            f.add(&mut text, Local::now(), format!("WARN  app    {dropped} lines are missing here: the disk did not keep up"));
        }
        let moved = MOVED.load(Relaxed);
        match frozen {
            None if moved > 0 && clock().saturating_sub(moved) > FROZEN_MS => {
                frozen = Some(moved);
                f.add(&mut text, Local::now(), format!("WARN  app    the interface has stood still for {FROZEN_MS} ms: frozen, or behind a dialog of the system. No line goes to the board"));
            }
            Some(since) if moved != since => {
                frozen = None;
                if moved > since {
                    f.add(&mut text, Local::now(), format!("WARN  app    the interface moves again after {} ms", moved - since));
                }
            }
            _ => {}
        }
        f.save(&text);
        asked.iter().for_each(|tx| tx.send(()).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sts-applog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn log_in(dir: &Path, limit: u64) -> File {
        File { path: dir.join("sts.log"), limit, about: "test".into(), last: String::new(), again: 0, missing: 0 }
    }

    #[test]
    fn the_log_does_not_grow_past_two_files() {
        let d = temp("size");
        let mut f = log_in(&d, 1000);
        for i in 0..200 {
            f.save(&line(Local::now(), &format!("DEBUG board  > G1 X{i}")));
        }
        let (new, old) = (std::fs::read_to_string(&f.path).unwrap(), std::fs::read_to_string(older(&f.path)).unwrap());
        assert!(new.len() < 1100 && old.len() < 1100, "{} {}", new.len(), old.len());
        assert!(new.contains("log of test") && new.ends_with("X199\n"), "{new}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_disk_that_cannot_be_written_only_costs_lines() {
        let d = temp("full");
        std::fs::write(&d, "a file where the folder should be").unwrap();
        let mut f = log_in(&d, 1000);
        f.save("one\n");
        f.save("two\nthree\n");
        assert_eq!(f.missing, 3);
        assert!(note().contains("cannot be written"), "{}", note());
        std::fs::remove_file(&d).unwrap();
        f.save("four\n");
        let text = std::fs::read_to_string(&f.path).unwrap();
        assert!(text.contains("3 lines are missing here") && text.ends_with("four\n") && f.missing == 0, "{text}");
        assert!(!note().contains("cannot be written"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_line_that_repeats_is_counted() {
        let (mut f, mut text) = (log_in(&temp("again"), 1000), String::new());
        for s in ["a", "b", "b", "b", "c"] {
            f.add(&mut text, Local::now(), s.into());
        }
        let said: Vec<_> = text.lines().map(|l| l.split_once("] ").unwrap().1).collect();
        assert_eq!(said, ["a", "b", "INFO  app    the last line repeated 2 times", "c"]);
    }
}
