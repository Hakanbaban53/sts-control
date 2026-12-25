// Two real firmwares together: the main board (grblHAL) and the head card, with only wires between them.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { Machine } from '../machine.mjs';
import { Head } from '../head.mjs';

const out = (f) => new URL(`../../../firmware/out/${f}`, import.meta.url).pathname;
const [MAIN, HEAD] = [out('sts17-sim.hex'), out('sts17-head-sim.hex')];
after(() => setImmediate(() => process.exit(process.exitCode ?? 0)));
const skip = !(existsSync(MAIN) && existsSync(HEAD)) && 'not built (cargo sts firmware sim)';

test('head card: finds the sheet, fires the torch at the pierce height, goes down for the cut, and a fault stops the machine', { skip }, () => {
  const m = new Machine(MAIN);
  const h = new Head(HEAD, m);
  m.run(300);
  assert.match(m.command('$450=1'), /ok/);
  m.run(800);
  assert.match(m.status(), /\|HEAD:1,0,-/, 'found the upper limit, waiting');
  assert.match(m.command('$I'), /HEAD:1\|/);
  assert.ok(Math.abs(h.z) < 0.1);

  assert.deepEqual(m.stream(['G21 G90', 'M3', 'G4 P0.2']), []);
  const height = h.torchLog.find(([, on]) => on)[2];
  assert.ok(Math.abs(height - 3.8) < 0.05, `the torch fired at ${height} mm`);
  assert.equal(m.steps.x, 0, 'no motion before the arc transfers');
  m.write('G1 X10 F1500\n');
  m.run(350);
  assert.ok(m.steps.x > 0 && Math.abs(h.height() - 1.5) < 0.05, `cutting height ${h.height()}`);

  // The arc goes out in the middle of the cut
  h.arc = false;
  m.run(400);
  assert.ok(!h.torchOn() && !m.torchOn(), 'both outputs are off');
  assert.match(m.status(), /^<Hold/);
  m.run(300);
  assert.match(m.rx, /STS17: head fault 4/);
});
