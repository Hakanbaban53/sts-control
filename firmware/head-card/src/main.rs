//! Head Pico: reads the pins, passes them to `sts-head` and does what it says. A single 50 µs loop; no interrupts.
#![no_std]
#![no_main]

mod pins;
#[cfg_attr(feature = "rp2040", path = "slot_none.rs")]
mod slot;

use embedded_hal::digital::{InputPin, OutputPin, PinState};
use hal::clocks::Clock;
use hal::fugit::{ExtU32, RateExtU32};
use hal::uart::{DataBits, StopBits, UartConfig, UartPeripheral};
use panic_halt as _; // on a crash the loop stops and the watchdog resets the board: the torch output drops
use pins::Board;
#[cfg(not(feature = "rp2040"))]
use rp235x_hal as hal;
#[cfg(feature = "rp2040")]
use rp2040_hal as hal;
use slot::Bank;
use sts_head::link::{LINE_MS, Line, Msg, Reader};
use sts_head::update::Updater;
use sts_head::{Head, Inputs, TICK_US};

#[cfg(feature = "rp2040")]
#[unsafe(link_section = ".boot2")]
#[used]
static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_GENERIC_03H;

#[cfg(not(feature = "rp2040"))]
#[unsafe(link_section = ".start_block")]
#[used]
static IMAGE_DEF: hal::block::ImageDef = {
    use hal::block::{IMAGE_TYPE_EXE, IMAGE_TYPE_EXE_CHIP_RP2350, IMAGE_TYPE_EXE_TYPE_SECURITY_S, IMAGE_TYPE_TBYB, ITEM_1BS_IMAGE_TYPE};
    let tbyb = if cfg!(feature = "package") { IMAGE_TYPE_TBYB } else { 0 };
    let kind = IMAGE_TYPE_EXE | IMAGE_TYPE_EXE_CHIP_RP2350 | IMAGE_TYPE_EXE_TYPE_SECURITY_S | tbyb;
    hal::block::Block::new([ITEM_1BS_IMAGE_TYPE as u32 | 1 << 8 | (kind as u32) << 16])
};

/// Package version (`packaging/update/version.txt`), reported to the main board in every line.
const VERSION: &str = env!("STS_VERSION");
const XTAL_HZ: u32 = 12_000_000;
/// Step pulse, and the wait after a direction change (µs): 2.5 is enough for most drivers.
const PULSE_US: u32 = 5;
/// If the loop hangs the board resets after this long. Erasing memory during an update takes longer; the torch is off then.
const WATCHDOG_MS: u32 = 100;
const WATCHDOG_UPDATE_MS: u32 = 2000;

#[hal::entry]
fn main() -> ! {
    let mut p = hal::pac::Peripherals::take().unwrap();
    let mut watchdog = hal::Watchdog::new(p.WATCHDOG);
    let Ok(clocks) = hal::clocks::init_clocks_and_plls(XTAL_HZ, p.XOSC, p.CLOCKS, p.PLL_SYS, p.PLL_USB, &mut p.RESETS, &mut watchdog) else { panic!() };
    #[cfg(feature = "rp2040")]
    let timer = hal::Timer::new(p.TIMER, &mut p.RESETS, &clocks);
    #[cfg(not(feature = "rp2040"))]
    let timer = hal::Timer::new_timer0(p.TIMER0, &mut p.RESETS, &clocks);
    let sio = hal::Sio::new(p.SIO);
    let mut io = Board::new(hal::gpio::Pins::new(p.IO_BANK0, p.PADS_BANK0, sio.gpio_bank0, &mut p.RESETS));
    let config = UartConfig::new(115_200.Hz(), DataBits::Eight, None, StopBits::One);
    let Ok(uart) = UartPeripheral::new(p.UART0, io.serial, &mut p.RESETS).enable(config, clocks.peripheral_clock.freq()) else { panic!() };

    let (mut head, mut reader) = (Head::default(), Reader::default());
    let (mut slots, trying) = Bank::new();
    let mut updater = Updater::new(trying);
    let mut answer = None;
    let (mut line, mut sent, mut ticks) = (Line::report(&head.report(), VERSION), 0, 0u32);
    let mut up = false;
    let now = || timer.get_counter_low();
    let wait = |from: u32, us: u32| while now().wrapping_sub(from) < us {};
    let mut next = now();
    watchdog.start(WATCHDOG_MS.millis());

    loop {
        wait(next, TICK_US);
        next = next.wrapping_add(TICK_US);
        watchdog.feed();

        let high = |r: Result<bool, _>| -> bool {
            let r: Result<bool, core::convert::Infallible> = r;
            r.unwrap_or(true)
        };
        let cut = high(io.cut.is_high());
        let out =
            head.tick(&Inputs { cut, estop: high(io.estop.is_high()), arc_ok: high(io.arc.is_low()), sheet: high(io.sheet.is_low()), crash: high(io.crash.is_high()), top: high(io.top.is_high()) });
        let _ = io.torch.set_state(PinState::from(out.torch));
        let _ = io.healthy.set_state(PinState::from(out.healthy));
        let _ = io.ready.set_state(PinState::from(out.ready));
        if out.step != 0 {
            if up != (out.step > 0) {
                up = out.step > 0;
                let _ = io.dir.set_state(PinState::from(up));
                wait(now(), PULSE_US);
            }
            let _ = io.step.set_high();
            wait(now(), PULSE_US);
            let _ = io.step.set_low();
        }

        let mut buf = [0u8; 32];
        if let Ok(n) = uart.read_raw(&mut buf) {
            for b in &buf[..n] {
                match reader.get(*b) {
                    Some(Msg::Order(o)) => head.order(o),
                    Some(Msg::Update(c)) => {
                        watchdog.start(WATCHDOG_UPDATE_MS.millis());
                        answer = Some(updater.command(c, cut || out.torch, &mut slots));
                        watchdog.start(WATCHDOG_MS.millis());
                        next = now();
                    }
                    None => {}
                }
            }
        }
        updater.tick(&mut slots);

        ticks += 1;
        if sent == line.bytes().len() {
            if let Some(a) = answer.take() {
                (line, sent) = (a, 0);
            } else if slots.will_restart() && !uart.uart_is_busy() {
                watchdog.start(WATCHDOG_UPDATE_MS.millis());
                slots.restart_now();
            } else if ticks >= LINE_MS * 1000 / TICK_US {
                (line, sent, ticks) = (Line::report(&head.report(), VERSION), 0, 0);
            }
        }
        if let Ok(left) = uart.write_raw(&line.bytes()[sent..]) {
            sent = line.bytes().len() - left.len();
        }
    }
}
