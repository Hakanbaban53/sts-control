// The pin lists in docs/pins are what the machine is wired from: they must say what the firmware does.
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Machine, PIN } from '../machine.mjs';

after(() => setImmediate(() => process.exit(process.exitCode ?? 0)));

const root = new URL('../../../', import.meta.url);
const read = (p) => readFileSync(new URL(p, root), 'utf8');
const sorted = (a) => [...new Set(a)].sort((x, y) => x - y);
/** Table rows of a list: { gp: row cells }. */
const list = (name) => {
  const rows = [...read(`docs/pins/${name}.md`).matchAll(/^\| (\d+) \|(.*)\|$/gm)].map((m) => [Number(m[1]), m[2].split('|').map((c) => c.trim())]);
  assert.equal(new Set(rows.map((r) => r[0])).size, rows.length, `${name}: a pin is listed twice`);
  return Object.fromEntries(rows);
};
const numbers = (l) => Object.keys(l).map(Number);
// Number printed at the edge of a Pico for each GP
const LEG = [1, 2, 4, 5, 6, 7, 9, 10, 11, 12, 14, 15, 16, 17, 19, 20, 21, 22, 24, 25, 26, 27, 29, , , , 31, 32, 34];

test('the main Pico list is what the firmware reports with $PINS, even in emergency stop', () => {
  const m = new Machine(new URL('firmware/out/sts17-sim.hex', root).pathname);
  m.setInput(PIN.ESTOP, true);
  m.run(1200);
  const inside = [23, 24, 25]; // the unused Z axis
  const told = [...m.command('$PINS').matchAll(/\[PIN:(\d+),/g)].map((p) => Number(p[1])).filter((p) => !inside.includes(p));
  const source = read('firmware/pico/grblhal/my_machine_map.h');
  const pin = (name) => Number(source.match(new RegExp(`#define ${name}\\s+(\\d+)`))[1]);
  // Not in the report: used by our own plugins, the SD card's bus, or only with auto squaring
  const ours = ['STS17_HEAD_READY_PIN', 'STS17_HEAD_HEALTHY_PIN', 'SPI_SCK_PIN', 'SPI_MOSI_PIN', 'SPI_MISO_PIN', 'M3_LIMIT_PIN'].map(pin);
  assert.deepEqual(numbers(list('main-pico')), sorted([...told, ...ours]));
});

test('the lists of the head Pico and the network card match their source', () => {
  const head = read('firmware/head-card/src/pins.rs').split('impl Board')[1];
  assert.deepEqual(numbers(list('head-pico')), sorted([...head.matchAll(/p\.gpio(\d+)/g)].map((p) => Number(p[1]))));
  const net = read('firmware/net-card/src/main.rs');
  assert.deepEqual(numbers(list('esp32')), sorted([...net.matchAll(/p\.GPIO(\d+)/g)].map((p) => Number(p[1]))));
});

test('leg numbers are right and wires between the boards agree at both ends', () => {
  const [main, head, net] = ['main-pico', 'head-pico', 'esp32'].map(list);
  for (const l of [main, head]) for (const [gp, [leg]] of Object.entries(l)) assert.equal(Number(leg), LEG[gp], `GP${gp}`);
  const to = (cells, word) => Number(cells.at(-1).match(new RegExp(`${word}(\\d+)`))?.[1] ?? NaN);
  for (const [gp, cells] of Object.entries(head)) {
    const at = to(cells, '^ana GP');
    if (at && at !== 10) assert.equal(to(main[at], 'kafa GP'), Number(gp), `head GP${gp}`);
  }
  for (const [gp, cells] of Object.entries(net)) {
    const at = to(cells, '^ana Pico GP');
    if (at) assert.equal(to(main[at], 'ESP32 GPIO'), Number(gp), `ESP32 GPIO${gp}`);
  }
});
