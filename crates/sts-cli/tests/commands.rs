//! File commands: the language option works everywhere, a file with a problem ends with an error code.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};

const MPG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../sts-core/tests/fixtures/feed-bevel.mpg");

fn sts(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sts")).args(args).output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn language_works_before_and_after_the_command() {
    for args in [["--lang", "en", "info", MPG], ["info", MPG, "--lang", "en"]] {
        let o = sts(&args);
        assert!(o.status.success() && out(&o).contains("Time  "), "{args:?}: {}", out(&o));
    }
    assert!(out(&sts(&["--lang=de", "--help"])).contains("Sprache"));
    assert!(out(&sts(&["--lang=tr", "--help"])).contains("Dil: tr"));
    assert_eq!(sts(&["--lang", "xx", "info", MPG]).status.code(), Some(2));
}

#[test]
fn a_file_that_cannot_be_cut_is_an_error() {
    let not_a_cut = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    assert_eq!(sts(&["--lang", "tr", "info", not_a_cut]).status.code(), Some(1));
    assert!(sts(&["convert", not_a_cut]).stdout.is_empty());
    let o = sts(&["convert", MPG, "--pierce", "9"]);
    assert!(!o.status.success() && o.stdout.is_empty(), "a pierce time the firmware would cut short must not be written");
}

#[test]
fn without_a_command_it_prints_the_help() {
    let o = sts(&["--lang", "en"]);
    let help = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success() && help.contains("Usage: sts") && help.contains("convert"), "{help}");
}

#[test]
fn convert_says_what_info_says() {
    let part = std::env::temp_dir().join(format!("sts-crosses-zero-{}.nc", std::process::id()));
    std::fs::write(&part, "G21 G90\nG0 X-50 Y-20\nM3\nG1 X50 Y-20 F1000\nM5\nM30\n").unwrap();
    let file = part.to_str().unwrap();
    let info = out(&sts(&["--lang", "en", "info", file]));
    let caution = info.lines().find(|l| l.starts_with("Caution")).expect(&info);
    let o = sts(&["--lang", "en", "convert", file]);
    std::fs::remove_file(&part).unwrap();
    assert!(o.status.success() && out(&o).contains("G1") && !out(&o).contains("Caution"), "{}", out(&o));
    assert!(String::from_utf8_lossy(&o.stderr).contains(caution), "{caution}");
}

/// What is typed reaches the commands while the network card's twin runs. The paired devices come from its file.
#[test]
fn net_card_lists_and_removes_devices() {
    use sts_core::{Device, auth};
    let dir = std::env::temp_dir().join(format!("sts-net-card-{}", std::process::id()));
    // Where each system keeps the app's data (`sts_core::data_dir`)
    let file = dir.join(if cfg!(target_os = "macos") { "Library/Application Support" } else { "" }).join(sts_core::ID).join("net-card.bin");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let phone = Device { id: [1; 8], key: [2; 32], name: "Phone".into() };
    std::fs::write(&file, [&[7; 10][..], &auth::pack(&[phone])].concat()).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_sts"))
        .args(["--lang", "en", "net-card", "--demo", "--listen", "127.0.0.1:0"])
        .envs(["XDG_DATA_HOME", "HOME", "APPDATA"].map(|k| (k, &dir)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut keys = c.stdin.take().unwrap();
    let mut lines = BufReader::new(c.stdout.take().unwrap()).lines().map_while(Result::ok);
    for (typed, answer) in
        [("list", "  1  Phone  (not connected)"), ("remove 1", "Removed: Phone"), ("list", "No paired devices."), ("what", "Commands: "), ("", "devices connected: 0, control: free, pairing open")]
    {
        writeln!(keys, "{typed}").unwrap();
        assert!(lines.any(|l| l.starts_with(answer)), "{typed:?}: no {answer:?}");
    }
    c.kill().unwrap();
    c.wait().unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), [7; 10], "the device is gone from the file too, the code stays");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A release signed with a key that the app does not know would be refused by everyone who has the app: it is not made.
#[test]
fn a_release_is_signed_only_with_a_key_the_app_knows() {
    let folder = std::env::temp_dir().join(format!("sts-list-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let sts = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_sts")).args(["--lang", "en"]).args(args).current_dir(&folder).env("STS_PASSWORD", "only for this test").output().unwrap();
    let made = out(&sts(&["package", "key", "app"]));
    let line = made.lines().find(|l| l.starts_with("app ")).unwrap_or_else(|| panic!("no line for keys.txt: {made}"));
    assert!(folder.join("app.pem").exists());
    let o = sts(&["package", "list", ".", "--key", "app.pem"]);
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains(line), "{o:?}");
    assert!(!folder.join(sts_core::sts_package::app::LIST).exists());
    std::fs::remove_dir_all(&folder).unwrap();
}
