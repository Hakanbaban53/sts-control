//! Repository tool: `cargo sts <cmd>`. Every task is one command from the repository root; it installs what is missing, and says so when it cannot.

mod package;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, exit};
use std::time::{Duration, SystemTime};
use sts_package::app::ID;

const HELP: &str = "\
Steels Control: development commands (in the repository root)

  cargo sts dev                  opens the app; rebuilds and reopens it when the code changes
  cargo sts dev web              browser version: http://127.0.0.1:7717 (with the virtual machine)

  cargo sts dev bench            virtual bench (3D) + the app connected to it
  cargo sts dev bench only       just the virtual bench. To connect later: Connect > Virtual bench in the app
  cargo sts dev bench inside     the app with the virtual bench on a page of it, as on Android, in a phone-sized window

  cargo sts test                 formatting, tests and lints; `test all`: also with the real firmware, on this computer and on a virtual Pico
  cargo sts firmware [target]    pico2 (default) | pico2-package | head | head-package | net | sim
                                                                         -> firmware/out/
  cargo sts web                  builds the browser version                -> packaging/web/dist/
  cargo sts apk                  Android app (needs the NDK)               -> packaging/out/
  cargo sts package              every installation package for this kind of computer, the app and the web version
                                 (Linux: deb, rpm, Arch, AppImage; Windows: setup, msi)
                                                                         -> packaging/out/
  cargo sts apk --bench, package --bench   the same with the virtual bench inside: Connect > Virtual bench opens it
      with every machine model. --machines 0,1 or --machines sts17 takes only those; --machines alone lists them and asks
  cargo sts machines             the machine models and their numbers
  cargo sts completions zsh      Tab completion for these commands (or bash). In ~/.zshrc, after compinit:
                                   source <(cd /path/to/this/repository && cargo sts completions zsh)

Arguments at the end go to the program: `cargo sts dev part.mpg`.
In the bench commands they go to the bench: `cargo sts dev bench --machine sim/machines/sts17.toml`";

fn main() {
    if std::env::var_os(PATCHING).is_some() {
        compile_patched();
    }
    std::env::set_current_dir(root()).expect("repository root");
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).filter(|s| *s != "--").collect();
    match a.as_slice() {
        ["dev", "bench", "only", e @ ..] => watch(build_bench, &[("sts-bench", e)]),
        ["dev", "bench", "inside", e @ ..] => watch(|| build_fast() && cargo(&["build", "-p", "sts-sim", "--example", "inside"]), &[("examples/inside", &[&["--bench"][..], e].concat())]),
        ["dev", "bench", e @ ..] => watch(build_bench, &[("sts-bench", e), ("sts-ui", &["--bench"])]),
        ["dev", "web", e @ ..] => watch(|| web() && cargo(&["build", "-p", "sts-cli"]), &[("sts", &[&["net-card", "--demo", "--web", "packaging/web/dist"][..], e].concat())]),
        ["dev", e @ ..] => watch(|| cargo(&["build", "-p", "sts-ui"]), &[("sts-ui", e)]),
        ["test"] => finish(test()),
        ["test", "pico"] => finish(virtual_pico()),
        ["test", "all"] => finish(build_fast() && test() && firmware("sim") && virtual_pico()),
        ["firmware"] => finish(firmware("pico2")),
        ["firmware", h] => finish(firmware(h)),
        ["web"] => finish(web()),
        ["completions", shell] => completions(shell),
        ["complete", words @ ..] => complete(words).iter().for_each(|c| println!("{c}")),
        ["machines"] => print!("{}", machine_list(&machines())),
        ["apk"] => finish(apk(None)),
        ["apk", "--bench", e @ ..] => finish(apk(Some(&staged(e)))),
        ["package"] => finish(package::all(None, None)),
        ["package", "--target", target] => finish(package::all(Some(target), None)),
        ["package", "--bench", e @ ..] => {
            let chosen = staged(e);
            finish(build_fast() && package::all(None, Some(&chosen)))
        }
        [] | ["-h" | "--help"] => println!("{HELP}"),
        _ => {
            eprintln!("Unknown command: {}\n\n{HELP}", a.join(" "));
            exit(2)
        }
    }
}

// ---- Tab completion ----

/// The script only asks `cargo sts complete` what fits; other cargo commands keep cargo's own completion.
const ZSH: &str = r#"_cargo_sts() {
  if [[ ${words[2]} != sts || CURRENT -lt 3 ]]; then _cargo "$@"; return; fi
  local -a found
  found=(${(f)"$(cargo sts complete "${(@)words[3,CURRENT]}" 2>/dev/null)"})
  compadd -- $found
}
compdef _cargo_sts cargo"#;

const BASH: &str = r#"_cargo_sts() {
  if [[ ${COMP_WORDS[1]} != sts || $COMP_CWORD -lt 2 ]]; then declare -F _cargo >/dev/null && _cargo "$@"; return; fi
  mapfile -t COMPREPLY < <(cargo sts complete "${COMP_WORDS[@]:2:COMP_CWORD-1}" 2>/dev/null)
}
complete -o default -F _cargo_sts cargo"#;

fn completions(shell: &str) {
    match shell {
        "zsh" => println!("{ZSH}"),
        "bash" => println!("{BASH}"),
        _ => fail("Shell: zsh or bash"),
    }
}

/// What can stand in place of the last word, which may be half typed or empty.
fn complete(words: &[&str]) -> Vec<String> {
    let Some((typed, before)) = words.split_last() else { return Vec::new() };
    let options: &[&str] = match before {
        [] => &["dev", "test", "firmware", "web", "apk", "package", "machines", "completions"],
        ["dev"] => &["bench", "web"],
        ["dev", "bench"] => &["only", "inside"],
        ["test"] => &["all", "pico"],
        ["firmware"] => &["pico2", "pico2-package", "head", "head-package", "net", "sim"],
        ["completions"] => &["zsh", "bash"],
        ["apk" | "package"] => &["--bench"],
        ["apk" | "package", "--bench"] => &["--machines"],
        ["apk" | "package", "--bench", "--machines"] => return complete_machines(typed),
        _ => &[],
    };
    options.iter().filter(|o| o.starts_with(typed)).map(|o| o.to_string()).collect()
}

/// A list with commas: the part before the last comma stays, models already in it are not offered again.
fn complete_machines(typed: &str) -> Vec<String> {
    let (done, last) = typed.rfind(',').map_or(("", typed), |i| typed.split_at(i + 1));
    let fits = |id: &String| id.starts_with(last) && !done.split(',').any(|d| d == id);
    machines().into_iter().map(|m| m.id).filter(fits).map(|id| format!("{done}{id}")).collect()
}

// ---- Development: build, open, watch ----

/// Time given to a bench that was just opened to accept connections.
const STARTUP: Duration = Duration::from_millis(400);

/// Opens the programs; when the source changes it builds and reopens the ones that changed. Ends when one of them closes.
fn watch(build: impl Fn() -> bool, programs: &[(&str, &[&str])]) {
    let mut opened: Vec<Option<(Child, SystemTime)>> = programs.iter().map(|_| None).collect();
    loop {
        let seen = source_time();
        let ok = build();
        if ok {
            let mut renewed = false;
            for (place, (name, arg)) in opened.iter_mut().zip(programs) {
                let path = program(name);
                // The bench must also be reopened when its firmware is renewed
                let version = when(&path).max(if *name == "sts-bench" { when(&fast_firmware()) } else { SystemTime::UNIX_EPOCH });
                // If the bench was reopened, so is the app connected to it
                if !renewed && place.as_ref().is_some_and(|(_, s)| *s == version) {
                    continue;
                }
                renewed = true;
                shut_down(place);
                let c = Command::new(&path).args(*arg).spawn().unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));
                *place = Some((c, version));
                std::thread::sleep(STARTUP);
            }
        }
        if ok {
            eprintln!("— watching; saving a file rebuilds, Ctrl+C quits —");
        } else {
            let old = if opened.iter().any(Option::is_some) { " The one that is open is the previous build." } else { "" };
            eprintln!("\n\x1b[1;31m✗ BUILD FAILED\x1b[0m, the error is above.{old} Saving a file tries again, Ctrl+C quits.");
        }
        while source_time() == seen {
            std::thread::sleep(Duration::from_millis(500));
            if opened.iter_mut().flatten().any(|(c, _)| matches!(c.try_wait(), Ok(Some(_)))) {
                opened.iter_mut().for_each(shut_down);
                return;
            }
        }
    }
}

fn shut_down(c: &mut Option<(Child, SystemTime)>) {
    if let Some((mut c, _)) = c.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn source_time() -> SystemTime {
    ["Cargo.toml", "crates", "packaging/web/index.html", "sim/machines"].iter().chain(&FAST_SOURCES).map(|y| newest(Path::new(y))).max().unwrap()
}

fn newest(y: &Path) -> SystemTime {
    match std::fs::read_dir(y) {
        Ok(d) => d.flatten().map(|e| newest(&e.path())).max().unwrap_or(SystemTime::UNIX_EPOCH),
        Err(_) => when(y),
    }
}

fn when(y: &Path) -> SystemTime {
    y.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Source of the firmware that runs on a computer.
const FAST_SOURCES: [&str; 7] =
    ["firmware/pico/grblhal", "firmware/pico/verify/src", "sim/native/build.sh", "sim/native/sts_wires.c", "sim/native/sts_slots_native.c", "packaging/update", "crates/sts-package/src"];

fn fast_firmware() -> PathBuf {
    PathBuf::from(format!("sim/native/out/sts17-native{}", std::env::consts::EXE_SUFFIX))
}

/// The virtual bench runs the real firmware; it is rebuilt if its source has changed.
fn build_fast() -> bool {
    let built = when(&fast_firmware());
    if FAST_SOURCES.iter().all(|k| newest(Path::new(k)) <= built) {
        return true;
    }
    require(&["git", "cmake", "cc"]);
    script("sim/native/build.sh", &[])
}

fn build_bench() -> bool {
    build_fast() && cargo(&["build", "-p", "sts-ui", "-p", "sts-sim"])
}

// ---- One-off tasks ----

fn test() -> bool {
    // The tests in sts-sim that cut with the real firmware pass without doing anything if it is not built; an old one would be the wrong one
    let real = fast_firmware().exists();
    let ok = (!real || build_fast())
        && formatted()
        && nothing_silenced()
        && cargo(&["test", "--workspace"])
        && cargo(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
        && firmware_lints();
    if ok && !real {
        eprintln!("\nSkipped: the tests that cut with the real firmware on this computer. `cargo sts test all` builds it and runs them too.");
    }
    ok
}

/// A warning is answered in the code, never switched off: no attribute that silences a lint (AGENTS.md).
fn nothing_silenced() -> bool {
    let out = Command::new("git").args(["grep", "--untracked", "-nE", r"^\s*#!?\[(allow|expect)\(|^\s*#!?\[cfg_attr\(.*(allow|expect)\(", "--", "*.rs"]).output();
    let out = out.unwrap_or_else(|e| fail(&format!("git: {e}")));
    // git grep: 0 found, 1 nothing found
    let clean = out.status.code() == Some(1);
    if !clean {
        eprintln!("Silenced warnings are not allowed, fix the code instead:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    clean
}

/// The Rust projects of the boards: each has its own target, so they are not in the workspace.
const BOARD_CRATES: [&str; 3] = ["firmware/head-card", "firmware/net-card", "firmware/pico/verify"];

fn formatted() -> bool {
    let fix = "Formatting differs: cargo fmt --all (for a project under firmware/: with --manifest-path)";
    let ok = cargo(&["fmt", "--all", "--check"]) && BOARD_CRATES.iter().all(|c| cargo(&["fmt", "--manifest-path", &format!("{c}/Cargo.toml"), "--check"]));
    if !ok {
        eprintln!("{fix}");
    }
    ok
}

/// Clippy for the boards' software, in every variant that is built. The network card picks its compiler itself (rust-toolchain.toml).
fn firmware_lints() -> bool {
    let lint = |dir: &str, extra: &[&str]| {
        let mut c = Command::new("cargo");
        c.args(["clippy", "--release", "--target-dir"]).arg(root().join("firmware/.cache/lint")).args(extra).args(["--", "-D", "warnings"]);
        if dir == BOARD_CRATES[1] {
            c.env_remove("RUSTUP_TOOLCHAIN"); // the network card's own file decides
        }
        exec(c.current_dir(dir))
    };
    let [head, net, verify] = BOARD_CRATES;
    ["thumbv8m.main-none-eabihf", "thumbv6m-none-eabi", "thumbv8m.main-none-eabi"].iter().all(|t| rust_target(t))
        && lint(head, &["--target", "thumbv8m.main-none-eabihf", "--features", "package"])
        && lint(head, &["--target", "thumbv6m-none-eabi", "--no-default-features", "--features", "rp2040"])
        && lint(net, &[])
        && lint(verify, &["--target", "thumbv8m.main-none-eabi"])
}

fn virtual_pico() -> bool {
    require(&["npm"]);
    let npm = || {
        let mut c = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
        c.current_dir("sim/pico").env("STS", program("sts"));
        c
    };
    cargo(&["build", "-p", "sts-cli"]) && (Path::new("sim/pico/node_modules").exists() || exec(npm().arg("install"))) && exec(npm().arg("test"))
}

fn firmware(target: &str) -> bool {
    if target == "net" {
        return net_card();
    }
    require(&["git", "cmake", "arm-none-eabi-gcc"]);
    let rust = match target {
        "pico2-package" => "thumbv8m.main-none-eabi",
        "head" | "head-package" => "thumbv8m.main-none-eabihf",
        "sim" => "thumbv6m-none-eabi", // simulation of the head card
        _ => return script("firmware/pico/build.sh", &[target]),
    };
    rust_target(rust) && script("firmware/pico/build.sh", &[target])
}

/// Network card (ESP32-C6). `sts17-net.bin` goes into the update package, `sts17-net-first.bin` is flashed to an empty card over USB.
fn net_card() -> bool {
    const TARGET_DIR: &str = "firmware/.cache/net";
    let espflash = |arg: &[&str]| exec(Command::new("espflash").args(["save-image", "--chip", "esp32c6", "--flash-size", "16mb", "--partition-table", "firmware/net-card/partitions.csv"]).args(arg));
    let elf = format!("{TARGET_DIR}/riscv32imac-unknown-none-elf/release/sts-net-card");
    // The browser interface is inside the firmware. The compiler version comes from the card's own rust-toolchain.toml.
    web()
        && exec(Command::new("cargo").args(["build", "--release", "--target-dir"]).arg(root().join(TARGET_DIR)).current_dir("firmware/net-card").env_remove("RUSTUP_TOOLCHAIN"))
        && (installed("espflash") || cargo(&["install", "espflash", "--locked"]))
        && std::fs::create_dir_all("firmware/out").is_ok()
        && espflash(&[&elf, "firmware/out/sts17-net.bin"])
        && espflash(&["--merge", "--skip-padding", &elf, "firmware/out/sts17-net-first.bin"])
}

/// The wasm-bindgen tool must have the same version as the library in Cargo.lock.
fn web() -> bool {
    let locked = std::fs::read_to_string("Cargo.lock").unwrap_or_default();
    let version = locked.split_once("name = \"wasm-bindgen\"\nversion = \"").and_then(|(_, s)| s.split('"').next()).unwrap_or_else(|| fail("wasm-bindgen is not in Cargo.lock"));
    let found = Command::new("wasm-bindgen").arg("--version").output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim().ends_with(version));
    rust_target("wasm32-unknown-unknown") && (found || cargo(&["install", "wasm-bindgen-cli", "--version", version, "--locked"])) && script("packaging/web/build.sh", &[])
}

/// `bench`: the virtual bench goes into the app too, as in `package`.
fn apk(bench: Option<&Chosen>) -> bool {
    if std::env::var_os("ANDROID_HOME").is_none() || std::env::var_os("ANDROID_NDK_ROOT").is_none() {
        fail("The Android SDK and NDK are needed: install them from Android Studio > SDK Manager and set ANDROID_HOME and ANDROID_NDK_ROOT");
    }
    if !installed("javac") {
        fail("Missing tool: javac. Install a JDK, version 11 or newer");
    }
    rust_target("aarch64-linux-android")
        && (installed("cargo-apk") || cargo(&["install", "cargo-apk", "--locked"]))
        && if let Some(chosen) = bench {
            require(&["git", "cmake"]);
            let build = || {
                exec(
                    Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
                        .args(["apk", "build", "-p", "sts-android", "--release", "--features", "bench"])
                        .env("STS_MACHINES_DIR", &chosen.folder)
                        .envs(patch_winit())
                        .env("STS_BENCH", "1"), // so that an update brings one with the bench again
                )
            };
            script("sim/native/build.sh", &["android"]) && build() && add_java() && package::apk(&format!("-{}", chosen.label))
        } else {
            let _ = std::fs::remove_file("crates/sts-android/libs/arm64-v8a/libsts17-native.so"); // left by an earlier --bench
            exec(Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into())).args(["apk", "build", "-p", "sts-android", "--release"]).envs(patch_winit())) && add_java() && package::apk("")
        }
}

/// Set while cargo calls this program in place of the compiler ([`compile_patched`]).
const PATCHING: &str = "STS_PATCH_WINIT";

/// Changes to winit: the file, what is there, what goes in its place.
const PATCHES: [(&str, &str, &str); 2] = [
    ("src/event_loop.rs", "if EVENT_LOOP_CREATED.swap(true, Ordering::Relaxed) {", "if EVENT_LOOP_CREATED.swap(false, Ordering::Relaxed) {"),
    // Not sooner than this: until then Android still takes the window and the input back from the page, and crashes if its thread is gone
    ("src/platform_impl/android/mod.rs", r#"warn!("TODO: forward onDestroy notification to application");"#, "self.window_target.p.exit();"),
];

/// winit allows one main loop in the life of a process. On Android a page that was swiped away can be opened again while the app goes on for
/// its connection (`sts-ui/src/platform/android.rs`), and every page needs a main loop, which has to end when Android ends the page. So winit
/// is compiled from a copy in `target` with [`PATCHES`]. Returns what cargo needs for that.
fn patch_winit() -> Vec<(&'static str, PathBuf)> {
    let copy = root().join("target/winit-android");
    if !copy.exists() {
        // One that was compiled before without the change would be taken again
        cargo(&["clean", "--quiet", "--release", "-p", "winit", "--target", "aarch64-linux-android"]);
    }
    vec![("RUSTC_WRAPPER", std::env::current_exe().expect("own path")), (PATCHING, copy)]
}

/// In place of the compiler: arguments are the compiler and its own. Everything but winit is passed on as it is.
fn compile_patched() -> ! {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let copy = PathBuf::from(std::env::var_os(PATCHING).unwrap_or_default());
    let winit = a.windows(2).any(|w| w == ["--crate-name", "winit"]) && a.iter().any(|x| x.ends_with("-linux-android"));
    if let Some(lib) = a.iter_mut().find(|x| winit && x.ends_with("lib.rs")) {
        let from = Path::new(&*lib).parent().and_then(Path::parent).unwrap_or(Path::new("."));
        let _ = std::fs::remove_dir_all(&copy);
        copy_folder(from, &copy).unwrap_or_else(|e| fail(&format!("{}: {e}", copy.display())));
        for (file, from, to) in PATCHES {
            let file = copy.join(file);
            let code = std::fs::read_to_string(&file).unwrap_or_default();
            if code.matches(from).count() != 1 {
                let _ = std::fs::remove_dir_all(&copy);
                fail(&format!("winit has changed: this is not in {} any more (PATCHES in crates/sts-dev): {from}", file.display()));
            }
            std::fs::write(&file, code.replace(from, to)).unwrap_or_else(|e| fail(&format!("{}: {e}", file.display())));
        }
        *lib = copy.join("src/lib.rs").to_string_lossy().into_owned();
    }
    let Some((rustc, rest)) = a.split_first() else { exit(2) };
    exit(Command::new(rustc).args(rest).status().ok().and_then(|s| s.code()).unwrap_or(1))
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let there = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_folder(&e.path(), &there)?;
        } else {
            std::fs::write(&there, std::fs::read(e.path())?)?; // the originals are read-only in some set-ups
        }
    }
    Ok(())
}

/// The service that keeps the app awake has to be a Java class named in the manifest. cargo-apk knows neither, so the package is put
/// together once more from what it left in its folder, with both in it, and signed with the same key.
fn add_java() -> bool {
    let (bat, exe) = if cfg!(windows) { (".bat", ".exe") } else { ("", "") };
    let sdk = PathBuf::from(std::env::var_os("ANDROID_HOME").unwrap_or_default());
    let newest = std::fs::read_dir(sdk.join("build-tools")).ok().and_then(|d| d.flatten().map(|e| e.path()).max()).unwrap_or_else(|| fail("The Android SDK has no build-tools"));
    let tool = |name: &str, end: &str| Command::new(newest.join(format!("{name}{end}")));
    let (java, dir) = (Path::new("crates/sts-android/java"), Path::new("target/release/apk"));
    let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display())));

    let manifest = read(&dir.join("AndroidManifest.xml")).replace("</application>", &(read(&java.join("manifest.xml")) + "</application>"));
    let target = manifest.split_once("targetSdkVersion=\"").and_then(|(_, s)| s.split('"').next()).unwrap_or_else(|| fail("AndroidManifest.xml has no targetSdkVersion"));
    let android = sdk.join(format!("platforms/android-{target}/android.jar"));

    // What cargo-apk packed besides the manifest and the pictures: the libraries. Its folder can also hold older ones
    let (all, classes, full) = (dir.join("all"), dir.join("classes"), dir.join("full"));
    for d in [&all, &classes, &full] {
        let _ = std::fs::remove_dir_all(d);
        std::fs::create_dir_all(d).unwrap_or_else(|e| fail(&format!("{}: {e}", d.display())));
    }
    let packed = tool("aapt", exe).arg("list").arg(dir.join(format!("{ID}-unaligned.apk"))).output().unwrap_or_else(|e| fail(&format!("aapt: {e}")));
    for lib in String::from_utf8_lossy(&packed.stdout).lines().filter(|l| l.starts_with("lib/")) {
        let to = all.join(lib);
        let copied = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::copy(dir.join(lib), &to));
        copied.unwrap_or_else(|e| fail(&format!("{lib}: {e}")));
    }

    let ours = java.join("com/steelscontrol/sts");
    let files = |d: &Path, end: &str| -> Vec<PathBuf> { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == end)).collect() };
    // aapt knows the manifest only by this name
    let (full, loose, apk) = (full.join("AndroidManifest.xml"), dir.join(format!("{ID}-loose.apk")), dir.join(format!("{ID}.apk")));
    std::fs::write(&full, &manifest).unwrap_or_else(|e| fail(&format!("{}: {e}", full.display())));
    exec(Command::new("javac").args(["-Xlint:all", "-Werror", "--release", "11", "-cp"]).arg(&android).arg("-d").arg(&classes).args(files(&ours, "java")))
        && exec(tool("d8", bat).args(["--release", "--min-api", "26", "--lib"]).arg(&android).arg("--output").arg(&all).args(files(&classes.join("com/steelscontrol/sts"), "class")))
        && exec(tool("aapt", exe).args(["package", "-f", "-F"]).arg(&loose).arg("-M").arg(&full).arg("-I").arg(&android).args(["-S", "crates/sts-android/res"]).arg(&all))
        && exec(tool("zipalign", exe).args(["-f", "4"]).arg(&loose).arg(&apk))
        && exec(tool("apksigner", bat).args(["sign", "--ks-pass", "env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD", "--ks"]).arg(std::env::var_os("CARGO_APK_RELEASE_KEYSTORE").unwrap_or_default()).arg(&apk))
}

// ---- Machine models in a package ----

/// The models chosen for a package: a folder with their files, and the part of the file name that says which.
struct Chosen {
    folder: PathBuf,
    label: String,
}

struct Machine {
    /// File name without `.toml`.
    id: String,
    name: String,
}

/// Value of a top line `key = "value"` in a model's file.
fn value(text: &str, key: &str) -> Option<String> {
    let line = text.lines().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=')?.trim_start().strip_prefix('"'))?;
    line.split_once('"').map(|(v, _)| v.to_string())
}

fn machines() -> Vec<Machine> {
    let entries = std::fs::read_dir("sim/machines").unwrap_or_else(|e| fail(&format!("sim/machines: {e}")));
    let mut v: Vec<Machine> = entries
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_str()?.strip_suffix(".toml")?.to_string();
            let text = std::fs::read_to_string(e.path()).ok()?;
            // The common part names and the marks made on screen are not machines
            (id != "template" && !id.ends_with(".marks")).then(|| Machine { name: value(&text, "name").unwrap_or_else(|| id.clone()), id })
        })
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

fn machine_list(all: &[Machine]) -> String {
    all.iter().enumerate().map(|(i, m)| format!("  [{i}] {} ({})\n", m.name, m.id)).collect()
}

/// `0,1`, `sts17` or `ST'S 17` → positions in the list; empty text → all of them.
fn choose(all: &[Machine], text: &str) -> Result<Vec<usize>, String> {
    let mut chosen = Vec::new();
    for word in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        let found = word.parse().ok().filter(|i| *i < all.len()).or_else(|| all.iter().position(|m| m.id.eq_ignore_ascii_case(word) || m.name.eq_ignore_ascii_case(word)));
        chosen.push(found.ok_or_else(|| format!("No such machine: {word}"))?);
    }
    if chosen.is_empty() {
        return Ok((0..all.len()).collect());
    }
    chosen.sort_unstable();
    chosen.dedup();
    Ok(chosen)
}

fn ask(all: &[Machine]) -> Vec<usize> {
    loop {
        print!("{}\nWhich machines? Numbers or names with commas, Enter for all, q to cancel: ", machine_list(all));
        std::io::Write::flush(&mut std::io::stdout()).expect("stdout");
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok_and(|n| n == 0) || line.trim().eq_ignore_ascii_case("q") {
            fail("Cancelled");
        }
        match choose(all, &line) {
            Ok(v) => return v,
            Err(e) => eprintln!("{e}\n"),
        }
    }
}

/// What follows `--bench`: nothing, `--machines` or `--machines <list>`. Copies the chosen models into a folder of their own.
fn staged(arg: &[&str]) -> Chosen {
    let all = machines();
    let chosen = match arg {
        [] => (0..all.len()).collect(),
        ["--machines"] => ask(&all),
        ["--machines", list @ ..] => choose(&all, &list.join(",")).unwrap_or_else(|e| fail(&format!("{e}\n{}", machine_list(&all)))),
        _ => fail(&format!("Unknown option: {}\n\n{HELP}", arg.join(" "))),
    };
    let ids: Vec<&str> = chosen.iter().map(|&i| all[i].id.as_str()).collect();
    let label = if ids.len() == all.len() { "bench".to_string() } else { format!("bench-{}", ids.join("-")) };
    let folder = root().join("target/machines-chosen");
    let _ = std::fs::remove_dir_all(&folder);
    let done = ids.iter().try_for_each(|id| stage(&format!("{id}.toml"), &folder)).and_then(|()| std::fs::write(folder.join("chosen.txt"), ids.join("\n")));
    done.unwrap_or_else(|e| fail(&format!("sim/machines: {e}")));
    println!("Machines: {}", chosen.iter().map(|&i| all[i].name.as_str()).collect::<Vec<_>>().join(", "));
    Chosen { folder, label }
}

/// Copies a model's file, the files it builds on and its drawing.
fn stage(file: &str, folder: &Path) -> std::io::Result<()> {
    let source = Path::new("sim/machines");
    std::fs::create_dir_all(folder)?;
    let text = std::fs::read_to_string(source.join(file))?;
    std::fs::write(folder.join(file), &text)?;
    // The drawing's folder: the drawing and the parts marked in it
    if let Some(drawing) = value(&text, "file").map(PathBuf::from) {
        let dir = drawing.parent().unwrap_or(Path::new(""));
        std::fs::create_dir_all(folder.join(dir))?;
        for entry in std::fs::read_dir(source.join(dir))?.flatten().filter(|e| e.path().is_file() && !dir.as_os_str().is_empty()) {
            std::fs::copy(entry.path(), folder.join(dir).join(entry.file_name()))?;
        }
        if dir.as_os_str().is_empty() {
            std::fs::copy(source.join(&drawing), folder.join(&drawing))?;
        }
    }
    match value(&text, "base") {
        Some(base) if !folder.join(&base).exists() => stage(&base, folder),
        _ => Ok(()),
    }
}

// ---- Helpers ----

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()
}

/// The other programs are in whatever folder `cargo sts` built this one into.
fn program(name: &str) -> PathBuf {
    std::env::current_exe().unwrap().with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn cargo(arg: &[&str]) -> bool {
    exec(Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into())).args(arg))
}

/// Scripts need bash; on Windows it comes with Git.
fn script(path: &str, arg: &[&str]) -> bool {
    exec(Command::new(bash()).arg(path).args(arg))
}

/// On Windows a bare "bash" is the one of WSL in System32, which is looked at before PATH: the one of Git is taken from PATH by hand.
fn bash() -> PathBuf {
    let wsl = |folder: &PathBuf| ["system32", "windowsapps"].iter().any(|w| folder.to_string_lossy().to_lowercase().contains(w));
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let git = cfg!(windows).then(|| std::env::split_paths(&folders).filter(|f| !wsl(f)).map(|f| f.join("bash.exe")).find(|b| b.is_file())).flatten();
    git.unwrap_or_else(|| "bash".into())
}

fn exec(c: &mut Command) -> bool {
    match c.status() {
        Ok(s) => s.success(),
        Err(e) => fail(&format!("{}: {e}", c.get_program().display())),
    }
}

fn rust_target(h: &str) -> bool {
    if !installed("rustup") {
        eprintln!("rustup is missing; assuming the target {h} is installed");
        return true;
    }
    exec(Command::new("rustup").args(["-q", "target", "add", h]))
}

fn installed(p: &str) -> bool {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders).any(|y| ["", ".exe", ".cmd"].iter().any(|u| y.join(format!("{p}{u}")).is_file()))
}

/// Tools that must be installed from the system; if one is missing, prints the command that installs it and stops.
fn require(tools: &[&str]) {
    let missing: Vec<&str> = tools.iter().copied().filter(|p| !installed(p)).collect();
    if missing.is_empty() {
        return;
    }
    let arm = missing.contains(&"arm-none-eabi-gcc");
    let hint_cmd = [
        ("pacman", "sudo pacman -S --needed base-devel git cmake ninja nodejs npm alsa-lib", " arm-none-eabi-gcc arm-none-eabi-newlib"),
        ("apt", "sudo apt install build-essential git pkg-config cmake ninja-build nodejs npm libasound2-dev", " gcc-arm-none-eabi libnewlib-arm-none-eabi libstdc++-arm-none-eabi-newlib"),
        ("dnf", "sudo dnf install gcc gcc-c++ git pkgconf-pkg-config cmake ninja-build nodejs alsa-lib-devel", " arm-none-eabi-gcc-cs arm-none-eabi-gcc-cs-c++ arm-none-eabi-newlib"),
        ("brew", "brew install cmake ninja node", " && brew install --cask gcc-arm-embedded"),
    ];
    let cmd = hint_cmd.iter().find(|(p, ..)| installed(p)).map(|(_, k, a)| format!("\n  {k}{}", if arm { a } else { "" })).unwrap_or_default();
    fail(&format!("Missing tool: {}{cmd}", missing.join(", ")))
}

fn fail(reason: &str) -> ! {
    eprintln!("{reason}");
    exit(1)
}

fn finish(ok: bool) {
    exit(!ok as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_offers_what_fits() {
        assert_eq!(complete(&["ap"]), ["apk"]);
        assert_eq!(complete(&["apk", "--bench", ""]), ["--machines"]);
        assert_eq!(complete(&["firmware", "head"]), ["head", "head-package"]);
        assert!(complete(&["nothing", ""]).is_empty());
    }

    #[test]
    fn machines_are_chosen_by_number_or_name() {
        let all = [Machine { id: "a".into(), name: "A 1".into() }, Machine { id: "sts17".into(), name: "ST'S 17".into() }];
        assert_eq!(choose(&all, ""), Ok(vec![0, 1]));
        assert_eq!(choose(&all, "1"), Ok(vec![1]));
        assert_eq!(choose(&all, "st's 17, 0,sts17"), Ok(vec![0, 1]));
        assert!(choose(&all, "2").is_err());
        assert_eq!(value("x = 1\n[design]\nfile = \"sts17/a.sldasm\"\n", "file").as_deref(), Some("sts17/a.sldasm"));
    }
}
