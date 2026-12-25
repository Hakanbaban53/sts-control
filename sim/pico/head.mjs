// Head Pico: runs its real software (firmware/out/sts17-head-sim.hex) on a second virtual chip, on the same clock as the main board.
// Between them are only the five wires of the real machine. The pins are the same as in firmware/head-card/src/pins.rs.
import { readFileSync } from 'node:fs';
import { Simulator } from 'rp2040js';
import { bootromB1 } from './vendor/bootrom-b1.mjs';
import { BYTE_NS, PIN, loadHex } from './machine.mjs';

const HEAD = { CUT: 2, READY: 3, HEALTHY: 4, ESTOP: 5, STEP: 6, DIR: 7, TORCH: 10, ARC: 11, SHEET: 12, CRASH: 13, TOP: 14 };
const CYCLE_NS = 1e9 / 125e6;
const SLICE_NS = 20_000; // the two chips drift apart by at most this much
const STEPS_PER_MM = 400;

export class Head {
  /** `sheet`: distance of the sheet from the upper limit (mm). */
  constructor(hexPath, machine, { sheet = 12 } = {}) {
    const sim = new Simulator();
    this.clock = sim.clock;
    this.mcu = sim.rp2040;
    this.mcu.loadBootrom(bootromB1);
    loadHex(readFileSync(hexPath, 'utf8'), this.mcu.flash, 0x10000000);
    this.mcu.core.PC = 0x10000000;
    this.main = machine;
    this.sheet = -sheet;
    this.z = -2;            // from the upper limit, mm
    this.arc = true;        // whether the arc catches when the trigger is pulled
    this.torchLog = [];     // [ns, on, height above the sheet]
    const pin = (n) => this.mcu.gpio[n];
    pin(HEAD.STEP).addListener((s, old) => {
      if (s === 1 && old !== 1) this.z += (pin(HEAD.DIR).outputValue ? 1 : -1) / STEPS_PER_MM;
    });
    pin(HEAD.TORCH).addListener(() => this.torchLog.push([this.clock.nanos, this.torchOn(), this.height()]));
    // Serial line: to the other side, keeping to the time a byte takes
    const wire = (from, to) => {
      const q = [];
      let at = 0;
      from.onByte = (b) => q.push(b);
      return (now) => {
        while (q.length && now >= at) {
          to.feedByte(q.shift());
          at = Math.max(at, now - BYTE_NS) + BYTE_NS;
        }
      };
    };
    this.wires = [wire(this.mcu.uart[0], machine.mcu.uart[1]), wire(machine.mcu.uart[1], this.mcu.uart[0])];
    machine.head = this;
  }

  torchOn() { return this.mcu.gpio[HEAD.TORCH].outputValue; }
  height() { return this.z - this.sheet; }

  catchUp(nanos) {
    while (this.clock.nanos + SLICE_NS <= nanos) {
      const g = this.mcu.gpio;
      g[HEAD.CUT].setInputValue(this.main.torchOn());
      g[HEAD.ESTOP].setInputValue(this.main.mcu.gpio[PIN.ESTOP].inputValue);
      g[HEAD.TOP].setInputValue(this.z >= 0);
      g[HEAD.SHEET].setInputValue(this.height() > 0);
      g[HEAD.ARC].setInputValue(!(this.arc && this.torchOn()));
      g[HEAD.CRASH].setInputValue(false);
      const end = this.clock.nanos + SLICE_NS;
      while (this.clock.nanos < end) this.clock.tick(this.mcu.core.executeInstruction() * CYCLE_NS);
      this.main.setInput(PIN.HEAD_READY, g[HEAD.READY].outputValue);
      this.main.setInput(PIN.HEAD_HEALTHY, g[HEAD.HEALTHY].outputValue);
      this.wires.forEach((w) => w(this.clock.nanos));
    }
  }
}
