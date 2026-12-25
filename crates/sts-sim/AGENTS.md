# Virtual bench: notes for agents

Runs the real firmware (grblHAL + `my_plugin.c` + `sts17_defaults.h`, built for a computer), moves the machine from its step signals
and cuts the sheet. The app connects as it does to a real board. The firmware is not imitated; only the mechanics, the arc and the sheet are simulated.

## Try without a window first (takes seconds, short output)
```sh
cargo sts dev bench                                            # window + the app connected to it; builds the firmware if it changed. Add `only` for the bench alone
cargo run -p sts-sim -- --file part.mpg                        # exit code 0: the job finished without a problem
cargo run -p sts-sim -- --file part.mpg --event 5:estop        # events: estop cable arc person power jam hold resume
cargo run -p sts-sim -- --file part.mpg --no-sd --log-lines    # sent line by line, with the talk with the board
cargo run -p sts-sim -- --file part.mpg --head                 # head card fitted ($450=1): finds the sheet, moves once the arc has transferred
cargo sts dev bench --net                                      # network card fitted too: a phone or a second app connects with Connect > Network; code and pair button are in the window
cargo test -p sts-sim                                          # about a minute; firmware tests are skipped without the native firmware
```
Window: `cargo run --release -p sts-sim`, then Connect > Virtual bench in the app; that row shows only while this window is open (`sts-ui --bench`).
Inside the app, as on Android: `cargo sts dev bench inside` (`examples/inside.rs`). It is the same `BenchView` in `render/window.rs`; only who draws it differs.
Screenshots: `STS_WINDOW=1400x860 STS_VIEW=torch|top`. A debug build is slow with a large drawing, use `--release`.

## Files
| File | Job |
|---|---|
| `model/spec.rs` | `sim/machines/*.toml`: dimensions, inheriting with `base`, part rules |
| `physics/motor.rs` | the firmware process; serial line, wires and the network card's line are three TCP connections |
| `physics/world.rs`, `physics/sheet.rs` | steps → position, arc, cut, dropped part, events. Needs no GPU, the tests are here |
| `physics/head.rs` | head card: runs its real behaviour (`sts-head`); with `$450=1` it drives torch and height |
| `bench.rs` | puts it all together: fault buttons, USB cable, playing a machine recording |
| `run.rs` | a run without a window and its report |
| `model/design.rs`, `model/solidworks.rs` | drawing file (.sldasm, .glb) → named parts → their duties |
| `render/shape.rs` | looks of CLDMSTR-1 and the shared surroundings |
| `physics/fall.rs` | a cut part falling between the slats (looks only) |
| `render/scene.rs` | 3D drawing: reads from `World`. If nothing changed the frame is not drawn again; a mesh from a drawing is simplified while loading |
| `render/shadow.rs`, `shadow.frag` | sun and shadow map; light passes through the holes in the sheet |
| `render/sound.rs` | sounds, computed: the motors hum at the pace of their steps and make the frame ring, plus the rack, the rail, the arc, landing parts and the echo of the room; no recordings. `STEP`, `TOOTH`, `HUM`, `RUSH` and `MICROSTEPS` set what the motors sound like. Needs pkg-config and the ALSA headers to build on Linux (`libasound2-dev`, `alsa-lib`); silent without a sound device |
| `render/`: `window.rs`, `marks.rs` | window, marking parts |

three-d for 3D: it uses the same glow as the app and draws inside the egui window. Bevy was ruled out: it takes minutes to compile and wants a window of its own.

## Adding or updating a model
`sim/machines/AGENTS.md`: step by step for a new machine, an updated drawing and the real board of the same machine.

- **New firmware:** `--firmware path`, or "Firmware" in the window.
- **From the real machine:** System > Recording > "Motion recording" in the app writes a `.rec` file; play it with "Open recording" or `--recording`.

## Good to know
- The `[motor]` steps are the truth of the machine, separate from the firmware setting on purpose.
- Window texts and events go through `t!` like the app's; the report of a run without a window is English only.
- The SolidWorks format is undocumented: `solidworks.rs` reads only the display triangles. The file must have been saved in SolidWorks at least once while visible; hidden parts do not come.
- The area sensor is off in the firmware: "Someone is in the area" is only shown, the machine does not stop.
- Arc, pierce time and kerf are guesses (`[torch]`, not measured). So is the pitch of the motors (`MICROSTEPS` in `sound.rs`).
