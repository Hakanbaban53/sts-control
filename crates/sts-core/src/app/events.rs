//! Event log: what happened on the machine and when, kept on this device between runs. For example "why did the night's job stop?".

use crate::controller::Tone;
use num_traits::ToPrimitive;
use std::io::Write;
use std::path::PathBuf;

/// So many events are shown; the file is cut down to this when it has grown to twice the size.
pub const KEEP: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Local time, `2026-12-23 14:05:09`.
    pub at: String,
    pub tone: Tone,
    pub text: String,
}

const TONES: [(Tone, &str); 4] = [(Tone::Good, "ok"), (Tone::Warn, "warning"), (Tone::Bad, "error"), (Tone::Quiet, "info")];

impl Event {
    fn line(&self) -> String {
        let kind = TONES.iter().find(|t| t.0 == self.tone).map_or("info", |t| t.1);
        format!("{}\t{kind}\t{}\n", self.at, self.text.replace(['\n', '\t'], " "))
    }

    fn parse(line: &str) -> Option<Event> {
        let mut f = line.splitn(3, '\t');
        let (at, kind, text) = (f.next()?, f.next()?, f.next()?);
        Some(Event { at: at.into(), tone: TONES.iter().find(|t| t.1 == kind)?.0, text: text.into() })
    }
}

#[derive(Debug, Default)]
pub struct Events {
    list: Vec<Event>,
    /// None in a browser: there the log lasts as long as the page is open.
    file: Option<PathBuf>,
}

/// Local date and time.
pub fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// The clock on the wall in so many seconds, `14:32`.
pub fn clock_in(seconds: f64) -> String {
    (chrono::Local::now() + chrono::TimeDelta::seconds(seconds.to_i64().unwrap_or(0))).format("%H:%M").to_string()
}

impl Events {
    pub fn open(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().and_then(|f| std::fs::read(f).ok()).unwrap_or_default();
        let mut e = Self { list: String::from_utf8_lossy(&text).lines().filter_map(Event::parse).collect(), file };
        if e.list.len() > 2 * KEEP {
            e.list.drain(..e.list.len() - KEEP);
            if let Some(f) = &e.file {
                let _ = crate::save_file(f, e.text().as_bytes());
            }
        }
        e
    }

    pub fn add(&mut self, tone: Tone, text: impl Into<String>) {
        let e = Event { at: now(), tone, text: text.into() };
        log::info!(target: "screen", "{tone:?}: {}", e.text);
        if let Some(f) = &self.file {
            // Appended, so that two open windows can write to the same log
            let _ = f.parent().map_or(Ok(()), std::fs::create_dir_all);
            let _ = std::fs::OpenOptions::new().append(true).create(true).open(f).and_then(|mut f| f.write_all(e.line().as_bytes()));
        }
        self.list.push(e);
    }

    /// Newest first.
    pub fn newest(&self) -> impl Iterator<Item = &Event> {
        self.list.iter().rev().take(KEEP)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn text(&self) -> String {
        self.list.iter().map(Event::line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_survive_a_restart_and_do_not_grow_forever() {
        let f = std::env::temp_dir().join(format!("sts-events-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut e = Events::open(Some(f.clone()));
        e.add(Tone::Bad, "Alarm\n1");
        e.add(Tone::Good, "Job finished");
        let e = Events::open(Some(f.clone()));
        assert_eq!(e.newest().map(|x| (x.tone, x.text.as_str())).collect::<Vec<_>>(), [(Tone::Good, "Job finished"), (Tone::Bad, "Alarm 1")]);
        std::fs::write(&f, "2026-01-01 00:00:00\tinfo\tx\n".repeat(2 * KEEP + 5)).unwrap();
        assert_eq!(Events::open(Some(f.clone())).newest().count(), KEEP);
        assert_eq!(std::fs::read_to_string(&f).unwrap().lines().count(), KEEP);
        std::fs::remove_file(f).unwrap();
    }
}
