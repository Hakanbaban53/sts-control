// Behaviour tests of the grblHAL STS17 firmware on a virtual Pico (rp2040js).
// First: firmware/pico/build.sh sim   Run: cargo sts test pico
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Machine, PIN, STEPS_PER_MM } from '../machine.mjs';

const HEX = new URL('../../../firmware/out/sts17-sim.hex', import.meta.url).pathname;
if (!existsSync(HEX)) throw new Error(`${HEX} is missing: run "firmware/pico/build.sh sim" first`);

after(() => setImmediate(() => process.exit(process.exitCode ?? 0))); // rp2040js keeps the event loop open

function boot({ estopPressed = false } = {}) {
  const m = new Machine(HEX);
  if (estopPressed) m.setInput(PIN.ESTOP, true);
  m.run(1200);
  return m;
}
const mpos = (s) => s.match(/MPos:([-\d.]+),([-\d.]+)/).slice(1).map(Number);
// grblHAL computes the position from the number of steps: 12.5 mm = 3390 steps = 12.5006 mm. A difference below one step is accepted.
function assertAt(st, [x, y]) {
  const [mx, my] = mpos(st);
  assert.ok(Math.abs(mx - x) <= 1 / STEPS_PER_MM.x + 5e-4, `X ${mx} ≠ ${x}`);
  assert.ok(Math.abs(my - y) <= 1 / STEPS_PER_MM.y + 5e-4, `Y ${my} ≠ ${y}`);
}

test('start-up: board name, measured settings, idle', () => {
  const m = boot();
  assert.match(m.command('$I'), /\[BOARD:Steel's Plazma ST-S \(STS17\)\]/);
  // Fitted parts: with none of them fitted the machine is still idle and usable (below)
  assert.match(m.command('$I'), /\[STS17:HEAD:0\|SENSOR:0\|NET:0\|ESTOP:10\]/);
  const s = m.command('$$');
  assert.match(s, /\$100=271\.186/);
  assert.match(s, /\$101=263\.157/);
  assert.match(s, /\$120=1000\.000/);
  assert.match(m.status(), /^<Idle/);
  assert.equal(m.torchOn(), false, 'the torch must start off');
  // Driver enable is active low: the motors hold at start-up ($1=255)
  assert.equal(m.pinOut(PIN.X_EN), false);
  assert.equal(m.pinOut(PIN.X2_EN), false);
  assert.equal(m.pinOut(PIN.Y_EN), false);
});

test('step accuracy: measured steps per mm, X2 the same steps in the opposite direction', () => {
  const m = boot();
  assert.deepEqual(m.stream(['G21 G90', 'G1 X20 Y-10 F3000', 'G1 X12.5 Y4']), []);
  const st = m.waitIdle();
  assertAt(st, [12.5, 4]);
  assert.equal(m.steps.x, Math.round(12.5 * STEPS_PER_MM.x));
  assert.equal(m.steps.y, Math.round(4 * STEPS_PER_MM.y));
  assert.equal(m.pulses.x, Math.round(20 * STEPS_PER_MM.x) + Math.round(20 * STEPS_PER_MM.x) - Math.round(12.5 * STEPS_PER_MM.x));
  assert.equal(m.pulses.x2, m.pulses.x, 'the X2 step pin must pulse as often as X');
  assert.equal(m.steps.x2, m.steps.x, 'the X2 direction must be the opposite of X (mirrored motor)');
  assert.equal(m.x2DirMismatch, 0);
  const width = Math.min(...m.pulseHighNs) / 1000;
  assert.ok(width >= 4.5 && width <= 8, `step pulse ${width} µs`);
  assert.ok(m.minStepPeriodNs.x >= 1e9 / 20000, 'X must stay below the 20 kHz limit');
});

test('torch: M3 on, M5 off, in the right order relative to motion', () => {
  const m = boot();
  m.logSteps = true;
  assert.deepEqual(m.stream(['G21 G90', 'M3 S1', 'G4 P0.2', 'G1 X5 F2000', 'M5']), []);
  m.waitIdle();
  assert.equal(m.torchOn(), false);
  assert.equal(m.torchLog.length, 2);
  const [[onAt], [offAt]] = m.torchLog;
  const first = m.stepLog[0][0], last = m.stepLog.at(-1)[0];
  assert.ok(onAt < first, 'the torch must fire before the motion');
  assert.ok(first - onAt >= 0.19e9, 'the pierce delay of G4 P0.2 must be applied');
  assert.ok(offAt >= last, 'the torch must not go off before the cut ends');
});

test('EMERGENCY STOP during motion: steps and torch are cut at once, and it stays locked', () => {
  const m = boot();
  m.stream(['G21 G90', 'M3 S1', 'G1 X100 F3000']);
  m.run(400);
  assert.ok(m.pulses.x > 1000, 'the motion should have started');
  assert.equal(m.torchOn(), true);
  const pressedAt = m.clock.nanos;
  const pulsesAtPress = m.pulses.x;
  m.setInput(PIN.ESTOP, true);              // The NC button opened
  m.run(50);
  const lastStep = m.lastStepNs.x;
  const torchOff = m.torchLog.find(([t, on]) => !on && t >= pressedAt);
  assert.ok(torchOff, 'the torch must go off');
  assert.ok((torchOff[0] - pressedAt) / 1e6 < 1, `the torch went off after ${(torchOff[0] - pressedAt) / 1e6} ms`);
  assert.ok((lastStep - pressedAt) / 1e6 < 1, `last step ${(lastStep - pressedAt) / 1e6} ms after the press`);
  assert.ok(m.pulses.x - pulsesAtPress < 20, `${m.pulses.x - pulsesAtPress} steps after the press`);
  m.run(300);
  const frozen = m.pulses.x;
  assert.match(m.status(), /^<Alarm/);
  // While the button is pressed no motion is accepted.
  m.command('$X');
  m.command('G1 X0 F3000');
  m.run(300);
  assert.equal(m.pulses.x, frozen, 'no motion while the emergency stop is pressed');
  assert.equal(m.torchOn(), false);
  // It does not clear by itself even when the button is released: a reset + $X is needed.
  m.setInput(PIN.ESTOP, false);
  m.run(100);
  assert.match(m.status(), /^<Alarm/);
  m.realtime(0x18);
  m.run(300);
  m.command('$X');
  assert.match(m.status(), /^<Idle/);
});

test('start-up with the emergency stop pressed: waits in alarm', () => {
  const m = boot({ estopPressed: true });
  assert.match(m.status(), /^<Alarm/);
  m.command('G1 X5 F1000');
  m.run(300);
  assert.equal(m.pulses.x, 0);
});

test('feed hold (!) slows down and stops, resume (~) finishes from where it stopped', () => {
  const m = boot();
  m.stream(['G21 G90', 'G1 X30 F3000']);
  m.run(250);
  m.realtime(0x21); // !
  m.run(400);
  assert.match(m.status(), /^<Hold/);
  const held = m.pulses.x;
  m.run(200);
  assert.equal(m.pulses.x, held, 'no steps may come during a hold');
  m.realtime(0x7e); // ~
  const st = m.waitIdle();
  assertAt(st, [30, 0]);
  assert.equal(m.steps.x, Math.round(30 * STEPS_PER_MM.x), 'no steps may be lost');
});

test('the torch goes off on hold, fires again on resume, and the job ends without losing steps', () => {
  const m = boot();
  assert.match(m.command('$I'), /STS17 torch-off-on-hold/);
  m.write('G21 G90\nM3 S1\nG1 X30 F3000\nM5\n'); // stream() waits for the synchronous "ok" of M5, here we do not
  m.run(300);
  assert.equal(m.torchOn(), true, 'the torch must burn during the cut');
  m.realtime(0x21); // ! (the hold button on the board leads to the same state)
  m.run(400);
  assert.match(m.status(), /^<Hold:0/);
  assert.equal(m.torchOn(), false, 'the torch must go off on hold');
  const held = m.pulses.x;
  m.run(200);
  assert.equal(m.pulses.x, held);
  m.realtime(0x7e); // ~
  m.run(150);
  assert.equal(m.torchOn(), true, 'the torch must fire again on resume');
  const st = m.waitIdle();
  assertAt(st, [30, 0]);
  assert.equal(m.steps.x, Math.round(30 * STEPS_PER_MM.x), 'no steps may be lost');
  assert.equal(m.torchOn(), false, 'torch off after M5');
});

test('if the stream stalls (connection lost) the torch goes off after 4 s and the machine is reset', () => {
  const m = boot();
  const start = m.rx.length;
  m.write('M3 S1\n'); // no line follows: the interface dropped off
  m.run(2000);
  assert.equal(m.torchOn(), true, 'the torch burns until the 4 s are up');
  m.run(2600);
  assert.equal(m.torchOn(), false, 'a torch burning without motion must go off');
  assert.match(m.rx.slice(start), /STS17: torch off, no motion/);
  m.run(300);
  assert.match(m.status(), /^<Idle/, 'a reset without motion causes no alarm');
  m.write('G1 X2 F1000\n'); // the parser must have forgotten M3: the motion is without the torch
  m.run(400);
  assert.equal(m.torchOn(), false);
});

test('if the software freezes the watchdog restarts the board: after 2 s with the torch burning, 8 s with it off', () => {
  const bite = (m) => {
    let at = null;
    m.dog.onWatchdogTrigger = () => { at ??= m.nowMs; m.dog.alarm.enable = false; }; // the real chip resets here
    m.freeze();
    const t0 = m.nowMs;
    m.run(9000, () => at !== null);
    return at - t0;
  };
  const m = boot();
  m.stream(['M3', 'G4 P0.2']);
  m.write('G1 X100 F1500\n');
  m.run(300);
  assert.equal(m.torchOn(), true);
  const ms = bite(m);
  assert.ok(ms > 1500 && ms <= 2050, `with the torch burning ${ms} ms`);

  // Start-up after the bite: torch off, the cause is reported once
  const again = new Machine(HEX);
  again.dog.reason = 1;
  again.dog.scratchData.set(m.dog.scratchData);
  again.run(1200);
  assert.equal(again.torchOn(), false);
  assert.match(again.command('$I'), /STS17: card was frozen, restarted/);
  assert.doesNotMatch(again.command('$I'), /frozen/);
  const idle = bite(again);
  assert.ok(idle > 7000 && idle <= 8050, `idle ${idle} ms`);
});

test('the watchdog leaves a working machine alone: it is fed while idle, cutting, on hold and in emergency stop', () => {
  const m = boot();
  assert.doesNotMatch(m.command('$I'), /frozen/);
  const fed = (state, limitMs) => {
    m.run(300);
    assert.match(m.status(), state);
    const left = m.dog.timer.counter / 2000; // on the RP2040 the counter runs at twice the µs
    assert.ok(left > limitMs - 50 && left <= limitMs, `${state}: ${left} ms left`);
  };
  fed(/^<Idle/, 8000);
  m.stream(['M3', 'G4 P0.2']);
  m.write('G1 X100 F1500\n');
  fed(/^<Run/, 2000);
  m.realtime(0x21); // !
  fed(/^<Hold/, 8000);
  m.setInput(PIN.ESTOP, true);
  fed(/^<Alarm/, 8000);
});

test('the torch does not go off when the pierce delay (G4) is shorter than the guard time', () => {
  const m = boot();
  assert.deepEqual(m.stream(['G21 G90', 'M3 S1', 'G4 P2.5', 'G1 X5 F2000', 'M5']), []);
  m.waitIdle();
  assert.equal(m.torchLog.filter(([, on]) => on).length, 1, 'it fires once and does not go off in between');
  assertAt(m.status(), [5, 0]);
});

test('a soft reset (Ctrl-X) cuts motion and torch', () => {
  const m = boot();
  m.stream(['G21 G90', 'M3 S1', 'G1 X100 F3000']);
  m.run(300);
  m.realtime(0x18);
  m.run(100);
  const p = m.pulses.x;
  m.run(300);
  assert.equal(m.pulses.x, p);
  assert.equal(m.torchOn(), false);
});

// End to end: ESSI file from SteelsCAM → sts convert → virtual Pico. First: cargo build -p sts-cli
const STS = process.env.STS ?? new URL('../../../target/debug/sts', import.meta.url).pathname;
const MPG = new URL('../../../crates/sts-core/tests/fixtures/standard-reference.mpg', import.meta.url).pathname;
test('after a faulty line: reset once held and stopped keeps the position, gives no alarm, and the torch goes off', () => {
  const m = boot();
  m.command('G21 G90');
  m.write('M3 S1\nG1 X20 F1500\nG1 X40\n');
  m.run(600);
  m.realtime(0x21); // the interface holds on a faulty line
  m.run(500);
  const held = m.status();
  assert.match(held, /^<Hold:0/);
  m.realtime(0x18); // reset on seeing Hold:0
  m.run(400);
  const st = m.status();
  assert.match(st, /^<Idle/, st);
  assert.deepEqual(mpos(st), mpos(held));
  assert.equal(m.torchOn(), false);
  assert.match(m.command('G0 X0 Y0'), /ok/);
});

test('rounded MPG arcs are not refused; an empty line clears a single wrong line', { skip: !existsSync(STS) && 'sts has not been built' }, () => {
  const m = boot();
  assert.match(m.command('G2 X10 Y0.05 I5 J1 F1000'), /error:33/, 'a broken arc is refused');
  assert.match(m.command('G0 X1'), /error:33/, 'no G-code is accepted until the error is cleared');
  assert.match(m.command(''), /ok/);
  const dir = mkdtempSync(join(tmpdir(), 'sts-'));
  const mpg = join(dir, 'arc.mpg');
  // arcs rounded to 1/10 mm: r 5, 2, 7.3 mm
  writeFileSync(mpg, '39\n4000\n5\n+100+100\n6\n7\n-40+2-23-45+\n8\n5\n+50+0\n6\n7\n-29-22-9-18+\n8\n5\n+50+0\n6\n7\n+11-7-33-65+\n8\n');
  const lines = execFileSync(STS, ['convert', mpg, '--pierce', '0.05'], { encoding: 'utf8' }).trim().split('\n');
  assert.equal(lines.filter((l) => l.startsWith('G3')).length, 3);
  for (const l of lines) assert.match(m.command(l, 20000), /ok/, l);
  m.waitIdle();
  assert.equal(m.torchOn(), false);
});

test('end to end: a SteelsCAM MPG file is converted and cut', { skip: !existsSync(STS) && 'sts has not been built' }, async () => {
  const gcode = execFileSync(STS, ['convert', MPG, '--feed', '3000', '--pierce', '0.3'], { encoding: 'utf8' });
  const lines = gcode.split('\n').filter((l) => l.trim());
  const m = boot();
  assert.deepEqual(m.stream(lines), [], 'no line may give an error');
  const st = m.waitIdle();
  // The file has two cutting chains: circle + rectangle. The last cut returns to the start of the rectangle (10.5, 8.5).
  assertAt(st, [10.5, 8.5]);
  assert.equal(m.torchOn(), false, 'torch off at the end of the job');
  const ons = m.torchLog.filter(([, on]) => on).length;
  assert.equal(ons, 2, 'two pierces');
  assert.equal(m.x2DirMismatch, 0);
  assert.equal(m.pulses.x2, m.pulses.x);
});
