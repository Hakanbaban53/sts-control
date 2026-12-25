//! File list inside the app. On Android the system file picker cannot be reached from eframe, so cutting files
//! are opened from here (default folder: Downloads). Works on computers too.

use std::path::{Path, PathBuf};

#[cfg_attr(target_os = "android", path = "files/android.rs")]
#[cfg_attr(not(target_os = "android"), path = "files/open.rs")]
mod access;
pub use access::ask;

pub struct Browser {
    pub open: bool,
    /// Whether the system shows this app the files of others. Without it Android lists the folders and leaves the files out.
    pub allowed: bool,
    /// Asks the system for `allowed` (tests put their own answer here).
    pub access: fn() -> bool,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
}

impl Default for Browser {
    fn default() -> Self {
        Self { open: false, allowed: true, access: access::allowed, dir: default_dir(), entries: Vec::new(), error: None }
    }
}

fn default_dir() -> PathBuf {
    if cfg!(target_os = "android") {
        PathBuf::from("/storage/emulated/0/Download")
    } else {
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
    }
}

/// Whether it is a cutting file, an update package or (on a computer) firmware, by its extension.
pub fn is_cut_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| crate::load::EXTENSIONS.iter().chain(if !cfg!(target_os = "android") { &["sts", "uf2"][..] } else { &["sts"] }).any(|x| x.eq_ignore_ascii_case(e)))
}

impl Browser {
    pub fn open(&mut self) {
        self.open = true;
        self.refresh();
    }

    pub fn cd(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.refresh();
    }

    pub fn up(&mut self) {
        if let Some(p) = self.dir.parent() {
            self.cd(p.to_path_buf());
        }
    }

    /// The user may allow the access while the list is open: the files appear at once.
    pub fn follow(&mut self) {
        if !self.allowed && (self.access)() {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        self.allowed = (self.access)();
        self.entries = list(&self.dir).unwrap_or_else(|e| {
            self.error = Some(format!("{}: {e}", self.dir.display()));
            Vec::new()
        });
        if !self.entries.is_empty() {
            self.error = None;
        }
    }
}

/// Folders first, then cutting files; hidden files and other files are not shown.
pub fn list(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut v: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let md = e.metadata().ok()?;
            let is_dir = md.is_dir();
            (!name.starts_with('.') && (is_dir || is_cut_file(&path))).then_some(Entry { name, path, is_dir, size: md.len() })
        })
        .collect();
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_again_once_access_is_allowed() {
        let d = std::env::temp_dir().join(format!("sts-files-access-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut b = Browser { access: || false, dir: d.clone(), ..Default::default() };
        b.open();
        assert!(!b.allowed && b.entries.is_empty());
        std::fs::write(d.join("a.mpg"), b"x").unwrap();
        b.follow();
        assert!(b.entries.is_empty(), "nothing changes before the user allows it");
        b.access = || true;
        b.follow();
        assert!(b.allowed && b.entries.len() == 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn lists_dirs_first_and_only_cut_files() {
        let d = std::env::temp_dir().join(format!("sts-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Alt")).unwrap();
        for f in ["b.MPG", "a.nc", "not.pdf", ".hidden.mpg"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        let names: Vec<String> = list(&d).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Alt", "a.nc", "b.MPG"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
