// The firmware build with the SD card (firmware/pico/build.sh sim). rp2040js does not imitate an SD card; here
// it is only checked that the SD plugin does not break the build, start-up, motion and emergency stop, and that without a card
// the commands give proper errors. Uploading files (YMODEM) and cutting from the SD card are tried on the app's
// virtual machine and on the real board.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { Machine, PIN, STEPS_PER_MM } from '../machine.mjs';

const HEX = new URL('../../../firmware/out/sts17-sim.hex', import.meta.url).pathname;
after(() => setImmediate(() => process.exit(process.exitCode ?? 0)));
const skip = !existsSync(HEX) && 'sts17-sim has not been built (cargo sts firmware sim)';

test('SD build: plugins loaded, $F gives an error without a card, motion is right, emergency stop works', { skip }, () => {
  const m = new Machine(HEX);
  m.run(1500);
  const info = m.command('$I');
  assert.match(info, /\[PLUGIN:FS stream/);
  assert.match(info, /\[PLUGIN:STS17 torch-off-on-hold/);
  assert.match(m.command('$F'), /error:\d+/, 'no card in');
  // After an error grblHAL refuses G-code; an empty line clears the error (this is how the app starts a job)
  assert.match(m.command('G21'), /error:\d+/, 'G-code must be refused while an error is active');
  assert.match(m.command(''), /^ok/);
  assert.deepEqual(m.stream(['G21 G90', 'G1 X10 Y5 F3000']), []);
  m.waitIdle();
  assert.equal(m.steps.x, Math.round(10 * STEPS_PER_MM.x));
  assert.equal(m.steps.y, Math.round(5 * STEPS_PER_MM.y));
  m.write('M3 S1\nG1 X60 F3000\n');
  m.run(300);
  m.setInput(PIN.ESTOP, true);
  m.run(5);
  const p = m.pulses.x;
  m.run(200);
  assert.equal(m.pulses.x, p, 'no steps may come in emergency stop');
  assert.equal(m.torchOn(), false);
});
