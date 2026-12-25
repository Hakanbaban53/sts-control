//! How this copy came onto the device, and putting a new version in its place: the way its own kind of package is installed by hand.

use crate::t;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Name of the Linux packages.
#[cfg(target_os = "linux")]
const PACKAGE: &str = "steels-plazma";
/// The word on the command line that makes the app say its version and end.
pub const SELF_CHECK: &str = "--self-check";

/// The package this copy came from. Each one is compiled everywhere, but only those of the system can be found by [`How::find`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    Apk,
    /// The image is one file, replaced as it is.
    AppImage(PathBuf),
    /// The system's package manager installs it, as administrator.
    Deb,
    Rpm,
    Arch,
    /// Windows, for one user or for all of them.
    Setup,
    Msi,
}

/// What is left to do after installing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    /// The new version is there: this one ends and opens it.
    Reopen(PathBuf),
    /// This one has to end before the rest can happen; it is opened again afterwards.
    End,
    /// The system asks the user now, and ends the app if they say yes.
    Asked,
}

impl How {
    /// The name in the signed list: `deb-x64`, `apk-arm64-bench`.
    pub fn key(&self) -> String {
        let kind = match self {
            How::Apk => "apk",
            How::AppImage(_) => "appimage",
            How::Deb => "deb",
            How::Rpm => "rpm",
            How::Arch => "arch",
            How::Setup => "setup",
            How::Msi => "msi",
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => other,
        };
        // A copy with the virtual bench must not lose it with an update
        let bench = if cfg!(target_os = "android") { option_env!("STS_BENCH").is_some() } else { crate::tcp::Tcp::bundled_bench().is_some() };
        format!("{kind}-{arch}{}", if bench { "-bench" } else { "" })
    }

    /// Asks the system who installed the running program. Takes a moment, not for the window.
    pub fn find() -> Option<Self> {
        #[cfg(target_os = "android")]
        return Some(How::Apk);
        #[cfg(windows)]
        {
            // Both installers leave a word next to the program (`packaging/desktop`)
            let word = std::fs::read_to_string(std::env::current_exe().ok()?.with_file_name("installed-by.txt")).ok()?;
            match word.trim() {
                "setup" => Some(How::Setup),
                "msi" => Some(How::Msi),
                _ => None,
            }
        }
        #[cfg(target_os = "linux")]
        {
            let exe = std::env::current_exe().ok()?;
            // Set by the image itself; an app started from another image inherits them, so the program must be inside
            if let (Some(image), Some(dir)) = (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"))
                && exe.starts_with(dir)
            {
                return Some(How::AppImage(image.into()));
            }
            // The one that owns the file, not the one that is there: a computer can have several
            let owner = |tool: &str, args: &[&str]| {
                let out = Command::new(tool).args(args).arg(&exe).output().ok().filter(|o| o.status.success())?;
                Some(String::from_utf8_lossy(&out.stdout).split([':', '\n']).next()?.trim().to_string())
            };
            let ours = |tool: &str, args: &[&str]| owner(tool, args).is_some_and(|name| name == PACKAGE);
            [(How::Arch, "pacman", &["-Qqo"][..]), (How::Deb, "dpkg-query", &["-S"]), (How::Rpm, "rpm", &["-qf", "--qf", "%{NAME}"])].into_iter().find(|(_, tool, args)| ours(tool, args)).map(|k| k.0)
        }
        #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
        None
    }

    /// The program that installs a Linux package and its options. apt and pacman also fetch what a new version needs more. rpm 6 refuses a package that is not signed the rpm way; ours is
    /// checked with our own signed list before.
    fn tool(&self) -> Option<(&'static str, &'static [&'static str])> {
        match self {
            How::Deb => Some(("/usr/bin/apt-get", &["install", "-y"])),
            How::Rpm => Some(("/usr/bin/rpm", &["-U", "--nosignature"])),
            How::Arch => Some(("/usr/bin/pacman", &["-U", "--noconfirm"])),
            _ => None,
        }
    }

    /// Why this copy cannot be replaced.
    pub fn blocked(&self) -> Option<String> {
        match self {
            How::AppImage(image) => {
                let probe = beside(image);
                let writable = std::fs::write(&probe, []).and_then(|()| std::fs::remove_file(&probe));
                writable.err().map(|e| t!("The folder of the app cannot be written to ({}). Move the file to a folder of your own.", e))
            }
            _ => None,
        }
    }
}

/// A name for a file that is to take the place of `file`, on the same disk.
fn beside(file: &Path) -> PathBuf {
    file.with_file_name(format!(".{}.new", crate::desk::file_name(file)))
}

/// Installs `file`, which was checked just before. `version`: what it has to be afterwards.
pub fn install(how: &How, file: &Path, version: &str) -> Result<After, String> {
    log::info!("installing {} ({how:?})", file.display());
    match how {
        How::Apk => super::android::install(file).map(|()| After::Asked),
        How::AppImage(image) => {
            let new = beside(image);
            replace(image, &new, file, version).inspect_err(|_| drop(std::fs::remove_file(&new)))?;
            Ok(After::Reopen(image.clone()))
        }
        How::Setup | How::Msi => super::windows::install(file).map(|()| After::End),
        How::Deb | How::Rpm | How::Arch => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let (tool, options) = how.tool().ok_or("no installer")?;
            let by_hand =
                || t!("No window for the password could be opened. The checked package can be installed in a terminal: {}", format!("sudo {tool} {} '{}'", options.join(" "), file.display()));
            // The password is asked for by the system, this app never sees it
            let out = Command::new("/usr/bin/pkexec").arg(tool).args(options).arg(file).stdin(std::process::Stdio::null()).output().map_err(|_| by_hand())?;
            match out.status.code() {
                Some(0) => {}
                Some(126) => return Err(t!("The password was not given, nothing was changed.").into()),
                Some(127) => return Err(by_hand()),
                _ => {
                    let why = String::from_utf8_lossy(&out.stderr);
                    log::warn!("{tool}: {why}");
                    return Err(t!("The package could not be installed: {}", why.trim().lines().last().unwrap_or_default().trim()));
                }
            }
            opens(&exe, version)?;
            Ok(After::Reopen(exe))
        }
    }
}

/// Nothing is touched before the new image has shown that it starts on this computer.
fn replace(image: &Path, new: &Path, file: &Path, version: &str) -> Result<(), String> {
    let disk = |e: std::io::Error| t!("The app could not be replaced: {}", e);
    std::fs::copy(file, new).map_err(disk)?;
    std::fs::set_permissions(new, std::fs::metadata(image).map_err(disk)?.permissions()).map_err(disk)?;
    std::fs::File::options().write(true).open(new).and_then(|f| f.sync_all()).map_err(disk)?;
    opens(new, version)?;
    std::fs::rename(new, image).map_err(disk)
}

/// Starts the new program with [`SELF_CHECK`]: it can be for a newer system, or damaged in a way the installer did not notice.
fn opens(exe: &Path, version: &str) -> Result<(), String> {
    let mut out = Command::new(exe).arg(SELF_CHECK).output();
    // Another thread that starts a program in this moment still holds the file that was just written
    for _ in 0..20 {
        if out.as_ref().err().is_none_or(|e| e.kind() != std::io::ErrorKind::ExecutableFileBusy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        out = Command::new(exe).arg(SELF_CHECK).output();
    }
    let said = out.map(|o| (String::from_utf8_lossy(&o.stdout).trim().to_string(), String::from_utf8_lossy(&o.stderr).trim().to_string()));
    match said {
        Ok((v, _)) if v == version => Ok(()),
        said => {
            log::warn!("{} does not start: {said:?}", exe.display());
            Err(t!("The new version does not start on this computer. The one that is open goes on working.").into())
        }
    }
}
