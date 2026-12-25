# Machine models: notes for agents

Every machine in this folder is one `.toml` file; if it has a drawing, that is in a subfolder of its own. No code is written, the file appears in the list on screen by itself.

| File | Job |
|---|---|
| `new-machine.toml.example` | the start to copy |
| `cldmstr-1.toml` | explanation and default of every dimension; other models write only what differs |
| `sts17.toml`, `sts17/` | the real machine with its drawing: only the parts drawn for it, plain shapes stand in for the bought ones (motors, rails, torch, plasma source) |
| `*.local.toml`, `*.local/` | a machine whose drawing may not be published; git leaves them out. Do not give away a package built with one (`--machines` chooses) |
| `template.toml` | part names that hold for every model (motor, torch, gantry, screw) |
| `<drawing>.marks.toml` | parts marked by clicking on screen; written by the program |

## A new machine
1. Copy `new-machine.toml.example` as `<name>.toml` and put the drawing into the folder `<name>/`. A SolidWorks assembly must have been saved at least once while visible.
2. `cargo run -p sts-sim -- --machine sim/machines/<name>.toml --parts`
   - If the size in the first line is not that of the real machine, `unit_mm` is wrong; if it lies on its side, `to_right` and `up` are.
   - Add rules until the `MISSING:` line is gone. If the name holds for every machine put it into `template.toml`, if only for this one into the model's file.
   - A part that should travel with the gantry must not be listed as `Fixed`.
3. `torch_at`: where the nozzle tip is in the drawing. If it is wrong the cut looks shifted on the sheet.
4. Look: `cargo sts dev bench --machine sim/machines/<name>.toml`. Take the gantry to both ends, no part may stay behind.
5. Cut: `cargo run -p sts-sim -- --machine sim/machines/<name>.toml --file crates/sts-core/tests/fixtures/standard-reference.mpg` (exit code 0).
6. `cargo test -p sts-sim`: every model in the folder goes through the placement tests. One line in `CHANGELOG.md`.

**The drawing was updated:** copy the new assembly over the old one and repeat step 2; add a rule for a part whose name changed.
Do not write a value that was not measured as if it were certain: write "not measured" next to it.

`cargo sts apk|package --bench` puts every model here into the package (`--machines` chooses; `crates/sts-dev` `staged`): a model's file, its `base` chain and its drawing's folder.

## The real board of the same machine
The file here changes only the virtual bench. If the real machine differs from the STS17:

| Difference | Where |
|---|---|
| Steps/mm, speed, acceleration, travel | `firmware/pico/grblhal/sts17_defaults.h` |
| Pins | `my_machine_map.h` + `docs/pins/main-pico.md` + `sim/pico/machine.mjs` |
| Fitted parts | `my_machine.h` |
| Model of the update package | `sts-package` `Identity` and `sts package build --model`: a package of another model is not installed |
| Name on the network (`sts17.local`) | `sts-gate` `lan::HOST` |

There is no second real model yet: today these values are fixed for one machine. When that day comes they are split into a folder per model; do not add the abstraction before.
