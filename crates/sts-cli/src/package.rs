//! `sts package`: builds and signs the update package. Signing happens on the developer's own computer;
//! GitHub only builds the unsigned package.

use crate::row;
use std::path::{Path, PathBuf};
use sts_core::t;
use sts_package::app;
use sts_package::sign::{Info, SigningKey, build, lock, new_key, sign, unlock};
use sts_package::{Hex, Manifest, Role, head_len, read, sha256, this_version};

#[derive(clap::Subcommand)]
pub enum Work {
    #[command(alias = "anahtar", about = t!("Makes a new signing key: a password-protected <name>.pem file and the line for keys.txt"))]
    Key {
        #[arg(help = "release | backup | test | app")]
        name: String,
    },
    #[command(alias = "hazirla", about = t!("Builds an unsigned package from the board firmware. Version and counter come from packaging/update/version.txt"))]
    Build {
        #[arg(long, default_value = "sts17")]
        model: String,
        #[arg(long, default_value = "r1", help = t!("Board revision"))]
        board: String,
        #[arg(long, help = t!("For machines that are sold (test if omitted)"))]
        sale: bool,
        #[arg(long, help = t!("Main Pico firmware (.bin)"))]
        main: Option<PathBuf>,
        #[arg(long, help = t!("Head Pico firmware (.bin)"))]
        head: Option<PathBuf>,
        #[arg(long, help = t!("Network card firmware (.bin)"))]
        net: Option<PathBuf>,
        #[arg(short, long, help = t!("File to write; <model>-<version>.sts if omitted"))]
        output: Option<PathBuf>,
    },
    #[command(alias = "imzala", about = t!("Signs the package with a key on this computer"))]
    Sign {
        package: PathBuf,
        #[arg(long, help = t!("The .pem file made with `sts package key`"))]
        key: PathBuf,
    },
    #[command(alias = "bilgi", about = t!("Shows what is in the package"))]
    Info { package: PathBuf },
    #[command(about = t!("Signs a release of the app: writes the list of its installation packages that the app trusts when it updates itself"))]
    List {
        #[arg(help = t!("Folder with the packages"))]
        folder: PathBuf,
        #[arg(long, help = t!("The .pem file made with `sts package key app`"))]
        key: PathBuf,
    },
}

pub fn run(work: Work) -> Result<(), String> {
    match work {
        Work::Key { name } => {
            if !["release", "backup", "test", "app"].contains(&name.as_str()) {
                return Err(t!("the key name must be release, backup, test or app").into());
            }
            let file = PathBuf::from(format!("{name}.pem"));
            if file.exists() {
                return Err(t!("{} already exists and is not overwritten", file.display()));
            }
            let p = password(t!("Password for the new key: "))?;
            if p.len() < 8 {
                return Err(t!("the password must have at least 8 characters").into());
            }
            if password(t!("Same password once more: "))? != p {
                return Err(t!("the passwords do not match").into());
            }
            let key = new_key();
            save(&file, lock(&key, &p)?.as_bytes())?;
            println!("{}", t!("Secret key: {}  (never share it or put it in the repository, keep a backup)", file.display()));
            println!("{}\n{name} {}", t!("line for packaging/update/keys.txt:"), Hex(key.verifying_key().as_bytes()));
        }
        Work::Build { model, board, sale, main, head, net, output } => {
            let (version, counter) = this_version();
            let mut parts = Vec::new();
            for (role, f) in [(Role::Main, main), (Role::Head, head), (Role::Net, net)] {
                if let Some(f) = f {
                    parts.push((role, load(&f)?));
                }
            }
            if parts.is_empty() {
                return Err(t!("firmware for at least one board is needed: --main, --head, --net").into());
            }
            let out = output.unwrap_or_else(|| format!("{model}-{version}.sts").into());
            let p = build(&Info { model, board, sale, version: version.into(), counter }, &parts)?;
            save(&out, &p)?;
            print(&p)?;
            row(t!("Written"), t!("{}  (unsigned: sts package sign)", out.display()));
        }
        Work::Sign { package, key } => {
            let mut p = load(&package)?;
            print(&p)?;
            let key = open_key(&key)?;
            sign(&mut p, &key).map_err(|e| t!("not signed: {}", format!("{e:?}")))?;
            save(&package, &p)?;
            row(t!("Signed"), Hex(key.verifying_key().as_bytes()));
        }
        Work::Info { package } => {
            print(&load(&package)?)?;
        }
        Work::List { folder, key } => list(&folder, &open_key(&key)?)?,
    }
    Ok(())
}

fn open_key(file: &Path) -> Result<SigningKey, String> {
    let pem = String::from_utf8(load(file)?).map_err(|_| t!("the key file is not text"))?;
    unlock(&pem, &password(t!("Key password: "))?).map_err(|_| t!("could not open the key: wrong password or damaged file").into())
}

/// The packages of this version (`cargo sts package`, `cargo sts apk`) in `folder`, signed together.
fn list(folder: &Path, key: &SigningKey) -> Result<(), String> {
    // Signed with another key, the release would be worth nothing to anyone who has the app
    if !app::keys().contains(&key.verifying_key()) {
        return Err(t!("packaging/update/keys.txt has no line for this key: app {}", Hex(key.verifying_key().as_bytes())));
    }
    let mut files = Vec::new();
    for e in std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(kind) = kind(&name) {
            let b = load(&e.path())?;
            files.push(app::File { kind, name, len: b.len() as u64, sha256: sha256(&b) });
        }
    }
    files.sort_by(|a, b| a.kind.cmp(&b.kind));
    if files.is_empty() {
        return Err(t!("no installation package of version {} in {}", VERSION, folder.display()));
    }
    if let Some(two) = files.windows(2).find(|w| w[0].kind == w[1].kind) {
        return Err(t!("two packages of the same kind: {} and {}", two[0].name, two[1].name));
    }
    files.iter().for_each(|f| row(&f.kind, &f.name));
    let out = folder.join(app::LIST);
    save(&out, app::sign(&app::Release { version: VERSION.into(), files }, key)?.as_bytes())?;
    row(t!("Written"), out.display());
    Ok(())
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `steels-plazma-0.2.0-linux-x64.deb` is `deb-x64`: what a copy of the app installed from it asks for (`sts_core::updater`).
/// `None` for every other file; the web version is not updated by itself.
fn kind(name: &str) -> Option<String> {
    let name = name.strip_prefix("steels-plazma-")?.strip_prefix(VERSION)?.strip_prefix('-')?;
    let ends = [("-setup.exe", "setup"), (".msi", "msi"), (".AppImage", "appimage"), (".deb", "deb"), (".rpm", "rpm"), (".pkg.tar.zst", "arch"), (".apk", "apk")];
    let (rest, kind) = ends.iter().find_map(|(end, kind)| Some((name.strip_suffix(end)?, kind)))?;
    let (_system, arch) = rest.split_once('-')?;
    Some(format!("{kind}-{arch}"))
}

fn load(f: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))
}

fn save(f: &Path, b: &[u8]) -> Result<(), String> {
    std::fs::write(f, b).map_err(|e| format!("{}: {e}", f.display()))
}

/// The password is not echoed. Scripts pass it in `STS_PASSWORD`.
fn password(ask: &str) -> Result<String, String> {
    std::env::var("STS_PASSWORD").or_else(|_| rpassword::prompt_password(ask)).map_err(|e| e.to_string())
}

fn print(p: &[u8]) -> Result<Manifest, String> {
    let m = read(p).map_err(|_| t!("not an update package"))?;
    row(t!("For machine"), format!("{} / {} ({})", m.model, m.board, if m.sale { t!("sale") } else { "test" }));
    row(t!("Version"), t!("{}  (security counter {})", m.version, m.counter));
    for part in &m.parts {
        let good = p.get(part.at..part.at + part.len as usize).is_some_and(|b| sha256(b) == part.sha256);
        row(part.role.name(), format!("{} KB{}", part.len / 1024, if good { "" } else { t!("  DAMAGED") }));
    }
    let head = head_len(p).ok().flatten().unwrap_or(0);
    row(t!("Signature"), if p[head - 64..head].iter().all(|b| *b == 0) { t!("none") } else { t!("yes") });
    Ok(m)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_name_of_a_package_says_what_it_is() {
        let kind = |end: &str| super::kind(&format!("steels-plazma-{}-{end}", super::VERSION));
        for (end, want) in [
            ("linux-x64.deb", "deb-x64"),
            ("linux-arm64.pkg.tar.zst", "arch-arm64"),
            ("linux-x64.AppImage", "appimage-x64"),
            ("windows-arm64-setup.exe", "setup-arm64"),
            ("windows-x64.msi", "msi-x64"),
            ("android-arm64-bench.apk", "apk-arm64-bench"),
        ] {
            assert_eq!(kind(end).as_deref(), Some(want), "{end}");
        }
        assert_eq!(kind("linux-x64.txt"), None);
        assert_eq!(super::kind(&format!("steels-plazma-web-{}-linux-x64.deb", super::VERSION)), None, "the web version does not update itself");
        assert_eq!(super::kind("steels-plazma-0.0.1-linux-x64.deb"), None, "left over from another version");
    }
}
