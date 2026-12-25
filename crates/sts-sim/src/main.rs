//! sts-bench: the virtual bench.
//!
//!   sts-bench                               opens the 3D bench; in the app: Connect > Virtual bench
//!   sts-bench --file part.mpg               cuts without a window and prints the result (exit code 1: there is a problem)
//!   sts-bench --file part.mpg --event 5:estop      presses the emergency stop at second 5
//!   sts-bench --machine sim/machines/x.toml --parts         parts in the drawing and what the template makes of them
//!   sts-bench --recording machine.rec       plays the recording of a real machine

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use sts_core::record::Recording;
use sts_sim::bench::{Bench, Options};
use sts_sim::motor::find_firmware;
use sts_sim::run::{JobRun, Timed, exec};
use sts_sim::spec::Spec;

#[derive(Parser)]
#[command(name = "sts-bench", version, about = "Virtual bench of the Steel's Plazma ST-S")]
struct Args {
    /// Machine model (sim/machines/*.toml); CLDMSTR-1 if omitted
    #[arg(long)]
    machine: Option<PathBuf>,
    /// Firmware to try (output of sim/native/build.sh)
    #[arg(long)]
    firmware: Option<PathBuf>,
    /// Prints the parts in the drawing and what they were taken for
    #[arg(long, requires = "machine")]
    parts: bool,
    /// Without a window: cuts this file (.mpg, .cam, .nc) and prints the result
    #[arg(long, conflicts_with = "recording")]
    file: Option<PathBuf>,
    /// Machine recording to play
    #[arg(long)]
    recording: Option<PathBuf>,
    /// In a headless trial "seconds:event": estop, cable, arc, person, power, jam, hold, resume
    #[arg(long = "event", requires = "file")]
    events: Vec<Timed>,
    /// Also print the last lines of the talk with the board
    #[arg(long, requires = "file")]
    log_lines: bool,
    /// No SD card in: lines are sent one by one
    #[arg(long)]
    no_sd: bool,
    /// Head card fitted: it handles height and arc
    #[arg(long, requires = "file")]
    head: bool,
    /// Network card fitted too: the app connects to this address with Connect > Network (0.0.0.0:7717 if omitted)
    #[arg(long, conflicts_with = "file", num_args = 0..=1, default_missing_value = "0.0.0.0:7717")]
    net: Option<String>,
    /// Job zero in machine coordinates, "x,y"
    #[arg(long, default_value = "60,60", value_parser = points)]
    zero: (f64, f64),
    /// Pierce delay (s)
    #[arg(long, default_value_t = 0.5)]
    pierce: f64,
    /// Speed: 1 real time, 0 as fast as possible. 1 with a window, 0 without
    #[arg(long)]
    speed: Option<f32>,
}

fn points(s: &str) -> Result<(f64, f64), String> {
    let (x, y) = s.split_once(',').ok_or("it must be \"x,y\"")?;
    Ok((x.trim().parse().map_err(|_| "not a number")?, y.trim().parse().map_err(|_| "not a number")?))
}

fn main() -> ExitCode {
    run_app(Args::parse()).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        ExitCode::from(2)
    })
}

fn run_app(a: Args) -> Result<ExitCode, String> {
    let spec = a.machine.as_deref().map_or_else(|| Ok(Spec::preferred()), Spec::read_from)?;
    if a.parts {
        return parts(&spec);
    }
    let headless = a.file.is_some();
    if !headless {
        sts_core::lang::set(sts_core::Lang::system());
    }
    let s = Options {
        firmware: a.firmware.unwrap_or_else(find_firmware),
        // A free port so that headless trials can run side by side
        address: if headless { "127.0.0.1:0" } else { sts_core::tcp::BENCH }.into(),
        speed: a.speed.unwrap_or(if headless { 0.0 } else { 1.0 }),
        sd: !a.no_sd,
        net: a.net,
    };
    let mut t = Bench::new(spec, s)?;
    if let Some(path) = &a.recording {
        let label = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        t.play(Recording::parse(&label)?);
    }
    if let Some(path) = a.file {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let opt = sts_core::ExportOptions { pierce_s: a.pierce, ..Default::default() };
        let r = exec(&mut t, JobRun { name, bytes, opt, zero: a.zero, sd: !a.no_sd, head: a.head, events: a.events, log_lines: a.log_lines })?;
        print!("{}", r.report_text);
        return Ok(ExitCode::from(r.failed as u8));
    }
    window(t)
}

#[cfg(feature = "window")]
fn window(t: Bench) -> Result<ExitCode, String> {
    sts_sim::window::open_window(t).map(|()| ExitCode::SUCCESS)
}

#[cfg(feature = "window")]
fn parts(t: &Spec) -> Result<ExitCode, String> {
    let z = sts_sim::design::Design::read_from(t).ok_or("This model has no drawing file, the program draws it itself")??;
    print!("{}", z.report_text());
    Ok(ExitCode::SUCCESS)
}

#[cfg(not(feature = "window"))]
fn parts(_: &Spec) -> Result<ExitCode, String> {
    Err("This build cannot read drawings".into())
}

#[cfg(not(feature = "window"))]
fn window(_: Bench) -> Result<ExitCode, String> {
    Err("This build has no 3D window; try --file for a run without one".into())
}
