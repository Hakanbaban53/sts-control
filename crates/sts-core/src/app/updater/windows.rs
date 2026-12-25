//! Windows cannot replace a program that is running. A copy of this one waits until the app has ended, runs the installer and opens the app again.

use crate::t;
use std::path::Path;

/// The word on the command line of that copy; then the installer, the app and what the app was started with.
pub const HELPER: &str = "--after-update";

#[cfg(not(windows))]
pub fn install(_: &Path) -> Result<(), String> {
    Err(t!("This package is for another system.").into())
}

#[cfg(windows)]
pub fn install(file: &Path) -> Result<(), String> {
    use std::process::{ChildStdin, Command, Stdio};
    use std::sync::Mutex;
    /// Never written to: it closes when this process ends, however that happens, and that is what the copy waits for.
    static OPEN: Mutex<Option<ChildStdin>> = Mutex::new(None);

    let failed = |e: std::io::Error| t!("The installer could not be started: {}", e);
    let app = std::env::current_exe().map_err(failed)?;
    let copy = file.with_file_name("sts-update.exe");
    std::fs::copy(&app, &copy).map_err(failed)?;
    let mut child = Command::new(copy)
        .args([HELPER.as_ref(), file.as_os_str(), app.as_os_str()])
        .args(super::args())
        .env_remove(super::SECOND_RENDERER)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    *OPEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = child.stdin.take();
    Ok(())
}

/// The copy: `args` is what follows [`HELPER`]. The app is opened again even if the installer failed; it says then that nothing changed.
#[cfg(windows)]
pub fn after_update(mut args: impl Iterator<Item = std::ffi::OsString>) {
    use std::io::Read;
    use std::process::Command;
    let (Some(file), Some(app)) = (args.next(), args.next()) else { return };
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    // The files are free a moment after the process is gone
    std::thread::sleep(std::time::Duration::from_secs(1));
    let msi = Path::new(&file).extension().is_some_and(|e| e.eq_ignore_ascii_case("msi"));
    let mut installer = if msi {
        // The system's own, never a program of that name in another folder. It asks for the administrator itself
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut c = Command::new(Path::new(&root).join(r"System32\msiexec.exe"));
        c.arg("/i").arg(&file).args(["/passive", "/norestart"]);
        c
    } else {
        let mut c = Command::new(&file);
        c.arg("/S");
        c
    };
    let _ = installer.status();
    let _ = Command::new(app).args(args).spawn();
}
