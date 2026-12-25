//! The releases on GitHub: which is the newest, its signed list, its file.

use super::Fault;
use super::install::How;
use crate::t;
use semver::Version;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use sts_package::app::{self, LIST};
use sts_package::{Sum, app::File as Item};
use ureq::Agent;

/// Where new versions are looked for, and what this copy is.
#[derive(Clone, Debug)]
pub struct Source {
    /// Address of the list of releases (GitHub's interface for programs).
    pub url: String,
    pub keys: Vec<app::VerifyingKey>,
    pub version: Version,
}

impl Source {
    /// The repository in `Cargo.toml`, the keys in `packaging/update/keys.txt`. `STS_UPDATE_URL` is only for test builds, as `STS_KEYS` is.
    /// None while there is no key: nothing could be installed, so nothing is looked for either.
    pub fn built_in() -> Option<Self> {
        let url = option_env!("STS_UPDATE_URL").map_or_else(|| env!("CARGO_PKG_REPOSITORY").replace("https://github.com/", "https://api.github.com/repos/") + "/releases?per_page=30", Into::into);
        let keys = app::keys();
        (!keys.is_empty()).then(|| Self { url, keys, version: super::ours() })
    }

    fn agent(&self) -> Agent {
        // No limit for the whole download, a slow line may take its time; only one that says nothing any more is given up
        let config = Agent::config_builder()
            .https_only(self.url.starts_with("https:"))
            .max_redirects(5)
            .user_agent(concat!("sts-plazma/", env!("CARGO_PKG_VERSION")))
            .timeout_resolve(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)));
        config.build().into()
    }
}

/// A newer version than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Newer {
    pub version: Version,
    /// What the release says about itself. Not signed: only shown.
    pub notes: String,
    /// Its page, for whoever has to fetch it by hand.
    pub page: String,
    /// The file for this copy and where it is; or why this copy cannot install it.
    pub file: Result<(Item, String), String>,
    pub how: Option<How>,
}

fn offline(e: &ureq::Error) -> Fault {
    log::info!("looking for a new version: {e}");
    Fault::Quiet(match e {
        ureq::Error::StatusCode(404) => t!("The page with the versions could not be found.").into(),
        ureq::Error::StatusCode(n) => t!("The server answered with error {}. Try again later.", n),
        _ => t!("The server could not be reached. Check the internet connection.").into(),
    })
}

fn text(agent: &Agent, url: &str) -> Result<String, Fault> {
    agent.get(url).call().and_then(|mut r| r.body_mut().read_to_string()).map_err(|e| offline(&e))
}

/// The newest version, if it is newer than this one. `trial`: also the ones marked as a trial on GitHub.
pub fn look(from: &Source, trial: bool, how: Option<How>) -> Result<Option<Newer>, Fault> {
    let agent = from.agent();
    let all: serde_json::Value = serde_json::from_str(&text(&agent, &from.url)?).map_err(|e| Fault::Quiet(t!("The answer of the server was not understood: {}", e)))?;
    let word = |v: &serde_json::Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let link = |r: &serde_json::Value, name: &str| r["assets"].as_array()?.iter().find(|a| word(a, "name") == name).map(|a| word(a, "browser_download_url"));
    let releases = all.as_array().into_iter().flatten().filter_map(|r| {
        let version = Version::parse(word(r, "tag_name").strip_prefix('v')?).ok()?;
        // A release without our list is not finished, or is not one of the app
        let list = link(r, LIST)?;
        let open = r["draft"] != true && (trial || r["prerelease"] != true && version.pre.is_empty());
        open.then_some((version, list, r))
    });
    let Some((version, list, r)) = releases.max_by(|a, b| a.0.cmp(&b.0)).filter(|r| r.0 > from.version) else { return Ok(None) };

    let signed = app::open(&text(&agent, &list)?, &from.keys).map_err(|e| {
        log::warn!("the list of version {version} is refused: {e:?}");
        Fault::Loud(t!("Version {} is not signed by us, it was not downloaded.", version))
    })?;
    if signed.version != version.to_string() {
        return Err(Fault::Loud(t!("The list of version {} belongs to another version, nothing was downloaded.", version)));
    }
    let file = match &how {
        None => Err(t!("This copy was not installed from one of our packages, so it cannot update itself.").to_string()),
        Some(h) => h.blocked().map_or(Ok(()), Err).and_then(|()| {
            let item = signed.file(&h.key()).ok_or_else(|| t!("This version has no package for this device ({}).", h.key()))?;
            let url = link(r, &item.name).ok_or_else(|| t!("The package {} is missing from the release.", item.name))?;
            Ok((item.clone(), url))
        }),
    };
    log::info!("version {version} is there, for this copy: {}", file.as_ref().map_or_else(|why| why, |(item, _)| &item.name));
    Ok(Some(Newer { version, notes: plain(&word(r, "body")), page: word(r, "html_url"), file, how }))
}

/// The notes are written for GitHub (Markdown); the screen shows only text.
fn plain(notes: &str) -> String {
    let head = |l: &str| l.starts_with('#').then(|| format!("\n{}", l.trim_start_matches('#').trim_start()));
    let lines: Vec<_> = notes.lines().map(|l| head(l).unwrap_or_else(|| l.trim_end().into()).replace("**", "").replace('`', "")).collect();
    lines.join("\n").trim().to_string()
}

/// Whether the file on the disk is the one in the signed list.
pub fn intact(path: &Path, item: &Item) -> std::io::Result<bool> {
    let mut f = File::open(path)?;
    let (mut sum, mut buf) = (Sum::default(), vec![0; 1 << 16]);
    let mut len = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(len == item.len && sum.is(&item.sha256));
        }
        len += n as u64;
        sum.add(&buf[..n]);
    }
}

/// How far a download is, and the wish to end it.
#[derive(Debug, Default)]
pub struct Going {
    pub got: AtomicU64,
    pub stop: AtomicBool,
}

/// Fetches the file into `dir`. A download that broke off goes on where it stopped, also the next day; what is there in the end counts only if
/// it is the file in the signed list.
pub fn download(from: &Source, item: &Item, url: &str, dir: &Path, going: &Going) -> Result<PathBuf, Fault> {
    let disk = |e: std::io::Error| Fault::Loud(t!("The download could not be saved: {}", e));
    let (done, part) = (dir.join(&item.name), dir.join(format!("{}.part", item.name)));
    std::fs::create_dir_all(dir).map_err(disk)?;
    // Older downloads are of no use any more
    for f in std::fs::read_dir(dir).map_err(disk)?.flatten().filter(|f| ![&done, &part].contains(&&f.path())) {
        let _ = std::fs::remove_file(f.path());
    }
    if done.exists() && intact(&done, item).map_err(disk)? {
        going.got.store(item.len, Relaxed);
        return Ok(done);
    }
    let agent = from.agent();
    loop {
        let have = part.metadata().map_or(0, |m| m.len());
        if have >= item.len {
            break;
        }
        going.got.store(have, Relaxed);
        let ask = agent.get(url);
        let ask = if have > 0 { ask.header("Range", format!("bytes={have}-")) } else { ask };
        let mut r = ask.call().map_err(|e| offline(&e))?;
        // Not every server can begin in the middle
        let mut f = if r.status() == 206 { File::options().append(true).open(&part) } else { File::create(&part) }.map_err(disk)?;
        let start = if r.status() == 206 { have } else { 0 };
        let mut from = r.body_mut().as_reader();
        let (mut at, mut buf) = (start, vec![0; 1 << 16]);
        let broke = loop {
            if going.stop.load(Relaxed) {
                return Err(Fault::Quiet(String::new()));
            }
            match from.read(&mut buf) {
                Ok(0) => break None,
                Ok(n) => {
                    f.write_all(&buf[..n]).map_err(disk)?;
                    at += n as u64;
                    going.got.store(at, Relaxed);
                    if at > item.len {
                        break None; // not our file
                    }
                }
                Err(e) => break Some(e),
            }
        };
        f.sync_all().map_err(disk)?;
        if at < item.len {
            log::info!("the download stopped at {at} of {}: {broke:?}", item.len);
            // As long as something arrives it is tried again
            if at <= have {
                return Err(Fault::Quiet(t!("The download broke off. It goes on from here when you try again.").into()));
            }
        }
    }
    if !intact(&part, item).map_err(disk)? {
        let _ = std::fs::remove_file(&part);
        log::warn!("{} is not the file in the signed list", item.name);
        return Err(Fault::Loud(t!("The downloaded file is not the signed one, it was deleted. Try again.").into()));
    }
    std::fs::rename(&part, &done).map_err(disk)?;
    Ok(done)
}
