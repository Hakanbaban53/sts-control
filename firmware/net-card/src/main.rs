//! Network card (ESP32-C6, 16 MB): connects Ethernet (W5500) and Wi-Fi to the main Pico. Pairing, who is in control and
//! the update rules are in `sts-gate` and are tested on a computer with the real firmware; only the hardware is here.

#![no_std]
#![no_main]

extern crate alloc;

mod flash;
mod net;

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
use embassy_executor::Spawner;
use embassy_net::StackResources;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::pipe::Pipe;
use embassy_time::{Instant, Timer};
use esp_backtrace as _;
use esp_hal::gpio::{DriveMode, Input, InputConfig, Level, Output, OutputConfig, Pull};
use esp_hal::interrupt::Priority;
use esp_hal::rng::Trng;
use esp_hal::spi::master::{Config as SpiConfig, Spi};
use esp_hal::time::{Duration, Rate};
use esp_hal::timer::timg::{MwdtStage, TimerGroup};
use esp_hal::uart::{Config as UartConfig, Uart, UartRx};
use esp_hal::{Async, Blocking};
use esp_radio::wifi::{Interface, WifiController};
use flash::Memory;
use net::{Air, JOINED, Joined, Link};
use sts_gate::update::Updater;
use sts_gate::web::File;
use sts_gate::{Card, Gate, Hub, Net, PORT, Secret, Todo, serial};
use sts_package::{Identity, Keys};

esp_bootloader_esp_idf::esp_app_desc!();

/// The interface given to browsers.
fn files() -> Vec<File> {
    include!(concat!(env!("OUT_DIR"), "/files.rs"))
}

/// Devices that can be connected at the same time.
const CLIENTS_MAX: usize = 6;
/// Sockets on one network: connected and closing devices, the listeners of two ports, name and address services. The card crashes if this is exceeded.
const SOCKETS: usize = CLIENTS_MAX + net::CLOSING + 10;
/// If the data waiting for a device that does not read grows past this, the connection is closed.
const BACKLOG: usize = 16 * 1024;
/// If the main loop hangs for this long the card restarts. Meanwhile the main Pico stops jogging, and a cut from the SD card goes on.
const WATCHDOG: Duration = Duration::from_secs(8);

/// Raw bytes from the main Pico. Read by interrupt: the receiver's own memory fills in 3 ms.
static FROM_BOARD: Pipe<CriticalSectionRawMutex, 4096> = Pipe::new();

#[embassy_executor::task]
async fn read_board(rx: UartRx<'static, Blocking>) {
    let mut rx: UartRx<'static, Async> = rx.into_async();
    let mut b = [0; 128];
    loop {
        // A bad byte is caught by the checksum of the frame
        if let Ok(n) = rx.read_async(&mut b).await {
            FROM_BOARD.write_all(&b[..n]).await;
        }
    }
}

macro_rules! forever {
    ($t:ty, $v:expr) => {{
        static CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        CELL.init($v)
    }};
}

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(esp_hal::clock::CpuClock::max()));
    esp_alloc::heap_allocator!(size: 260 * 1024);
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 64 * 1024); // space left over from the boot program

    // Before anything else: if a broken version hangs at boot, the card restarts and goes back to the old one (Memory::open)
    let mut dog = TimerGroup::new(p.TIMG1).wdt;
    dog.set_timeout(MwdtStage::Stage0, WATCHDOG);
    dog.enable();

    // ---- Pins (docs/pins/esp32.md) ----
    let (sck, mosi, miso) = (p.GPIO6, p.GPIO7, p.GPIO2);
    let (cs, eth_int, eth_rst) = (p.GPIO18, p.GPIO19, p.GPIO20);
    let (board_tx, board_rx) = (p.GPIO21, p.GPIO22); // main Pico GP13, GP12
    let button = Input::new(p.GPIO9, InputConfig::default().with_pull(Pull::Up)); // GND when pressed
    // RUN lines of the Picos: open drain, the Pico's own resistor pulls it up when released
    let open = || OutputConfig::default().with_drive_mode(DriveMode::OpenDrain);
    let (mut main_run, mut head_run) = (Output::new(p.GPIO0, Level::High, open()), Output::new(p.GPIO1, Level::High, open()));
    let mut light = Output::new(p.GPIO3, Level::Low, OutputConfig::default());

    let mut memory = Memory::open(esp_hal::flash::Flash::new(p.FLASH, Default::default()).expect("flash"));

    let timers = TimerGroup::new(p.TIMG0);
    esp_rtos::start(timers.timer0);

    // Line to the main Pico
    let uart = Uart::new(p.UART1, UartConfig::default().with_baudrate(serial::BAUD)).expect("link").with_tx(board_tx).with_rx(board_rx);
    let (rx, tx) = uart.split();
    let mut board_tx = tx.into_async();
    let fast = forever!(esp_rtos::embassy::InterruptExecutor<1>, esp_rtos::embassy::InterruptExecutor::new(p.FROM_CPU_INTR1));
    fast.start(Priority::Priority3).spawn(read_board(rx).unwrap());

    // Wi-Fi. With the radio on the random number generator is truly random; the code is made after that
    let wifi = WifiController::new(p.WIFI, Default::default()).expect("Wi-Fi");
    let random = Trng::try_new().expect("random number generator");
    let (sta, own) = (Interface::station(), Interface::access_point());
    let mac = sta.mac_address();
    let secret = memory.saved.secret.clone().unwrap_or_else(|| {
        let mut b = [0; 10];
        random.read(&mut b);
        let s = Secret::new(b);
        memory.saved.secret = Some(s.clone());
        memory.save();
        s
    });
    let own_name = format!("STS17-{:02X}{:02X}", mac[4], mac[5]);
    // The label is printed from these two lines in production
    esp_println::println!("CODE {}\nQR http://sts17.local/#e={}\nWI-FI {own_name}", secret.text(), secret.text().replace('-', ""));

    let seed = || u64::from(random.random()) << 32 | u64::from(random.random());
    let mut dhcp = embassy_net::DhcpConfig::default();
    dhcp.hostname = sts_gate::lan::HOST.try_into().ok();
    let by_dhcp = || embassy_net::Config::dhcpv4(dhcp.clone());
    let (sta, r) = embassy_net::new(sta, by_dhcp(), forever!(StackResources<SOCKETS>, StackResources::new()), seed());
    spawner.spawn(net::run_radio(r).unwrap());
    let (own, r) = embassy_net::new(own, net::own_config(), forever!(StackResources<SOCKETS>, StackResources::new()), seed());
    spawner.spawn(net::run_radio(r).unwrap());
    spawner.spawn(net::dhcp(own).unwrap());

    // Ethernet. If no W5500 is fitted the card works over Wi-Fi
    let spi = Spi::new(p.SPI2, SpiConfig::default().with_frequency(Rate::from_mhz(26))).expect("SPI").with_sck(sck).with_mosi(mosi).with_miso(miso).into_async();
    let spi = embedded_hal_bus::spi::ExclusiveDevice::new(spi, Output::new(cs, Level::High, OutputConfig::default()), embassy_time::Delay).expect("CS");
    let state = forever!(embassy_net_wiznet::State<4, 4>, embassy_net_wiznet::State::new());
    let mut eth_mac = mac;
    eth_mac[0] |= 2; // local address: so that it does not clash with the Wi-Fi one
    let cable = match embassy_net_wiznet::new::<_, _, embassy_net_wiznet::chip::W5500, _, _, _>(
        eth_mac,
        state,
        spi,
        Input::new(eth_int, InputConfig::default().with_pull(Pull::Up)),
        Output::new(eth_rst, Level::High, OutputConfig::default()),
    )
    .await
    {
        Ok((dev, chip)) => {
            spawner.spawn(run_chip(chip).unwrap());
            let (s, r) = embassy_net::new(dev, by_dhcp(), forever!(StackResources<SOCKETS>, StackResources::new()), seed());
            spawner.spawn(net::run_cable(r).unwrap());
            Some(s)
        }
        Err(_) => {
            esp_println::println!("The Ethernet chip did not answer, Wi-Fi only");
            None
        }
    };

    let joined: &'static Joined = JOINED.init(Joined::new());
    for s in [Some(sta), Some(own), cable].into_iter().flatten() {
        spawner.spawn(net::name(s).unwrap());
        for port in [PORT, 80] {
            spawner.spawn(net::listen(s, port, joined).unwrap());
        }
    }
    let air = &*forever!(RefCell<Air>, RefCell::new(Air { want: (memory.saved.ssid.clone(), memory.saved.pass.clone()), own: (own_name, secret.text()), ..Air::default() }));
    spawner.spawn(net::air(wifi, air).unwrap());

    let up = Updater::new(Identity::test_machine(), Keys::built_in(), sts_package::this_version().0);
    let mut hub: Hub<Link> = Hub::new(Gate::new(secret, &memory.saved.devices, up), BACKLOG);
    let now = || Instant::now().as_micros() as f64 / 1e6;
    hub.gate.boot(&mut memory, now());

    let (mut to_board, mut from_board) = (serial::Tx::default(), serial::Rx::default());
    let mut buf = [0u8; 2048];
    let files = files();
    let mut dirty = false;
    let mut pressed = false;
    loop {
        dog.feed();
        let t = now();
        while let Ok(l) = joined.try_receive() {
            if hub.len() < CLIENTS_MAX {
                let mut nonce = [0; 16];
                random.read(&mut nonce);
                hub.join(l, nonce, t);
            }
        }
        let gone = hub.read(&files, &mut buf, t);
        while let Ok(n) = FROM_BOARD.try_read(&mut buf) {
            let mut data = Vec::new();
            from_board.push(&buf[..n], &mut data);
            hub.gate.from_board(&data, t);
        }
        hub.gate.tick(t);
        hub.gate.update(&mut memory, t);

        let mut todo = Vec::new();
        let done = hub.write(&mut todo, t);
        let mut line = Vec::new();
        for x in todo {
            match x {
                Todo::Board(b) => to_board.send(&b, t, &mut line),
                Todo::Save(b) => {
                    memory.saved.devices = b;
                    dirty = true;
                }
                Todo::Wifi { ssid, pass } => {
                    air.borrow_mut().want = (ssid.clone(), pass.clone());
                    (memory.saved.ssid, memory.saved.pass) = (ssid, pass);
                    dirty = true;
                }
                Todo::Reset(c) => {
                    esp_println::println!("The Pico does not answer, restarting it: {}", c.name());
                    let run = if c == Card::Head { &mut head_run } else { &mut main_run };
                    run.set_low();
                    Timer::after_millis(20).await;
                    run.set_high();
                }
                Todo::Restart => {
                    let _ = board_tx.flush_async().await;
                    esp_hal::system::software_reset();
                }
            }
        }
        to_board.beat(t, &mut line);
        let mut rest = &line[..];
        while let Ok(n @ 1..) = board_tx.write_async(rest).await {
            rest = &rest[n..];
            if rest.is_empty() {
                break;
            }
        }
        for l in gone.into_iter().chain(done) {
            if let Ok(task) = net::close(l) {
                spawner.spawn(task); // closed at once if there is no room
            }
        }
        if dirty && hub.gate.calm() {
            dirty = !memory.save();
        }

        // Pairing button and light: blinks fast while pairing is open, slowly with no device connected, steady when there is one
        let down = button.is_low();
        if down && !pressed {
            hub.gate.open_pairing(t);
        }
        pressed = down;
        let ms = Instant::now().as_millis();
        let on = if hub.gate.pairing_left(t).is_some() { ms % 250 < 125 } else { !hub.is_empty() || ms % 2000 < 100 };
        light.set_level(on.into());

        hub.gate.set_net({
            let mut a = air.borrow_mut();
            let ip = cable.and_then(net::address);
            (a.cable, a.guest) = (ip.is_some(), !hub.is_empty());
            Net { cable: ip, wifi: net::address(sta), own: a.own_on.then(|| a.own.0.clone()), ssid: a.want.0.clone() }
        });
        Timer::after_millis(2).await;
    }
}

type Chip = embassy_net_wiznet::Runner<
    'static,
    embassy_net_wiznet::chip::W5500,
    embedded_hal_bus::spi::ExclusiveDevice<Spi<'static, Async>, Output<'static>, embassy_time::Delay>,
    Input<'static>,
    Output<'static>,
>;

#[embassy_executor::task]
async fn run_chip(chip: Chip) {
    chip.run().await;
}
