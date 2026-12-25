//! What the bench sounds like, made from what the machine does: the motors hum at the pace of their steps and make the frame ring, the arc hisses,
//! a dropped part clanks, and the workshop answers. No recordings, so nothing to license and nothing to ship. [`Synth`] needs no sound device, the tests are here.

use crate::world::{CutArc, World};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, MutexGuard};

/// What can be heard right now.
#[derive(Clone, Debug, Default)]
struct Heard {
    /// Steps per second: both gantry motors, the head and the height.
    steps: [f32; 4],
    /// Whether these motors lose steps: they are driven but held fast.
    stalls: [bool; 4],
    arc: Hiss,
    /// Weight (kg) of the parts that have just landed.
    landed: Vec<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hiss {
    #[default]
    Off,
    Pilot,
    Piercing,
    Cutting,
}

/// The sound of one bench. The device plays from a thread of its own, so what it needs is copied here: it never waits for the bench.
pub struct Sound {
    heard: Arc<Mutex<Heard>>,
    stream: cpal::Stream,
    on: bool,
}

/// How the bench tells what there is to hear, from any thread.
#[derive(Clone)]
pub struct Ear(Arc<Mutex<Heard>>);

fn locked(h: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    h.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ear {
    pub fn listen(&self, d: &World) {
        let mut h = locked(&self.0);
        h.steps = d.step_rates.map(|r| r as f32);
        let [x, x2, y] = d.stalls();
        h.stalls = [x, x2, y, false];
        h.arc = match d.arc {
            CutArc::Off => Hiss::Off,
            CutArc::Pilot { .. } => Hiss::Pilot,
            CutArc::OnSheet { pierced: false, .. } => Hiss::Piercing,
            CutArc::OnSheet { pierced: true, .. } => Hiss::Cutting,
        };
    }
    pub fn landed(&self, kg: f32) {
        locked(&self.0).landed.push(kg);
    }
}

impl Sound {
    /// `None` if this computer has no sound device.
    pub fn open() -> Option<Self> {
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        let heard = Arc::new(Mutex::new(Heard::default()));
        let synth = Synth::new(config.sample_rate() as f32);
        let format = config.sample_format();
        let stream = match format {
            SampleFormat::F32 => play::<f32>(&device, config.into(), synth, heard.clone()),
            SampleFormat::I16 => play::<i16>(&device, config.into(), synth, heard.clone()),
            SampleFormat::I32 => play::<i32>(&device, config.into(), synth, heard.clone()),
            _ => None,
        }?;
        stream.play().ok()?;
        Some(Self { heard, stream, on: true })
    }
    pub fn ear(&self) -> Ear {
        Ear(self.heard.clone())
    }
    pub fn on(&self) -> bool {
        self.on
    }
    pub fn turn(&mut self, on: bool) {
        locked(&self.heard).landed.clear();
        let done = if on { self.stream.play() } else { self.stream.pause() };
        if done.is_ok() {
            self.on = on;
        }
    }
}

fn play<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, mut synth: Synth, heard: Arc<Mutex<Heard>>) -> Option<cpal::Stream> {
    let channels = usize::from(config.channels);
    let fill = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        let mut h = locked(&heard);
        let now = Heard { landed: std::mem::take(&mut h.landed), ..*h };
        drop(h);
        synth.hear(now);
        for frame in out.chunks_mut(channels) {
            frame.fill(T::from_sample(synth.next()));
        }
    };
    // A device that went away is not worth a message: the bench goes on in silence
    device.build_output_stream(config, fill, |_| (), None).ok()
}

/// Two-pole filter (Robert Bristow-Johnson's cookbook).
#[derive(Clone, Copy, Default)]
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Filter {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [0.0; 2] }
    }
    fn low(rate: f32, f: f32) -> Self {
        let (s, c) = (TAU * (f / rate).min(0.45)).sin_cos();
        let alpha = s / 1.414;
        Self::new([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }
    fn high(rate: f32, f: f32) -> Self {
        let (s, c) = (TAU * (f / rate).min(0.45)).sin_cos();
        let alpha = s / 1.414;
        Self::new([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }
    /// Rings at `f` for about `s` seconds after a knock.
    fn ring(rate: f32, f: f32, s: f32) -> Self {
        let w = TAU * (f / rate).min(0.45);
        let r = (-1.0 / (s * rate)).exp();
        Self::new([0.5, 0.0, -0.5], [1.0, -2.0 * r * w.cos(), r * r])
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

/// Steel that rings when it is knocked on: frequency (Hz), how long (s), how loud.
type Tones = [(f32, f32, f32); 8];
/// The gantry, a long sheet box driven at both ends: low and dull.
const GANTRY: Tones = [(88.0, 0.030, 0.9), (171.0, 0.022, 1.0), (307.0, 0.014, 0.9), (486.0, 0.010, 0.8), (815.0, 0.007, 0.7), (1370.0, 0.005, 0.5), (2240.0, 0.003, 0.35), (3650.0, 0.002, 0.2)];
/// The carriage with the head, small and stiff.
const CARRIAGE: Tones = [(142.0, 0.020, 0.7), (263.0, 0.015, 0.9), (452.0, 0.010, 1.0), (731.0, 0.008, 0.9), (1180.0, 0.005, 0.7), (1890.0, 0.004, 0.5), (2970.0, 0.003, 0.35), (4400.0, 0.002, 0.2)];

/// A motor on the frame, with its rack and its rail.
struct Drive {
    /// Parts of a full step and of a tooth of the rack since the last knock.
    turned: f32,
    tooth: f32,
    /// How much sooner or later than on the beat the next step comes.
    late: f32,
    /// Which of the four steps of the winding cycle comes next.
    step: usize,
    /// Smoothed steps per second.
    speed: f32,
    /// Part of a turn of the current in the windings: four full steps.
    turn: f32,
    /// How the load on the motor drifts.
    load: f32,
    /// The frame takes the shine off the motor, grease that of the gears.
    mellow: Filter,
    dull: Filter,
    rush: [Filter; 2],
    /// 1 when it turns freely, 0 when it is held fast; in between for a moment, so that nothing clicks.
    free: f32,
}

impl Drive {
    /// The two windings never pull quite alike, and one direction of the current is a little stronger.
    const PULL: [f32; 4] = [1.0, 0.72, 0.93, 0.8];
    /// The hum in tones of a turn of the current: (how many times as high, how loud). Four is the full step.
    const HUM: [(f32, f32); 7] = [(1.0, 0.22), (2.0, 0.30), (4.0, 1.0), (8.0, 0.45), (12.0, 0.2), (16.0, 0.11), (24.0, 0.05)];

    /// The force on the frame during this sample. `chance`: random numbers of -1..1.
    fn knock(&mut self, steps: f32, stalls: bool, dt: f32, chance: [f32; 2]) -> f32 {
        self.speed += (steps - self.speed) * (dt / 0.004).min(1.0);
        self.free += (f32::from(u8::from(!stalls)) - self.free) * (dt / 0.01).min(1.0);
        let (fast, moving) = ((self.speed / 20_000.0).min(1.0), self.speed > 20.0);
        if !moving {
            return 0.0;
        }
        let (mut force, mut gears) = (0.0, 0.0);
        self.turned += self.speed / MICROSTEPS * dt;
        if self.turned >= 1.0 + self.late {
            // No step is quite like the one before: the load and the friction change
            self.turned = (self.turned - 1.0).min(0.5);
            self.late = 0.05 * chance[1];
            force += STEP * Self::PULL[self.step] * (1.0 + 0.35 * chance[0]) * (0.35 + 0.65 * (1.0 - fast));
            self.step = (self.step + 1) % 4;
        }
        self.tooth += self.speed / STEPS_PER_TOOTH * dt;
        if self.tooth >= 1.0 {
            self.tooth = 0.15 * chance[0];
            gears += TOOTH * (0.6 + 0.4 * chance[1]) * fast.sqrt();
        }
        // Microsteps round the current off: the motor hums more than it knocks, the high tones fade first
        self.load += (chance[0] - self.load) * dt * 9.0;
        let turns = self.speed / MICROSTEPS / 4.0;
        self.turn = (self.turn + turns * (1.0 + 0.9 * self.load) * dt).fract();
        let hum: f32 = Self::HUM.iter().map(|(n, loud)| loud / (1.0 + (turns * n / 700.0).powi(2)) * (n * (self.turn * TAU + n)).sin()).sum();
        let hum = HUM * self.mellow.run(hum) * (0.45 + 0.55 * fast.sqrt()) * (self.speed / 400.0).min(1.0);
        // Air and the balls in the rail: a soft rush that grows with the speed
        let rush = RUSH * self.rush.iter_mut().fold(chance[1], |x, f| f.run(x)) * fast.powf(1.4) * (1.0 + 3.0 * self.load);
        // Held fast it hardly hums: no gear turns and nothing runs on the rail. What is heard then is in `Jam`
        self.free * (force + self.dull.run(gears) + rush) + (0.05 + 0.95 * self.free) * hum
    }
}

/// One tooth that a rotor falls back by, as it rings in the housing of the motor. No two are alike.
struct Slip {
    age: f32,
    loud: f32,
    pitch: f32,
    tones: [f32; 6],
}

/// What a jammed axis adds during one sample.
#[derive(Clone, Copy, Default)]
struct Jammed {
    /// The force on the frame.
    force: f32,
    /// The housing of the motor ringing, and the click that starts it.
    ring: f32,
    click: f32,
    /// The motor straining.
    strain: f32,
}

/// An axis that is driven but cannot move: the motor pulls harder and harder, slips, falls back a few teeth and pulls again.
struct Jam {
    /// Seconds since it slipped last, and until it slips next.
    since: f32,
    gap: f32,
    hard: f32,
    /// How hard it pulls (0..1), and the phase of the tone that makes.
    pull: f32,
    turn: f32,
    pitch: f32,
    slips: Vec<Slip>,
    seed: u32,
}

impl Jam {
    /// The housing: frequency (Hz), how long (s), how loud. Short and dry; picked by ear from samples.
    const HOUSING: [(f32, f32, f32); 6] = [(610.0, 0.011, 0.8), (1040.0, 0.012, 1.0), (1580.0, 0.010, 0.9), (2430.0, 0.008, 0.7), (3350.0, 0.006, 0.5), (4900.0, 0.004, 0.3)];
    /// The teeth of one slip: when (s), how loud.
    const TEETH: [(f32, f32); 5] = [(0.0, 0.75), (0.0085, 1.0), (0.017, 0.85), (0.0265, 0.6), (0.037, 0.35)];

    fn new(pitch: f32, seed: u32) -> Self {
        Self { since: 1.0, gap: 0.06, hard: 0.0, pull: 0.0, turn: 0.0, pitch, slips: Vec::new(), seed }
    }

    /// `speed`: the steps per second asked for, `None` if the axis is free.
    fn run(&mut self, speed: Option<f32>, dt: f32) -> Jammed {
        self.since += dt;
        let speed = speed.filter(|s| *s > 20.0);
        match speed {
            Some(speed) if self.since >= self.gap => {
                // Slow enough to hear each slip by itself
                self.gap = (1.0 + 0.15 * chance(&mut self.seed)) / (4.0 + 3.0 * (speed / 20_000.0).min(1.0));
                self.since = 0.0;
                self.slip();
            }
            Some(_) => {}
            None => self.gap = 0.06, // the next time it starts with a slip
        }
        // Steel on steel for half a millisecond, and once more, softer, as it bounces
        let hit = |t: f32| if (0.0..0.0005).contains(&t) { (t / 0.0005 * PI).sin() } else { 0.0 };
        let mut out = Jammed { force: BLOW * self.hard * (hit(self.since) + 0.35 * hit(self.since - 0.032)), ..Default::default() };
        for s in &mut self.slips {
            if (0.0..dt).contains(&s.age) {
                out.click += s.loud;
            }
            if s.age >= 0.0 {
                out.ring += s.loud * Self::HOUSING.iter().zip(s.tones).map(|((f, long, loud), k)| k * loud * (-s.age / long).exp() * (TAU * f * s.pitch * s.age).sin()).sum::<f32>();
            }
            s.age += dt;
        }
        self.slips.retain(|s| s.age < 0.1);
        let pull = if speed.is_some() { (self.since / self.gap).min(1.0).powf(1.5) } else { 0.0 };
        self.pull += (pull - self.pull) * (dt / 0.012).min(1.0);
        self.turn = (self.turn + 92.0 * (1.0 + 0.1 * self.pull) * dt).fract();
        let turn = self.turn * TAU;
        out.strain = self.pull * (turn.sin() + 0.6 * (2.0 * turn + 0.7).sin() + 0.25 * (3.0 * turn).sin());
        out
    }

    fn slip(&mut self) {
        let mut about = |spread: f32| 1.0 + spread * chance(&mut self.seed);
        self.hard = about(0.3);
        let pitch = self.pitch * about(0.035);
        for (at, loud) in Self::TEETH {
            self.slips.push(Slip { age: -at * about(0.22), loud: loud * self.hard * about(0.3), pitch: pitch * about(0.012), tones: [0.0; 6].map(|_| about(0.55)) });
        }
    }
}

/// A random number of -1..1.
fn chance(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1 << 23) as f32 - 1.0
}

/// A workshop: echoes of the walls that run into each other (Schroeder's reverberator).
struct Room {
    combs: [(Vec<f32>, usize, f32); 4],
    smear: [(Vec<f32>, usize); 2],
}

impl Room {
    fn new(rate: f32) -> Self {
        let line = |ms: f32| vec![0.0; ((ms / 1000.0 * rate) as usize).max(1)];
        Self { combs: [31.3, 37.9, 43.1, 47.7].map(|ms| (line(ms), 0, 0.0)), smear: [5.3, 1.7].map(|ms| (line(ms), 0)) }
    }
    fn answer(&mut self, x: f32) -> f32 {
        let mut out = 0.0;
        for (line, at, dull) in &mut self.combs {
            let y = line[*at];
            // The walls swallow the high tones first
            *dull += (y - *dull) * 0.45;
            line[*at] = x + *dull * 0.72;
            *at = (*at + 1) % line.len();
            out += y / 4.0;
        }
        for (line, at) in &mut self.smear {
            let y = line[*at] - 0.6 * out;
            line[*at] = out + 0.6 * y;
            *at = (*at + 1) % line.len();
            out = y;
        }
        out
    }
}

/// A part ringing after it hit the bottom.
struct Ring {
    age: f32,
    pitch: f32,
    strength: f32,
}

/// Makes the samples one by one.
struct Synth {
    rate: f32,
    heard: Heard,
    drives: [Drive; 4],
    /// The gantry and the head on it.
    jams: [Jam; 2],
    snap: Filter,
    deep: Filter,
    gantry: [Filter; 8],
    carriage: [Filter; 8],
    room: Room,
    /// Smoothed, so that nothing clicks.
    level: f32,
    air: f32,
    /// Rises when the arc bites into the sheet and dies away.
    strike: f32,
    chop: f32,
    seed: u32,
    flutter: Filter,
    jet: [Filter; 4],
    gas: Filter,
    rings: Vec<Ring>,
}

/// Microsteps in one full step: a guess, picked by ear; the drivers of the machine have not been looked at. It only sets the pitch.
const MICROSTEPS: f32 = 16.0;
/// Steps for one tooth of the rack, about 4 mm.
const STEPS_PER_TOOTH: f32 = 1080.0;
/// How hard a full step and a tooth knock on the frame, how loud the motor hums and the rail rushes. Picked by ear from samples.
const STEP: f32 = 0.06;
const TOOTH: f32 = 0.25;
const HUM: f32 = 0.2;
const RUSH: f32 = 0.16;
/// An axis held fast: how hard it hits the frame, how loud the rotor slips and the motor strains.
const BLOW: f32 = 1.05;
const SLIP: f32 = 0.2;
const STRAIN: f32 = 0.05;
const MOTORS: f32 = 0.0068;
const VOLUME: f32 = 0.5;

impl Synth {
    fn new(rate: f32) -> Self {
        let (low, high) = (|f| Filter::low(rate, f), |f| Filter::high(rate, f));
        Self {
            rate,
            heard: Heard::default(),
            drives: [0.0, 0.37, 0.0, 0.0].map(|turned| Drive {
                turned,
                tooth: turned,
                late: 0.0,
                step: 0,
                speed: 0.0,
                turn: turned,
                load: 0.0,
                mellow: low(1800.0),
                dull: low(600.0),
                rush: [low(900.0), high(220.0)],
                free: 1.0,
            }),
            jams: [Jam::new(1.0, 77), Jam::new(1.13, 78)],
            snap: high(2200.0),
            deep: low(420.0),
            gantry: GANTRY.map(|(f, s, _)| Filter::ring(rate, f, s)),
            carriage: CARRIAGE.map(|(f, s, _)| Filter::ring(rate, f, s)),
            room: Room::new(rate),
            level: 0.0,
            air: 0.0,
            strike: 0.0,
            chop: 0.0,
            seed: 1,
            flutter: low(25.0),
            // An arc in air is a band of noise, loudest between 2 and 6 kHz
            jet: [high(1300.0), high(1100.0), low(6500.0), low(7000.0)],
            gas: high(5000.0),
            rings: Vec::new(),
        }
    }

    fn hear(&mut self, h: Heard) {
        if self.heard.arc != Hiss::Piercing && h.arc == Hiss::Piercing {
            self.strike = 1.0;
        }
        for kg in &h.landed {
            // A heavy part rings lower and harder; it bounces once
            let (pitch, strength) = (1400.0 * kg.max(0.01).powf(-0.25), (0.35 + 0.25 * kg.sqrt()).min(1.0));
            self.rings.extend([(0.0, 1.0), (-0.11, 0.35)].map(|(age, k)| Ring { age, pitch, strength: strength * k }));
        }
        // Many small parts at once are one clatter
        self.rings.drain(..self.rings.len().saturating_sub(16));
        self.heard = h;
    }

    fn noise(&mut self) -> f32 {
        chance(&mut self.seed)
    }

    fn next(&mut self) -> f32 {
        let dt = 1.0 / self.rate;
        let follow = |now: &mut f32, target: f32, s: f32| *now += (target - *now) * (dt / s).min(1.0);
        let white = self.noise();
        self.chop = (self.chop + 120.0 * dt).fract();

        let mut force = [0.0; 4];
        for (i, f) in force.iter_mut().enumerate() {
            let chance = [self.noise(), self.noise()];
            *f = self.drives[i].knock(self.heard.steps[i], self.heard.stalls[i], dt, chance);
        }
        let mut jammed = Jammed::default();
        for (jam, of) in self.jams.iter_mut().zip([[0, 1], [2, 3]]) {
            let speed = of.into_iter().filter(|i| self.heard.stalls[*i]).map(|i| self.heard.steps[i]).reduce(f32::max);
            let now = jam.run(speed, dt);
            force[of[0]] += now.force;
            jammed = Jammed { force: 0.0, ring: jammed.ring + now.ring, click: jammed.click + now.click, strain: jammed.strain + now.strain };
        }
        let jammed = SLIP * (jammed.ring + 0.35 * self.snap.run(jammed.click)) + STRAIN * self.deep.run(jammed.strain);
        let body = |tones: &mut [Filter; 8], loud: &Tones, x: f32| tones.iter_mut().zip(loud).map(|(t, l)| t.run(x) * l.2).sum::<f32>();
        let motors = body(&mut self.gantry, &GANTRY, force[0] + force[1]) + body(&mut self.carriage, &CARRIAGE, force[2] + force[3]);

        let level = match self.heard.arc {
            Hiss::Off => 0.0,
            // The pilot arc spits: it goes with the mains ripple
            Hiss::Pilot => 0.18 * (1.0 - self.chop) * 2.0,
            Hiss::Piercing => 0.75,
            Hiss::Cutting => 0.6,
        };
        follow(&mut self.level, level, 0.003);
        follow(&mut self.strike, 0.0, 0.12);
        let flutter = 1.0 + 4.0 * self.flutter.run(white);
        let jet = self.jet.iter_mut().fold(white, |x, f| f.run(x)) * (self.level * flutter + 0.9 * self.strike);
        // The gas flows on for a while after the arc is out
        let flows = self.heard.arc != Hiss::Off;
        follow(&mut self.air, f32::from(u8::from(flows)), if flows { 0.02 } else { 0.8 });
        let air = self.gas.run(white) * self.air;

        let ringing: f32 = self.rings.iter().map(Ring::now).sum();
        self.rings.iter_mut().for_each(|r| r.age += dt);
        self.rings.retain(|r| r.age < 2.0);

        let dry = MOTORS * motors + jammed + 1.1 * jet + 0.05 * air + 0.5 * ringing;
        ((dry + 0.35 * self.room.answer(dry)) * VOLUME).tanh()
    }
}

impl Ring {
    /// The tones of a free plate; the high ones die away first.
    fn now(&self) -> f32 {
        if self.age < 0.0 {
            return 0.0;
        }
        let tone = |ratio: f32, k: f32| k * (2.0 * PI * self.pitch * ratio * self.age).sin() * (-self.age * 9.0 * ratio.sqrt()).exp();
        self.strength * (tone(1.0, 0.5) + tone(1.73, 0.35) + tone(2.76, 0.3) + tone(4.1, 0.2) + tone(5.4, 0.15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// `s` seconds of what is heard, after a second of getting there.
    fn record(h: &Heard, s: f32) -> Vec<f32> {
        let mut synth = Synth::new(RATE);
        synth.hear(h.clone());
        (0..RATE as usize).for_each(|_| _ = synth.next());
        (0..(RATE * s) as usize).map(|_| synth.next()).collect()
    }
    fn loudness(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }
    /// How much of the tone `f` is in it.
    fn tone(v: &[f32], f: f32) -> f32 {
        let (a, b) = v.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, x)| {
            let (s, c) = (TAU * (f * i as f32 / RATE).fract()).sin_cos();
            (a + x * c, b + x * s)
        });
        a.hypot(b) / v.len() as f32
    }

    #[test]
    fn a_machine_at_rest_is_silent() {
        assert!(loudness(&record(&Heard::default(), 0.5)) < 1e-4);
    }

    #[test]
    fn a_faster_motor_sings_higher() {
        // From a slow cut to the fastest rapid of the machine, 20 000 steps a second
        for full_steps in [100.0, 200.0, 300.0, 600.0] {
            let v = record(&Heard { steps: [full_steps * MICROSTEPS, 0.0, 0.0, 0.0], ..Default::default() }, 0.5);
            assert!(tone(&v, full_steps) > 10.0 * tone(&v, full_steps * 1.3), "{full_steps}");
        }
    }

    #[test]
    fn a_moving_machine_hums_and_does_not_hiss() {
        for steps in [3_000.0, 11_000.0, 20_000.0] {
            let v = record(&Heard { steps: [steps, steps, steps, 0.0], ..Default::default() }, 1.0);
            let mut high = Filter::high(RATE, 1500.0);
            let hiss = loudness(&v.iter().map(|x| high.run(*x)).collect::<Vec<_>>()) / loudness(&v);
            assert!(hiss < 0.15, "{steps}: {hiss}");
        }
    }

    #[test]
    fn the_arc_drowns_the_motors_and_goes_out() {
        let moving = Heard { steps: [11_000.0, 11_000.0, 0.0, 0.0], ..Default::default() };
        let [quiet, pilot, cutting] = [Hiss::Off, Hiss::Pilot, Hiss::Cutting].map(|arc| loudness(&record(&Heard { arc, ..moving.clone() }, 0.5)));
        assert!(quiet > 0.005 && pilot > quiet && cutting > 1.5 * quiet, "{quiet} {pilot} {cutting}");
    }

    /// Not one long buzz: every blow stands alone, with quiet between them, and it starts with one.
    #[test]
    fn an_axis_held_fast_knocks_blow_by_blow() {
        for (steps, stalls) in
            [([4_000.0, 4_000.0, 0.0, 0.0], [true, true, false, false]), ([20_000.0, 20_000.0, 0.0, 0.0], [true, true, false, false]), ([0.0, 0.0, 9_000.0, 0.0], [false, false, true, false])]
        {
            let v = record(&Heard { steps, stalls, ..Default::default() }, 2.0);
            // Loudness in pieces of 10 ms
            let loud: Vec<f32> = v.chunks(RATE as usize / 100).map(loudness).collect();
            let most = loud.iter().copied().fold(0.0, f32::max);
            let blows = loud.windows(2).filter(|w| w[0] < 0.4 * most && w[1] >= 0.4 * most).count();
            let quiet = loud.iter().filter(|l| **l < 0.2 * most).count();
            assert!((6..=16).contains(&blows) && quiet > loud.len() * 2 / 5, "{steps:?}: {blows} blows, {quiet} quiet");
            // Steel, not wood: most of it is above 600 Hz
            let mut high = Filter::high(RATE, 600.0);
            let bright = loudness(&v.iter().map(|x| high.run(*x)).collect::<Vec<_>>()) / loudness(&v);
            assert!(bright > 0.6, "{steps:?}: {bright}");
        }
    }

    #[test]
    fn a_landed_part_rings_and_dies_away() {
        let mut synth = Synth::new(RATE);
        synth.hear(Heard { landed: vec![0.5], ..Default::default() });
        let v: Vec<f32> = (0..2 * RATE as usize).map(|_| synth.next()).collect();
        assert!(loudness(&v[..4800]) > 0.03 && loudness(&v[90_000..]) < 1e-3);
    }

    #[test]
    fn nothing_makes_it_howl_on_any_device() {
        for rate in [8_000.0, 44_100.0, 192_000.0] {
            let mut synth = Synth::new(rate);
            for i in 0..200 {
                let arc = [Hiss::Off, Hiss::Pilot, Hiss::Piercing, Hiss::Cutting][i * 7 % 4];
                synth.hear(Heard { steps: [i as f32 * 5e4, 1e9, 0.0, 3.0], stalls: [i % 3 == 0; 4], arc, landed: vec![0.0, 80.0] });
                assert!((0..500).map(|_| synth.next()).all(|x| x.abs() <= 1.0), "{rate}");
            }
        }
    }
}
