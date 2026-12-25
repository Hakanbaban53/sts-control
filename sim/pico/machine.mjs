// Virtual STS17: runs the simulation build of grblHAL (firmware/out/sts17-sim.hex) inside rp2040js.
// Time is virtual (SimulationClock), so measured times are as on the real board; only the run itself is slower.
// Pins are the same as in firmware/pico/grblhal/my_machine_map.h.
import { readFileSync } from 'node:fs';
import { Simulator, GPIOPinState, ConsoleLogger, LogLevel } from 'rp2040js';
import { bootromB1 } from './vendor/bootrom-b1.mjs';

export const PIN = {
  X_DIR: 0, X_STEP: 1, X_EN: 2, X2_EN: 3, Y_DIR: 4, Y_STEP: 5, Y_LIM: 6, X_LIM: 7, Y_EN: 8, X2_LIM: 9,
  ESTOP: 10, HOLD: 11, UART_TX: 12, UART_RX: 13, START: 15, X2_DIR: 16, TORCH: 17, X2_STEP: 18,
  HEAD_READY: 14, HEAD_HEALTHY: 19,
};
export const STEPS_PER_MM = { x: 271.186, y: 263.1578947 };

const CYCLE_NS = 1e9 / 125e6;
export const BYTE_NS = 87_000; // 115200 baud

export function loadHex(source, target, base) {
  let hi = 0;
  for (const line of source.split('\n')) {
    if (line[0] !== ':') continue;
    const type = line.substr(7, 2);
    if (type === '04') hi = parseInt(line.substr(9, 4), 16);
    if (type === '00') {
      const n = parseInt(line.substr(1, 2), 16);
      const addr = ((hi << 16) | parseInt(line.substr(3, 4), 16)) - base;
      for (let i = 0; i < n; i++) target[addr + i] = parseInt(line.substr(9 + i * 2, 2), 16);
    }
  }
}

const isHigh = (s) => s === GPIOPinState.High;

export class Machine {
  constructor(hexPath) {
    const sim = new Simulator();   // only for the clock + MCU; we drive the loop ourselves
    this.clock = sim.clock;
    this.mcu = sim.rp2040;
    this.mcu.loadBootrom(bootromB1);
    loadHex(readFileSync(hexPath, 'utf8'), this.mcu.flash, 0x10000000);
    this.mcu.core.PC = 0x10000000;

    // grblHAL counts SysTick with the 1 MHz reference clock; rp2040js ignores that choice and counts with the processor clock
    // (the millisecond counter would run 125 times too fast).
    const tick = this.mcu.ppb.systickTimer;
    tick.frequency = 1e6;
    Object.defineProperty(tick, 'frequency', { get: () => 1e6, set: () => {} });

    // rp2040js runs the PIO with setTimeout and ignores its clock divider. So that step timing can be measured,
    // we drive the PIO ourselves, tied to the same virtual clock as the CPU and honouring the divider of each state machine.
    for (const pio of this.mcu.pio) {
      pio.run = () => {};
      for (const sm of pio.machines) sm._acc = 0;
    }

    this.rx = '';           // text from the firmware
    this.txQueue = [];      // bytes to send to the firmware
    this.nextByteAt = 0;
    this.mcu.uart[0].onByte = (b) => { this.rx += String.fromCharCode(b); };

    // Step counters: +/- at each rising edge according to the direction pin at that moment.
    // The direction rule is that of the old firmware: X positive = GPIO0 low, Y positive = GPIO4 high.
    this.steps = { x: 0, x2: 0, y: 0 };
    this.pulses = { x: 0, x2: 0, y: 0 };
    this.x2DirMismatch = 0;  // the X2 direction must be the opposite of X
    this.lastStepNs = { x: 0, y: 0 };
    this.minStepPeriodNs = { x: Infinity, y: Infinity };
    this.pulseHighNs = [];
    this.torchLog = [];      // [ns, on]
    this.stepLog = [];       // optional: [ns, axis]
    this.logSteps = false;

    const pin = (n) => this.mcu.gpio[n];
    let xRise = 0;
    pin(PIN.X_STEP).addListener((s, old) => {
      if (isHigh(s) && !isHigh(old)) {
        const neg = pin(PIN.X_DIR).outputValue;
        this.steps.x += neg ? -1 : 1;
        this.pulses.x++;
        if (pin(PIN.X2_DIR).outputValue === neg) this.x2DirMismatch++;
        const t = this.clock.nanos;
        if (this.pulses.x > 1) this.minStepPeriodNs.x = Math.min(this.minStepPeriodNs.x, t - this.lastStepNs.x);
        this.lastStepNs.x = t;
        xRise = t;
        if (this.logSteps) this.stepLog.push([t, 'x']);
      } else if (!isHigh(s) && isHigh(old) && xRise && this.pulseHighNs.length < 1000) {
        this.pulseHighNs.push(this.clock.nanos - xRise);
      }
    });
    pin(PIN.X2_STEP).addListener((s, old) => {
      if (isHigh(s) && !isHigh(old)) {
        this.steps.x2 += pin(PIN.X2_DIR).outputValue ? 1 : -1;
        this.pulses.x2++;
      }
    });
    pin(PIN.Y_STEP).addListener((s, old) => {
      if (isHigh(s) && !isHigh(old)) {
        this.steps.y += pin(PIN.Y_DIR).outputValue ? 1 : -1;
        this.pulses.y++;
        const t = this.clock.nanos;
        if (this.pulses.y > 1) this.minStepPeriodNs.y = Math.min(this.minStepPeriodNs.y, t - this.lastStepNs.y);
        this.lastStepNs.y = t;
        if (this.logSteps) this.stepLog.push([t, 'y']);
      }
    });
    pin(PIN.TORCH).addListener((s, old) => {
      if (isHigh(s) !== isHigh(old)) this.torchLog.push([this.clock.nanos, isHigh(s)]);
      // On a real RP2040 the input buffer of an output pin reads the level being driven (this is how the firmware reports
      // the torch: "A:S"). rp2040js does not do this, so we mirror it.
      this.mcu.gpio[PIN.TORCH].setInputValue(isHigh(s));
    });

    // Inputs: emergency stop NC button closed (GND), feed hold and start buttons not pressed (pull-up).
    this.setInput(PIN.ESTOP, false);
    this.setInput(PIN.HOLD, true);
    this.setInput(PIN.START, true);
    for (const n of [PIN.X_LIM, PIN.Y_LIM, PIN.X2_LIM, 24]) this.setInput(n, true);
    this.head = null;        // if a head card is fitted (head.mjs)

    // The chip's watchdog: if it bites without a freeze the test must fail
    this.dog = Object.values(this.mcu.peripherals).find((p) => 'onWatchdogTrigger' in p);
    this.dog.onWatchdogTrigger = () => { throw new Error('the watchdog restarted a board that was not frozen'); };
  }

  /** Freezes the main loop (interrupts go on): jumps to a "branch to self" instruction in an empty part of memory. */
  freeze() {
    this.mcu.flash.set([0xfe, 0xe7], 0x100000);
    while (this.mcu.core.IPSR) this.run(0.001); // not while inside an interrupt
    this.mcu.core.PC = 0x10100000;
  }

  get nowMs() { return this.clock.nanos / 1e6; }
  pos() { return { x: this.steps.x / STEPS_PER_MM.x, y: this.steps.y / STEPS_PER_MM.y }; }
  torchOn() { return this.mcu.gpio[PIN.TORCH].outputValue; }
  pinOut(n) { return this.mcu.gpio[n].outputValue; }
  setInput(n, v) { this.mcu.gpio[n].setInputValue(v); }

  pioActive() {
    return this.mcu.pio.some((p) => p.machines.some((m) => m.enabled));
  }

  stepPio(cycles) {
    for (const pio of this.mcu.pio) {
      let any = false;
      for (const sm of pio.machines) {
        if (!sm.enabled) continue;
        any = true;
        const div = (sm.clockDivInt || 65536) + sm.clockDivFrac / 256;
        sm._acc += cycles;
        while (sm._acc >= div) {
          sm.step();
          sm._acc -= div;
        }
      }
      if (any) pio.checkChangedPins();
    }
  }

  /** Advances virtual time by `ms`. Stops early if `until` returns true. */
  run(ms, until) {
    const end = this.clock.nanos + ms * 1e6;
    const { mcu, clock } = this;
    let guard = 0;
    while (clock.nanos < end) {
      this.head?.catchUp(clock.nanos);
      if (this.txQueue.length && clock.nanos >= this.nextByteAt) {
        mcu.uart[0].feedByte(this.txQueue.shift());
        this.nextByteAt = clock.nanos + BYTE_NS;
      }
      const pio = this.pioActive();
      if (mcu.core.waiting && !pio) {
        let dt = clock.nanosToNextAlarm;
        if (this.txQueue.length) dt = Math.min(dt, Math.max(0, this.nextByteAt - clock.nanos));
        if (this.head) dt = Math.min(dt, 20_000);
        dt = Math.min(Math.max(dt, CYCLE_NS), end - clock.nanos);
        clock.tick(dt);
      } else {
        const cycles = mcu.core.waiting ? 4 : mcu.core.executeInstruction();
        clock.tick(cycles * CYCLE_NS);
        if (pio) this.stepPio(cycles);
      }
      if (until && (++guard & 0x3ff) === 0 && until()) return true;
    }
    return until ? !!until() : true;
  }

  write(text) { for (const c of Buffer.from(text, 'latin1')) this.txQueue.push(c); }
  realtime(byte) { this.txQueue.unshift(byte); }

  /** Sends a line and waits until "ok" or "error" comes. Returns the whole answer. */
  command(line, timeoutMs = 2000) {
    const start = this.rx.length;
    this.write(line + '\n');
    const done = () => /(^|\n)(ok|error:\d+)\r?\n/.test(this.rx.slice(start));
    if (!this.run(timeoutMs, done)) throw new Error(`timeout: ${line}\n${this.rx.slice(start)}`);
    return this.rx.slice(start);
  }

  /** Asks for a status report (?): "<Idle|MPos:...>" */
  status(timeoutMs = 200) {
    const start = this.rx.length;
    this.realtime(0x3f);
    const re = /<[^>]*>/;
    this.run(timeoutMs, () => re.test(this.rx.slice(start)));
    const m = this.rx.slice(start).match(re);
    return m ? m[0] : null;
  }

  /** Program stream: grbl's "send and wait" method. */
  stream(lines, timeoutMs = 600000) {
    const errors = [];
    for (const line of lines) {
      const r = this.command(line, timeoutMs);
      if (/error:/.test(r)) errors.push([line, r.trim()]);
    }
    return errors;
  }

  waitIdle(timeoutMs = 600000) {
    const t0 = this.nowMs;
    while (this.nowMs - t0 < timeoutMs) {
      this.run(20); // the "ok" of the last line comes before the motion starts
      const s = this.status();
      if (s && /^<(Idle|Alarm)/.test(s)) return s;
    }
    throw new Error('the machine did not become idle');
  }
}
