// Connects a virtual Pico to the app: the simulation build of grblHAL runs and its serial port opens on the local network.
//   cargo sts firmware sim && node sim/pico/bridge.mjs [port] [--estop]
// In the app write 127.0.0.1:2323 under Connect > Network. To try it as a serial port (Linux):
//   socat pty,raw,echo=0,link=/tmp/sts17 tcp:127.0.0.1:2323
// The simulation is slower than real time; motion looks sluggish. Only this computer can connect.
import { createServer } from 'node:net';
import { existsSync } from 'node:fs';
import { Machine, PIN } from './machine.mjs';

const args = process.argv.slice(2);
const port = Number(args.find((a) => /^\d+$/.test(a)) ?? 2323);
const hex = new URL('../../firmware/out/sts17-sim.hex', import.meta.url).pathname;
if (!existsSync(hex)) throw new Error('Run "firmware/pico/build.sh sim" first');

console.log = () => {}; // rp2040js prints every warning
const m = new Machine(hex);
if (args.includes('--estop')) m.setInput(PIN.ESTOP, true); // no emergency stop button connected
let client = null;
let sent = 0;

createServer((s) => {
  client?.destroy(); // a single connection: like real USB
  client = s;
  sent = m.rx.length;
  s.setNoDelay(true);
  // Real-time commands do not overtake the lines waiting in the queue: a real serial line behaves the same
  s.on('data', (d) => m.txQueue.push(...d));
  s.on('error', () => {});
  s.on('close', () => { if (client === s) client = null; });
}).listen(port, '127.0.0.1', () => process.stderr.write(`Virtual Pico ready: 127.0.0.1:${port}\n`));

// The virtual clock must not pass the real one; if it falls behind it does not try to catch up.
let last = performance.now();
(function loop() {
  const now = performance.now();
  m.run(Math.min(now - last, 5));
  last = now;
  if (client && m.rx.length > sent) client.write(m.rx.slice(sent), 'latin1');
  sent = m.rx.length;
  if (m.rx.length > 1e6) { m.rx = ''; sent = 0; }
  setImmediate(loop);
})();
