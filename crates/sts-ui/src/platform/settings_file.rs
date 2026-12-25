//! The settings in a file of their own: pairing keys, PIN, counters, cut chart. eframe would keep them in `app.ron`, but it writes over that file
//! in place and starts with empty settings, without a word, when it cannot read it: a power cut in the wrong moment would lose them all.
//! `app.ron` still holds what eframe itself keeps (size of the window). In a browser the browser keeps everything.

use eframe::Storage;
use std::collections::HashMap;
use std::io::ErrorKind::NotFound;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use sts_core::settings::Settings;

/// None in tests: nothing is read or written.
#[derive(Default)]
pub struct SettingsFile {
    path: Option<PathBuf>,
    /// What the file holds; none if it still has to be written.
    saved: Option<Settings>,
    /// Waiting for the disk takes long, so it happens in a thread. Tells whether it worked.
    writing: Option<JoinHandle<bool>>,
}

/// One value in the form eframe writes, to read its old file and to go on writing the same.
#[derive(Default)]
struct Ron(Option<String>);

impl Storage for Ron {
    fn get_string(&self, _: &str) -> Option<String> {
        self.0.clone()
    }
    fn set_string(&mut self, _: &str, value: String) {
        self.0 = Some(value);
    }
    fn remove_string(&mut self, _: &str) {
        self.0 = None;
    }
    fn flush(&mut self) {}
}

/// None: there is no such file.
fn read(path: &Path) -> Result<Ron, String> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Ron(Some(s))),
        Err(e) if e.kind() == NotFound => Ok(Ron(None)),
        Err(e) => Err(e.to_string()),
    }
}

fn parse(text: &Ron) -> Result<Option<Settings>, String> {
    eframe::try_get_value(text, "").map_err(|e| e.to_string())
}

impl SettingsFile {
    /// Reads `settings.ron` in `dir`. Until it is there the settings come from `old`, the file of eframe.
    /// A file that cannot be read is set aside, because the next save takes its place; the name of the copy is the second answer.
    pub fn open(dir: &Path, old: &Path) -> (Self, Option<Settings>, Option<PathBuf>) {
        let path = dir.join("settings.ron");
        let mut file = Self { path: Some(path.clone()), ..Default::default() };
        let (from, found) = match read(&path).and_then(|r| parse(&r)) {
            Ok(None) => {
                let all = |r: Ron| eframe::try_get_value::<HashMap<String, String>>(&r, "").map_err(|e| e.to_string());
                (old, read(old).and_then(all).and_then(|all| parse(&Ron(all.and_then(|mut all| all.remove(eframe::APP_KEY))))))
            }
            r => {
                file.saved = r.clone().ok().flatten();
                (&*path, r)
            }
        };
        let why = match found {
            Ok(set) => return (file, set, None),
            Err(e) => e,
        };
        let copy = from.with_extension(format!("broken-{}.ron", sts_core::events::now().replace([' ', ':'], "-")));
        log::error!("{} cannot be read: {why}", from.display());
        if let Err(e) = std::fs::copy(from, &copy) {
            log::error!("no copy of it could be made, so it is not written over: {e}");
            file.path = None;
        }
        (file, None, Some(copy))
    }

    /// Writes the settings if they changed. While the disk is still busy with the last ones nobody waits: it is called again.
    pub fn save(&mut self, set: &Settings) {
        if self.writing.as_ref().is_some_and(|w| !w.is_finished()) {
            return;
        }
        self.wait();
        let Some(path) = self.path.clone().filter(|_| self.saved.as_ref() != Some(set)) else { return };
        let mut text = Ron::default();
        eframe::set_value(&mut text, "", set);
        let Some(text) = text.0 else { return };
        self.saved = Some(set.clone());
        self.writing = Some(std::thread::spawn(move || {
            let r = sts_core::save_file_synced(&path, text.as_bytes());
            if let Err(e) = &r {
                log::error!("{} could not be written: {e}", path.display());
            }
            r.is_ok()
        }));
    }

    /// The app ends, or its window goes away: writes the settings and waits for the disk.
    pub fn finish(&mut self, set: &Settings) {
        self.wait();
        self.save(set);
        self.wait();
    }

    fn wait(&mut self) {
        if let Some(w) = self.writing.take()
            && !w.join().unwrap_or(false)
        {
            self.saved = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("sts-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        (d.clone(), d.join("app.ron"))
    }

    fn mine() -> Settings {
        Settings { device_id: [7; 8], machines: vec![1, 2, 3, 200], pin: vec![9; 48], last_port: "COM7 \"ğ\"".into(), ..Default::default() }
    }

    fn ron(set: &Settings) -> String {
        let mut r = Ron::default();
        eframe::set_value(&mut r, "", set);
        r.0.unwrap()
    }

    /// `app.ron` as eframe writes it: a map whose values are texts in the same form.
    fn eframe_file(set: &Settings) -> String {
        let mut all = Ron::default();
        eframe::set_value(&mut all, "", &HashMap::from([("egui", "(size:12)".to_string()), (eframe::APP_KEY, ron(set))]));
        all.0.unwrap()
    }

    fn copies(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.to_string_lossy().contains("broken")).collect()
    }

    #[test]
    fn settings_move_over_from_the_old_file_and_survive_a_restart() {
        let (dir, old) = temp("move");
        assert_eq!(SettingsFile::open(&dir, &old).1, None, "a first start has none");
        std::fs::write(&old, eframe_file(&mine())).unwrap();
        let (mut f, set, broken) = SettingsFile::open(&dir, &old);
        assert_eq!((set, broken), (Some(mine()), None));
        f.finish(&mine());
        // From now on the old file does not count, whatever happens to it
        std::fs::write(&old, "{\"app\":\"(the").unwrap();
        let (mut f, set, broken) = SettingsFile::open(&dir, &old);
        assert_eq!((set, broken), (Some(mine()), None));
        let newer = Settings { feed: 1234.0, ..mine() };
        f.finish(&newer);
        assert_eq!(SettingsFile::open(&dir, &old).1, Some(newer));
        assert!(copies(&dir).is_empty() && !dir.join("settings.new").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_half_written_file_is_set_aside_and_said() {
        // Half of the new file; half of the old one; one that a power cut left empty
        for (name, half) in [("settings.ron", true), ("app.ron", true), ("app.ron", false)] {
            let (dir, old) = temp("half");
            let whole = if name == "app.ron" { eframe_file(&mine()) } else { ron(&mine()) };
            let left = if half { &whole[..whole.len() / 2] } else { "" };
            std::fs::write(dir.join(name), left).unwrap();
            let (mut f, set, broken) = SettingsFile::open(&dir, &old);
            assert_eq!(set, None, "{name}");
            let copy = broken.expect("the user is told");
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), left);
            assert_eq!(copies(&dir), [copy]);
            f.finish(&Settings::default());
            assert_eq!(SettingsFile::open(&dir, &old).2, None, "{name}: said once");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    /// The power fails while the new file is being written: the one before it still counts.
    #[test]
    fn a_write_that_was_cut_off_leaves_the_last_settings() {
        let (dir, old) = temp("cut");
        SettingsFile::open(&dir, &old).0.finish(&mine());
        std::fs::write(dir.join("settings.new"), "(theme:Da").unwrap();
        let (_, set, broken) = SettingsFile::open(&dir, &old);
        assert_eq!((set, broken), (Some(mine()), None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_write_is_tried_again() {
        let (dir, old) = temp("again");
        let mut f = SettingsFile::open(&dir, &old).0;
        std::fs::create_dir(dir.join("settings.new")).unwrap(); // in the way
        f.finish(&mine());
        assert_eq!(f.saved, None);
        std::fs::remove_dir(dir.join("settings.new")).unwrap();
        f.finish(&mine());
        assert_eq!(SettingsFile::open(&dir, &old).1, Some(mine()));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
