//! `cargo sts package`: the installation packages of the app and of the web version, for the kind of system it runs on.
//!
//! The files are put together once, the way they lie on the disk after installing (`target/package/app`, `target/package/web`), and every
//! kind of package is made from the same folder. nfpm makes DEB, RPM, the Arch package and the MSI; it and the start of the AppImage are
//! downloaded at a fixed version and checked.

use crate::{Chosen, cargo, exec, fail, installed, require, web};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const OUT: &str = "packaging/out";
const APP: &str = "target/package/app";
const WEB: &str = "target/package/web";

const NFPM: &str = "https://github.com/goreleaser/nfpm/releases/download/v2.49.0/nfpm_2.49.0_";
const RUNTIME: &str = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-";
/// What is downloaded, with its SHA-256.
const TOOLS: [(&str, &str); 6] = [
    ("Linux_x86_64.tar.gz", "2afaa5ffb5e3493402e31e7c67a5a1fb42133e3f66fc315ca0051934125561c7"),
    ("Linux_arm64.tar.gz", "d4eee71839e92c68cbd3b101640bad32d2856fc551acae0635be9118e48c9d9c"),
    ("Windows_x86_64.zip", "e410472f50b580c05087acc9a8e62bbe617a9e17226aff274f207c3b1bd31c5f"),
    ("Windows_arm64.zip", "f4966da7364ed5ca4c0e5ba445e80c0443e1e2d3cfd787ecc77ef8adca13a78e"),
    ("x86_64", "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"),
    ("aarch64", "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444"),
];

/// What the packages are for.
struct Kind {
    target: String,
    system: &'static str,
    windows: bool,
    arm: bool,
    /// `-bench` or `-bench-sts17` in the file names.
    bench: String,
}

impl Kind {
    /// `steels-plazma-0.2.0-linux-x64`, before the ending.
    fn name(&self, what: &str) -> String {
        format!("{what}-{VERSION}-{}-{}{}", self.system, if self.arm { "arm64" } else { "x64" }, if what == "steels-plazma" { &self.bench } else { "" })
    }
    fn built(&self, program: &str) -> PathBuf {
        let target = std::env::var_os("CARGO_TARGET_DIR").map_or("target".into(), PathBuf::from);
        target.join(&self.target).join("release").join(if self.windows { format!("{program}.exe") } else { program.into() })
    }
}

/// `target`: another one than this computer's, e.g. `x86_64-pc-windows-gnu` to try the Windows packages on Linux. `bench`: the virtual
/// bench goes into the app's package too.
pub fn all(target: Option<&str>, bench: Option<&Chosen>) -> bool {
    let target = target.map_or_else(host, Into::into);
    let system = ["windows", "linux", "apple"].into_iter().find(|s| target.contains(s)).unwrap_or_else(|| fail(&format!("no packages for {target}")));
    let kind = Kind {
        system: if system == "apple" { "macos" } else { system },
        windows: system == "windows",
        arm: target.starts_with("aarch64"),
        bench: bench.map_or(String::new(), |b| format!("-{}", b.label)),
        target,
    };
    let extra: &[&str] = if bench.is_some() { &["-p", "sts-sim"] } else { &[] };
    if !cargo(&[&["build", "--release", "-p", "sts-ui", "-p", "sts-cli", "--target", &kind.target], extra].concat()) {
        return false;
    }
    make(OUT);
    if kind.system == "macos" {
        // Not published at the moment: there is no Mac to try it on
        let mut c = Command::new("bash");
        c.args(["packaging/desktop/macos.sh", &kind.name("steels-plazma"), VERSION]).arg(kind.built("sts-ui")).arg(kind.built("sts"));
        if bench.is_some() {
            fail("the package for macOS has no virtual bench: use `cargo sts dev bench`");
        }
        return exec(&mut c);
    }
    if !web() {
        return false;
    }
    stage_app(&kind, bench);
    stage_web(&kind);
    let done = if kind.windows { windows(&kind) } else { linux(&kind) };
    if done {
        println!("\nReady, in {OUT}:");
        let mut names: Vec<_> = fs::read_dir(OUT).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(VERSION)).collect();
        names.sort();
        names.iter().for_each(|n| println!("  {n}"));
    }
    done
}

/// The finished Android app gets the name it is published under, next to the other packages.
pub fn apk(bench: &str) -> bool {
    make(OUT);
    let name = format!("{OUT}/steels-plazma-{VERSION}-android-arm64{bench}.apk");
    fs::rename("target/release/apk/sts-plazma.apk", &name).unwrap_or_else(|e| fail(&format!("{name}: {e}")));
    println!("Ready: {name}");
    true
}

fn host() -> String {
    let rustc = Command::new("rustc").arg("-vV").output().unwrap_or_else(|e| fail(&format!("rustc: {e}")));
    String::from_utf8_lossy(&rustc.stdout).lines().find_map(|l| l.strip_prefix("host: ")).unwrap_or_default().to_string()
}

fn linux(k: &Kind) -> bool {
    require(&["mksquashfs"]);
    let packages = |what: &str, config: &str| {
        let name = k.name(what);
        [("deb", "deb"), ("rpm", "rpm"), ("archlinux", "pkg.tar.zst")].iter().all(|(packager, end)| nfpm(k, config, packager, &format!("{name}.{end}")))
    };
    packages("steels-plazma", "packaging/desktop/nfpm.yaml") && packages("steels-plazma-web", "packaging/web/nfpm.yaml") && appimage(k)
}

fn windows(k: &Kind) -> bool {
    let msi = |what: &str, config: &str| nfpm(k, config, "msi", &format!("{}.msi", k.name(what)));
    // Every program in an MSI has a version inside, the firmware of the bench has none
    (!k.bench.is_empty() || msi("steels-plazma", "packaging/desktop/nfpm.yaml"))
        && msi("steels-plazma-web", "packaging/web/nfpm.yaml")
        && setup(k, "steels-plazma", "Steels Plazma", APP, "Steels-Plazma.exe", "")
        && setup(k, "steels-plazma-web", "Steels Plazma Web", WEB, "sts.exe", "net-card --listen 0.0.0.0:7717 --web web")
}

// ---- The files ----

fn stage_app(k: &Kind, bench: Option<&Chosen>) {
    let _ = fs::remove_dir_all(APP);
    let (programs, app) = if k.windows { (APP.to_string(), "Steels-Plazma.exe") } else { (format!("{APP}/usr/lib/steels-plazma"), "steels-plazma") };
    put(&k.built("sts-ui"), &format!("{programs}/{app}"));
    put(&k.built("sts"), &format!("{programs}/{}", if k.windows { "sts.exe" } else { "sts" }));
    if let Some(chosen) = bench {
        // The bench goes next to the app, which finds it there (sts-core Tcp::bundled_bench)
        for program in [k.built("sts-bench"), crate::fast_firmware()] {
            put(&program, &format!("{programs}/{}", program.file_name().unwrap_or_default().to_string_lossy()));
        }
        put_all(&chosen.folder, Path::new(&programs).join("machines").as_path());
    }
    put_licenses(APP, k.windows, "steels-plazma");
    if k.windows {
        put(Path::new("packaging/desktop/icon.ico"), &format!("{APP}/icon.ico"));
    } else {
        put(Path::new("packaging/desktop/sts-plazma.desktop"), &format!("{APP}/usr/share/applications/sts-plazma.desktop"));
        put(Path::new("crates/sts-ui/assets/icon.png"), &format!("{APP}/usr/share/icons/hicolor/256x256/apps/sts-plazma.png"));
        put(Path::new("packaging/desktop/60-sts17.rules"), &format!("{APP}/usr/lib/udev/rules.d/60-sts17.rules"));
    }
}

fn stage_web(k: &Kind) {
    let _ = fs::remove_dir_all(WEB);
    let (program, pages) = if k.windows { (format!("{WEB}/sts.exe"), format!("{WEB}/web")) } else { (format!("{WEB}/usr/lib/steels-plazma-web/sts"), format!("{WEB}/usr/share/steels-plazma-web")) };
    put_licenses(WEB, k.windows, "steels-plazma-web");
    put(&k.built("sts"), &program);
    put_all(Path::new("packaging/web/dist"), Path::new(&pages));
    if k.windows {
        put(Path::new("packaging/desktop/icon.ico"), &format!("{WEB}/icon.ico"));
    } else {
        put(Path::new("packaging/web/steels-plazma-web"), &format!("{WEB}/usr/bin/steels-plazma-web"));
    }
}

fn put_licenses(stage: &str, windows: bool, package: &str) {
    let dir = if windows { stage.to_string() } else { format!("{stage}/usr/share/licenses/{package}") };
    for f in ["LICENSE", "THIRD-PARTY.md", "crates/sts-ui/assets/LICENSE-Inter.txt"] {
        let name = Path::new(f).file_name().unwrap_or_default().to_string_lossy();
        put(Path::new(f), &format!("{dir}/{}", if name == "LICENSE" { "LICENSE.txt" } else { &name }));
    }
}

fn make(dir: impl AsRef<Path>) {
    let dir = dir.as_ref();
    fs::create_dir_all(dir).unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())));
}

/// Copies a file; the folders above it are made.
fn put(from: &Path, to: &str) {
    if let Some(d) = Path::new(to).parent() {
        make(d);
    }
    fs::copy(from, to).unwrap_or_else(|e| fail(&format!("{}: {e}", from.display())));
    // Git on Windows and an unpacked archive forget which files are programs; everything else is only read
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let start = fs::read(to).unwrap_or_default();
        let runs = start.starts_with(b"\x7fELF") || start.starts_with(b"#!");
        let _ = fs::set_permissions(to, fs::Permissions::from_mode(if runs { 0o755 } else { 0o644 }));
    }
}

fn put_all(from: &Path, to: &Path) {
    for e in fs::read_dir(from).unwrap_or_else(|e| fail(&format!("{}: {e}", from.display()))).flatten() {
        let to = to.join(e.file_name());
        if e.path().is_dir() { put_all(&e.path(), &to) } else { put(&e.path(), &to.to_string_lossy()) }
    }
}

// ---- The packages ----

fn nfpm(k: &Kind, config: &str, packager: &str, name: &str) -> bool {
    let host = match (cfg!(windows), cfg!(target_arch = "aarch64")) {
        (false, false) => TOOLS[0],
        (false, true) => TOOLS[1],
        (true, false) => TOOLS[2],
        (true, true) => TOOLS[3],
    };
    let packed = fetch(NFPM, host);
    let dir = packed.with_extension("d");
    let tool = dir.join(format!("nfpm{}", std::env::consts::EXE_SUFFIX));
    if !tool.exists() {
        make(&dir);
        // Windows has its own tar, which reads zip too; the one of Git does not
        let tar = std::env::var_os("SystemRoot").map(|r| Path::new(&r).join(r"System32\tar.exe")).filter(|t| t.exists()).unwrap_or("tar".into());
        if !exec(Command::new(tar).arg("-xf").arg(&packed).arg("-C").arg(&dir)) {
            return false;
        }
    }
    // pacman knows no "-" in a version: 0.2.0beta.1 comes before 0.2.0 there too
    let version = if packager == "archlinux" { VERSION.replace('-', "") } else { VERSION.into() };
    exec(Command::new(tool).args(["package", "-f", config, "-p", packager, "--target", &format!("{OUT}/{name}")]).env("VERSION", version).env("ARCH", if k.arm { "arm64" } else { "amd64" }))
}

/// An AppImage is a small program with the files behind it, packed. It opens them as a folder and starts `AppRun` in it.
fn appimage(k: &Kind) -> bool {
    let runtime = fetch(RUNTIME, TOOLS[if k.arm { 5 } else { 4 }]);
    let dir = "target/package/AppDir";
    let _ = fs::remove_dir_all(dir);
    put_all(Path::new(APP), Path::new(dir));
    put(Path::new("packaging/desktop/sts-plazma.desktop"), &format!("{dir}/sts-plazma.desktop"));
    put(Path::new("crates/sts-ui/assets/icon.png"), &format!("{dir}/sts-plazma.png"));
    put(Path::new("crates/sts-ui/assets/icon.png"), &format!("{dir}/.DirIcon"));
    #[cfg(unix)]
    std::os::unix::fs::symlink("usr/lib/steels-plazma/steels-plazma", format!("{dir}/AppRun")).unwrap_or_else(|e| fail(&format!("AppRun: {e}")));
    let (packed, image) = ("target/package/app.squashfs", format!("{OUT}/{}.AppImage", k.name("steels-plazma")));
    let done = exec(Command::new("mksquashfs").args([dir, packed, "-root-owned", "-noappend", "-quiet", "-no-progress", "-comp", "zstd"]));
    let whole = fs::read(runtime).and_then(|mut b| {
        b.extend(fs::read(packed)?);
        fs::write(&image, b)
    });
    whole.unwrap_or_else(|e| fail(&format!("{image}: {e}")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&image, fs::Permissions::from_mode(0o755));
    }
    done
}

fn setup(k: &Kind, what: &str, title: &str, files: &str, exe: &str, params: &str) -> bool {
    let beside = Path::new(r"C:\Program Files (x86)\NSIS\makensis.exe");
    let tool = if beside.exists() { beside } else { Path::new("makensis") };
    if tool != beside && !installed("makensis") {
        fail("Missing tool: makensis (NSIS). Windows: nsis.sourceforge.io or `choco install nsis`; Linux: package `nsis`");
    }
    let root = std::env::current_dir().unwrap_or_else(|e| fail(&format!("{e}")));
    let list = root.join("target/package/uninstall.nsh");
    let removed = fs::File::create(&list).and_then(|mut f| remove_lines(Path::new(files), "$INSTDIR", &mut f));
    removed.unwrap_or_else(|e| fail(&format!("{}: {e}", list.display())));
    let define = |name: &str, value: &str| format!("-D{name}={value}");
    let at = |p: &Path| p.to_string_lossy().into_owned();
    exec(
        Command::new(tool)
            .args(["-V2", "-WX"])
            .args([define("TITLE", title), define("EXE", exe), define("VERSION", VERSION), define("PARAMS", params)])
            .args([define("FILES", &at(&root.join(files))), define("LIST", &at(&list)), define("OUT", &at(&root.join(OUT).join(format!("{}-setup.exe", k.name(what)))))])
            .arg("packaging/desktop/setup.nsi"),
    )
}

/// The uninstaller removes what was installed and nothing else.
fn remove_lines(dir: &Path, at: &str, out: &mut impl Write) -> std::io::Result<()> {
    for e in fs::read_dir(dir)?.flatten() {
        let there = format!(r"{at}\{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            remove_lines(&e.path(), &there, out)?;
            writeln!(out, "RMDir \"{there}\"")?;
        } else {
            writeln!(out, "Delete \"{there}\"")?;
        }
    }
    Ok(())
}

/// Downloads a tool once, into `target/tools`.
fn fetch(base: &str, (name, sum): (&str, &str)) -> PathBuf {
    let file = PathBuf::from(format!("target/tools/{}{name}", if base == RUNTIME { "appimage-" } else { "nfpm-" }));
    let good = |f: &Path| fs::read(f).is_ok_and(|b| sts_package::Hex(&sts_package::sha256(&b)).to_string() == sum);
    if !good(&file) {
        make("target/tools");
        require(&["curl"]);
        let got = exec(Command::new("curl").args(["-fsSL", "--retry", "3", "-o"]).arg(&file).arg(format!("{base}{name}")));
        if !got || !good(&file) {
            let _ = fs::remove_file(&file);
            fail(&format!("{base}{name} could not be downloaded, or it is not the file it was"));
        }
    }
    file
}
