# Steels Control: notes for agents

X/Y stepper motors and a plasma torch, controlled by a Pico 2 W. **Everything in the code is English:** names, comments, file and folder names, commands, protocol words, log lines.
Text the user sees is written in English in the code and translated to Turkish and German (`t!`, see below). `README.md`, `CHANGELOG.md` and `docs/` are for people and are in Turkish. Talk to the user in Turkish.
Overview, first install, emergency stop: `README.md`. Usage of the app and the optional boards: `docs/usage.md`. Tools per system, building every part: `docs/building.md`. Releases, signing keys, GitHub secrets: `docs/releasing.md`. Gap analysis and roadmap: `docs/gap-analysis.md`.
The old interface and the C/MicroPython firmwares were deleted. SteelsCAM is a separate project and is not changed from here.
All commands run from the repository root: `cargo sts` lists them (`crates/sts-dev`). A new workflow is added there as a command, not as a script.

## Layout
What each folder is for is in the table "Neresi ne" of `README.md`. Details that are not written there:

- `firmware/pico/`: the files added to grblHAL. Do not put its source into the repository; `build.sh` downloads it at a fixed commit.
  - `my_plugin.c`: the STS17 plugin. On hold it turns the torch off once the machine has stopped; on resume grblHAL fires it again and the job's own pierce delay is waited for.
    If the torch stays on for 4 s while idle it turns the torch off and resets (stalled stream guard). It also feeds the chip's watchdog; not while an update is on trial, because the trial uses the same watchdog.
  - `sts17_update.c`, `sts17_slots.c`, `partitions.json`: updates with two slots (only `pico2-package`; the slots are the same on both Picos). The head card's part is passed on over the serial line. `verify/`: Rust library that gives C the signature check.
  - Targets (`cargo sts firmware <target>`): `pico2` (Pico 2 and 2 W), `pico2-package` (installable with an update package), `head` and `head-package` (head card), `sim` (RP2040, for the virtual Pico). All have SD card support.
- `firmware/head-card/`: software of the head Pico, a Rust project of its own (another chip target). Only pins, the 50 µs loop and the slots (`slot.rs`); the decisions are in `sts-head`.
- `firmware/net-card/`: software of the network card (ESP32-C6, esp-hal), a Rust project of its own; `rust-toolchain.toml` picks the compiler version. Only hardware: `main` (pins, main loop), `net` (networks, accepting connections), `flash`.
  There is no simulator for the C6, so here it is only compiled. That is why everything that makes a decision goes into `sts-gate` and is tested there, in `Host` and in `sts-sim/tests/net.rs` (with the real firmware). `build.rs` puts the browser interface inside.
- `sts17_net.c`: the main Pico's end of the line to the network card: checksummed frames, USB comes first, what to do when the card falls silent. On in the `pico2` builds, off in `sim`.
- `sts-head` (`no_std`): behaviour of the head card, its update (`update.rs`) and the lines between the two boards. The head Pico and the virtual bench run the same code; the main board's side is `firmware/pico/grblhal/sts17_head.c`.
- `sim/pico/`: virtual Pico with rp2040js. `head.mjs` runs the real head card software on a second chip. `machine.mjs` drives the PIO from the virtual clock and mirrors the torch output to its input.
  Tests run one after another (`--test-concurrency=1`); the simulation is ~5 times slower than real time, so keep motions short.
- `sim/native/`: the same firmware built for a computer (grblHAL Simulator + `sts_wires.c`); the virtual bench drives it.
- `sts-gate` (`no_std`, the same code runs on the network card): `gate` turns in control and commands from the network, `auth` pairing and sessions, `web` browser, `update` updating, `hub` connection loop, `serial` frames between the two boards (C counterpart `sts17_net.c`), `lan` being found by name and handing out addresses, `keep` what is stored in flash.
- `sts-package` (`no_std`): format, signature and check of the update package. The app, the network card and the Pico use the same code. `app`: the signed list of the app's own releases, with a key of its own.
- `sts-core` (builds for every platform with the same features; only the USB serial line is missing in a browser). Folders are only for order, modules are used directly as `sts_core::job`:
  - `app/`: `desk/` (**the state of the app and everything it does**: `mod` the state itself, one file for each subject with its part of `impl Desk`: `part` the open file and the plate, `cut` starting and progress, `resume` the unfinished job,
    `card` SD, `link` connecting and control, `away` what happens while the app is not on the screen (Android), `board` settings, PIN and firmware, `ask` questions, `notes` what is said about the state), `settings` (what is kept on this device), `files`, `flash`, `lang` (languages), `lock` (operator PIN), `events` (event log, for the user), `applog` (log file, for finding faults; see below), `backup` (backup of the board settings),
    `updater/` (new versions of the app itself: `net` finding and downloading, `install` one way for each kind of package, `windows`, `android`; when it happens is in `desk/upgrade.rs`),
    `rules` (what is locked when: a single table; do not write a new condition, add an `Act` and use `can(Act::…)`).
  - `format/`: readers `essi` and `gcode`, `load`, `program`, `export` (grblHAL G-code), `uf2`.
  - `work/`: `job` (placement, resuming, frame, checks, `Plate`), `estimate`, `shop` (counters, cut chart), `journal` (unfinished job), `trail`.
  - `machine/`: `controller/` (`job` streaming, `jog`, `card` SD job and upload, `reply` what the board says, `net` control and update over the network card, `transport`), `grbl` (parsing the status), `serial`/`tcp`/`remote` (connections), `host` (`sts net-card`: the network card's twin on a computer),
    `ymodem`, `record`, `demo` (virtual machine).
  - `lang/tr.tsv`, `lang/de.tsv` (outside `src`): translations, one file per language.
- `sts-ui` (egui): draws `desk`. `app` (keys, file dialog, which page is open), `view/` (`shell`: screen layout, bars, dialogs; `machine`: machine page, during a cut without the tabs; `pages`: Settings, System; `preview`),
  `style/` (`theme`, `widgets`: card, button, switch…), `platform/` (`system`: the system's theme and language; `android`: its own main loop, which goes on without a window; `picker`: the system's file dialogs while the window goes on; `settings_file`: the settings on the disk; `web`).
- `sts-cli` (binary `sts`): one-line commands for files, update packages and the network card's twin. No screen of its own: the machine is run from `sts-ui`.
- `sts-sim`: notes in `crates/sts-sim/AGENTS.md`; a new machine model: `sim/machines/AGENTS.md`.

Good to know:
- A cut starts with `Desk::start_job`: with an SD card it is written to the card and run from there, otherwise it is sent line by line.
  A file on the card runs as it is only if this app wrote it (`export::OURS`); one from another program is read and converted, and what the preview shows is cut.
  Any line sent to the board during an SD job stops the job (grblHAL behaviour).
- `log::…!` lines go to the log file (`applog`; targets `board`: the conversation, `app`, `screen`: what the user was told). Write what someone would need who was not there. Never the pairing code, a key,
  the PIN or a Wi-Fi password, nor `{:?}` of something that holds one (`Settings`, `Me`, `Device`): `sts-core/tests/applog.rs` looks for them. Writing happens in a thread of its own, so a line costs nothing noticeable while cutting; what comes every frame still does not belong there.
- Desktop-only code is under `#[cfg(desktop)]` (`sts-ui/build.rs`).
- Arcs are repaired by `Program::repair_arcs` (`load` calls it); `program::arc_ok` is the same check as grblHAL's.

## One source of truth
Every fact has one owner. Do not write the same thing twice; use the owner, and if it is not there, add it there.

| Fact | Owner | Users |
|---|---|---|
| Pins | `firmware/pico/grblhal/my_machine_map.h` | `docs/pins/main-pico.md`, `sim/pico/machine.mjs` (rule 8) |
| Pins of the head card | `firmware/head-card/src/pins.rs` | `docs/pins/head-pico.md`, `sim/pico/head.mjs` |
| Pins and partitions of the network card | `firmware/net-card/src/main.rs`, `partitions.csv` | `docs/pins/esp32.md` |
| Behaviour of the head card, order of its faults, line format | `sts-head` | head Pico, virtual bench; C counterpart `sts17_head.c`, texts in `sts-core` `grbl::head_fault` |
| Steps/mm, speed, acceleration, travel (`$` defaults) | `firmware/pico/grblhal/sts17_defaults.h` | `demo.rs`, `estimate::MAX_RATE`; if they part ways the test `numbers_match_the_firmware_source` fails |
| How to talk to the board, how a job starts | `sts-core` `Controller` (`cut`, `sd_probe`, `stop`, `unlock`) | window, virtual bench |
| State of the machine and its name ("Cutting", "Ready") | `Controller::headline` | the window only picks its colour |
| Checks before a cut | `job::check` | window, `sts info` and `sts convert` |
| What is asked and warned before a start, where a stopped cut goes on | `Desk::start_notes`, `desk::checklist`, `Desk::continue_pending` | window |
| Title, text and button of a question ("Start cutting?") | `Desk::question` | window |
| Sentences about the state (plate, PIN, update) | `desk/notes.rs` | window |
| Whether the torch burns, from grblHAL's reports | `sts-gate` `Torch::report` | app, network card |
| Who is in control, what passes from the network, refusal texts | `sts-gate` | app, `sts net-card`, network card |
| Which button is locked when | the table in `sts-core/src/app/rules.rs` | window (`desk.can(Act::…)`) |
| Text on screen, help and output of the `sts` commands, translations | `t!("English text")` in the code, its translations in `sts-core/lang/`, one file per language | window, `sts` commands and bench window. A missing or leftover row fails `every_text_is_translated` |
| Version of the boards' package and all signing keys | `packaging/update/` | `sts-package`, `firmware/pico/build.sh` |
| Version of the app | `Cargo.toml` of the repository (`version`) | packages, updater, `release.yml` |
| Name of the app, and the same in package, file and folder names | `NAME` and `ID` in `sts-package/src/app.rs` | the Rust code; written out where Rust is not read: `packaging/`, `firmware/`, the Android manifest and Java, `release.yml`, `docs/` |
| Where the app looks for new versions | `Cargo.toml` of the repository (`repository`) | `updater::Source` |
| Names of the packages | `sts-dev/src/package.rs` | `sts package list`, which turns them into what `updater::How::key` asks for |
| Versions of the libraries used by more than one crate | `Cargo.toml` of the repository | the crates (`workspace = true`) |
| Development and build commands | `sts-dev` | README, `docs/building.md`, CI |
| Numbers shared by two boards (frame sizes, timeouts, slots) | written in C and in Rust, neither can include the other | `crates/sts-sim/tests/twins.rs` fails if one is changed alone |
| Colours and sizes | `theme::Palette`, `widgets` | all pages |
| Duty of a part in the drawing | `sim/machines/template.toml`, or the model's own file if only it needs it | `sts-sim` |
| Dimensions of the virtual bench | `sim/machines/*.toml` | `sts-sim`. Steps/mm are separate there on purpose: they are the truth of the machine, so a wrong firmware setting gives a wrong part |

The window (`sts-ui`) only draws and binds keys: on the desktop, on Android and in the browser it is the same code. Behaviour goes into `Desk` in `sts-core`.

## Rules
1. **Keep the change small:** the smallest change that does what was asked.
2. **Do not say "done" without checking.** Do not report something as run if you did not run it:
   - `cargo sts test` (formatting with `rustfmt.toml`, tests, clippy for the workspace and the boards' projects). Our C files build with `-Werror`.
   - Interface: `cargo test -p sts-ui`, `sts` commands: `cargo test -p sts-cli`. Android: `cargo check -p sts-android --target aarch64-linux-android`.
   - If the firmware changed: `cargo sts test all`. It builds the real firmware for this computer and for a virtual Pico and runs the tests with both; plain `cargo sts test` says when it skipped them.
   - Every change that affects cutting: `cargo run -p sts-sim -- --file part.mpg` (takes seconds, with the real firmware).
3. **Write a test:** parsers, converters and connections in the `sts-core` tests, firmware behaviour in `sim/pico/test/`,
   screen layout in `sts-ui/tests/ui.rs`, `sts` commands in `sts-cli/tests/commands.rs` (find things by accessible name; the name of an icon button is its tooltip). Tests run in English.
4. **Do not say "it works" about anything not tried on real hardware.** So far nothing has been tried on a real board.
5. **Do not loosen safety:**
   - The emergency stop must always cut steps and torch; on an error or alarm the job stops and the torch goes off; on a faulty line feed hold, never an automatic resume.
   - The emergency stop input is NC (a broken wire stops the machine too). STOP must stay visible in the interface at every screen size and in the locked state (a screen test checks it).
   - The torch goes off on hold. If the stream stalls it goes off after 4 s; that is why the pierce delay is at most 3.5 s (`job::MAX_PIERCE_S`).
   - On a faulty line: feed hold, then reset when `Hold:0` is seen (a reset during motion loses the position).
   - After an error grblHAL refuses G-code until an empty line comes; bytes above 0x80 and `! ? ~` are real-time commands: send only ASCII to the board.
   - If the connection breaks a job sent line by line ends with "Connection lost"; it is resumed from the journal, approaching with the torch off and piercing again. A job on the SD card goes on; the app connects again by itself and follows it (`Desk::watch_link`, `find_again`),
     but as a watcher: only the user takes control (`Remote::only_watch`).
   - A phone app behind another app or a dark screen stays connected, so the network card no longer stops the machine for it. `Desk::leave` does: motion by hand ends, a job sent line by line is paused
     and waits for "Resume", a cut that is still being written to the card does not start. Nothing on the notification may move the machine.
6. **Things that cannot be undone need approval:** commit, `git push`.
7. **Changelog:** every change the user can see goes into the section "Yayımlanmadı" of `CHANGELOG.md` (in Turkish).
8. **A pin change** is made in all places together: `my_machine_map.h` + `docs/pins/main-pico.md` + `PIN` table in `sim/pico/machine.mjs`; `sim/pico/test/pins.test.mjs` compares the lists with the firmware. `docs/pins/makine/` is the real wiring of the machine, written by hand: never regenerate it.
   SD card pins (SPI1: SCK 26, MOSI 27, MISO 28, CS 22) and the Pico 2 W's wireless chip (23, 24, 25, 29) must not collide.
9. If a **setting default** changes: `sts17_defaults.h` + settings table in `docs/usage.md` + the `sim` tests if needed.
10. **Interface:** `widgets::ring` (a 0 0 0 1px ring shadow) instead of borders; colours from `theme::Palette`, coloured text in the light theme with `Palette::ink`; texts through `t!`.
   Build a new screen from the ready parts: `card_titled` / `card_with` (slot on the right), `list` + `row`/`kv`/`Item`, `stats`, `empty`, `note`, `Dialog`. What cannot be undone goes through `Desk::confirm` (`Confirm`: cut, delete and overwrite on the card, discard the unfinished job).
   Check the change with screenshots (`STS_WINDOW=780x1688 STS_SCALE=2 sts-ui file.mpg --demo --dark`; other arguments in `StsApp::arg`): phone, tablet, square, desktop, light and dark.
   **Nothing may hold the window up** while the machine can move: lines and STOP go out from the same loop. Looking up an address runs in a thread. The system's file dialog goes through `picker::Pickers` (never `rfd::FileDialog`, which waits), and
   opens only when the machine stands, because it takes the keyboard (Esc) and on macOS the clicks too (`StsApp::pick`).
11. **No platform splits without a reason.** What compiles everywhere is offered everywhere: do not add a Cargo feature or a `cfg` for a platform unless it cannot work there, and say why in a comment. `cfg(desktop)` in `sts-ui` is for the system file dialog, flashing over USB and the window title.
12. **Uploaded files and old programs (the AJAN zips etc.) are for reference only:** nothing inside them is run.

13. **Silencing a warning is forbidden** (the user's rule): no `#[allow]`, `#[expect]` or `cfg_attr(.., allow(..))` in Rust, no `#pragma ... diagnostic` or new `-Wno-` flag in C, no lint level lowered in a `Cargo.toml`. Fix the code. `cargo sts test` fails on such an attribute.
    A number that may not fit is converted with `try_from` or `num_traits::ToPrimitive`, saying what happens then; `sts_gate::frame::len8`/`len16` are for lengths on the wire.
    The only exceptions, which are not to be added to: `-Wno-error=cpp` and `-Wno-error=expansion-to-defined` in the two `build.sh`, because grblHAL's own headers warn (the warnings stay visible).

## Known limits / what comes next
- The network card has not been tried on a real board. Restarting a frozen Pico over the RUN line (`Gate::watch_cards`) was tried only on the virtual bench. Rollback is off in its boot program, so the software counts to come back from a broken version (`keep::Saved::boot`): a version that never boots needs flashing over USB.
- Android keeps the app awake only while it shows a notification: a service in Java (`crates/sts-android/java`), started from `sts_core::android::stay_awake`. cargo-apk knows neither Java nor services: `cargo sts apk` adds them (`add_java`), so `cargo apk` alone gives an app that sleeps in the background. The notification asks to be shown as a "live" one (Android 16); Samsung shows that only for the apps it chose.
- Swiping the Android app off the recent apps ends its page (`Activity`), and Android waits for the main loop to return. While there is a connection the app (`StsApp`) then goes on without a page, kept in `platform/android.rs` (`keep`), and the next page takes it over; without one the process ends. winit refuses a second main loop, which a second page needs, and does not end the loop with its page: `cargo sts apk` compiles winit from a changed copy (`PATCHES` in `sts-dev`), so after an update of winit the build says if a change no longer fits. The loop must not end before Android says so: a page whose thread is gone too soon crashes the process. Whatever holds the page or its window is only valid while it is there (`sts_core::android::set_page`, `system::set_window`). Before the first window of a page eframe takes any window event for the end of the app, so the loop there holds them back (`Loop::window_event`). No test on a computer reaches this; on an emulator: `adb shell "am start -n com.steelscontrol.sts/android.app.NativeActivity; sleep 1; cmd uimode night yes"`, and the app must stay open.
- The Android APK is built in `release.yml` and, with `ANDROID_HOME` and `ANDROID_NDK_ROOT` set, locally; it has been run on an emulator (build for `x86_64-linux-android`; Android 14 and 16 (live notification: image 36.1, not 36.0), software rendering: too slow for the 3D view) and, without a machine, on one phone (Galaxy S23 FE: virtual machine, virtual bench). With `--bench` the virtual bench is a page of the app there (`StsApp::open_inside`), because a phone app has one window; `cargo sts dev bench inside` runs that same path on a computer. The bench's firmware for Android (`sim/native/build.sh android`) goes into the APK and runs on that phone. The USB cable on a phone goes through Android's USB service and `nusb` (`machine/serial/android.rs`): finding the board and asking for permission were run against stand-in Java classes, talking to a board was only compiled. Android asks for permission every time the cable is plugged in, and the board's firmware cannot be flashed from a phone (update packages go over the network).
- NO Wi-Fi/Bluetooth on the Picos (the user's decision, EMI cage). Remote control goes through the network card: `docs/remote-control-plan.md`.
- Fitted parts are `STS17_HEAD/SENSOR/NET` in `my_machine.h`; they are reported by `[STS17:...]` in `$I` and read with `Parts`. A missing part does not count as an error.
- Packages: `cargo sts package` (`crates/sts-dev/src/package.rs`, `packaging/`), all of them in `release.yml`, which is started by hand; `ci.yml` has only the tests. The Windows ones can be built on Linux and tried under Wine; arm64 and macOS only on GitHub.
- The updater does nothing until `keys.txt` has an `app` key and the repository is public. A copy that was not installed from a package cannot update itself. How to try it with a server of your own: `docs/releasing.md`.
- The browser connects to the machine through the network card, not over USB (Web Serial).
- Head card: the model of the plasma source and its "arc OK" output are unknown (`$456`), the motor's steps/mm are not measured. No height control by arc voltage (THC), GP26 is reserved.
- Auto squaring: the PUL wire of the 2nd X driver to GPIO18, X limits to 7 and 9; then `X_AUTO_SQUARE` and homing. The unused Z limit is GPIO24, which on a Pico 2 without Wi-Fi senses USB power: before `$21` is switched on, make sure pulling the USB cable does not count as a limit.
- The RP2350 (Pico 2) builds are only compiled, and so is the two-slot update; the virtual Pico tests use the RP2040 build.
