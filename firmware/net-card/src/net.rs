//! Network side: accepting connections, being found by name, joining Wi-Fi and the machine's own network.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use core::cell::RefCell;
use core::mem::ManuallyDrop;
use embassy_futures::poll_once;
use embassy_futures::select::{Either, select};
use embassy_net::tcp::TcpSocket;
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{Ipv4Address, Ipv4Cidr, Runner, Stack, StaticConfigV4};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Timer, with_timeout};
use esp_radio::wifi::ap::AccessPointConfig;
use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{AuthenticationMethodConfig, Config, Interface, WifiController};
use sts_gate::Wire;
use sts_gate::lan::{self, Dhcp};

/// Buffers of one connection. The sending side is large because the interface files are.
const RX: usize = 2048;
const TX: usize = 8192;

/// An accepted connection. It borrows the socket buffers; the socket is dropped first, then the buffers.
pub struct Link {
    socket: ManuallyDrop<TcpSocket<'static>>,
    buffers: [*mut [u8]; 2],
}

impl Link {
    fn new(stack: Stack<'static>) -> Self {
        let buffers = [RX, TX].map(|n| Box::into_raw(vec![0; n].into_boxed_slice()));
        // SAFETY: the buffers are given only to this socket and released after it (Drop).
        let mut socket = unsafe { TcpSocket::new(stack, &mut *buffers[0], &mut *buffers[1]) };
        socket.set_nagle_enabled(false);
        socket.set_timeout(Some(Duration::from_secs(10)));
        Self { socket: ManuallyDrop::new(socket), buffers }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // SAFETY: the socket is dropped once, and before the buffers.
        unsafe {
            ManuallyDrop::drop(&mut self.socket);
            self.buffers.iter().for_each(|b| drop(Box::from_raw(*b)));
        }
    }
}

impl Wire for Link {
    fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
        let s = &mut *self.socket;
        if !s.can_recv() {
            return s.may_recv().then_some(0);
        }
        match poll_once(s.read(buf)) {
            core::task::Poll::Ready(Ok(n)) if n > 0 => Some(n),
            core::task::Poll::Pending => Some(0),
            _ => None,
        }
    }
    fn write(&mut self, bytes: &[u8]) -> Option<usize> {
        let s = &mut *self.socket;
        if !s.can_send() {
            return s.may_send().then_some(0);
        }
        match poll_once(s.write(bytes)) {
            core::task::Poll::Ready(Ok(n)) => Some(n),
            core::task::Poll::Pending => Some(0),
            _ => None,
        }
    }
}

/// Connections accepted but not yet taken into the loop.
pub static JOINED: static_cell::StaticCell<Joined> = static_cell::StaticCell::new();
pub type Joined = Channel<NoopRawMutex, Link, 1>;

/// Listens on one port of one network.
#[embassy_executor::task(pool_size = 6)]
pub async fn listen(stack: Stack<'static>, port: u16, joined: &'static Joined) {
    loop {
        stack.wait_link_up().await;
        stack.wait_config_up().await;
        let mut l = Link::new(stack);
        match l.socket.accept(port).await {
            Ok(()) => joined.send(l).await,
            Err(_) => Timer::after_millis(200).await,
        }
    }
}

/// Most connections that can be waiting to close.
pub const CLOSING: usize = 4;

/// Waits for the close so that the last bytes of a finished connection get out.
#[embassy_executor::task(pool_size = CLOSING)]
pub async fn close(mut l: Link) {
    l.socket.close();
    let _ = with_timeout(Duration::from_secs(5), l.socket.flush()).await;
}

#[embassy_executor::task]
pub async fn run_cable(mut r: Runner<'static, embassy_net_wiznet::Device<'static>>) {
    r.run().await;
}

#[embassy_executor::task(pool_size = 2)]
pub async fn run_radio(mut r: Runner<'static, Interface>) {
    r.run().await;
}

/// Answers questions for `sts17.local`.
#[embassy_executor::task(pool_size = 3)]
pub async fn name(stack: Stack<'static>) {
    let group = Ipv4Address::from(lan::MDNS_GROUP);
    let (mut rm, mut tm) = ([PacketMetadata::EMPTY; 4], [PacketMetadata::EMPTY; 2]);
    let (mut rb, mut tb, mut buf) = (vec![0; 1500], [0; 128], vec![0; 1500]);
    let mut s = UdpSocket::new(stack, &mut rm, &mut rb, &mut tm, &mut tb);
    let _ = stack.join_multicast_group(group);
    if s.bind(lan::MDNS_PORT).is_err() {
        return;
    }
    s.set_hop_limit(Some(255));
    loop {
        let Ok((n, _)) = s.recv_from(&mut buf).await else { continue };
        let Some(ip) = address(stack) else { continue };
        if let Some(a) = lan::mdns(&buf[..n], ip) {
            let _ = s.send_to(&a, (group, lan::MDNS_PORT)).await;
        }
    }
}

/// Gives addresses to those who join the machine's own Wi-Fi.
#[embassy_executor::task]
pub async fn dhcp(stack: Stack<'static>) {
    let (mut rm, mut tm) = ([PacketMetadata::EMPTY; 4], [PacketMetadata::EMPTY; 2]);
    let (mut rb, mut tb, mut buf) = ([0; 1200], [0; 600], [0; 600]);
    let mut s = UdpSocket::new(stack, &mut rm, &mut rb, &mut tm, &mut tb);
    let mut leases = Dhcp::default();
    if s.bind(67).is_err() {
        return;
    }
    loop {
        let Ok((n, _)) = s.recv_from(&mut buf).await else { continue };
        if let Some(r) = leases.reply(&buf[..n]) {
            let _ = s.send_to(&r, (Ipv4Address::BROADCAST, 68)).await;
        }
    }
}

pub fn address(stack: Stack<'static>) -> Option<lan::Ip> {
    stack.config_v4().filter(|_| stack.is_link_up()).map(|c| c.address.address().octets())
}

/// Fixed address of our own network.
pub fn own_config() -> embassy_net::Config {
    embassy_net::Config::ipv4_static(StaticConfigV4 { address: Ipv4Cidr::new(lan::AP_IP.into(), 24), gateway: None, dns_servers: Default::default() })
}

/// State shared by the main loop and the Wi-Fi task.
#[derive(Default)]
pub struct Air {
    /// Network to join; empty name: none.
    pub want: (String, String),
    /// Name and password of our own network.
    pub own: (String, String),
    pub cable: bool,
    /// A device is connected.
    pub guest: bool,
    /// Our own network is on.
    pub own_on: bool,
}

/// While our own network is on, the configured one is tried again at this interval.
const RETRY: Duration = Duration::from_secs(60);

async fn until(air: &RefCell<Air>, f: impl Fn(&Air) -> bool) {
    while !f(&air.borrow()) {
        Timer::after_millis(300).await;
    }
}

/// Joins the configured network. With neither a cable nor a configured network the machine opens its own: a phone connects straight to it.
#[embassy_executor::task]
pub async fn air(mut wifi: WifiController<'static>, air: &'static RefCell<Air>) {
    let mut failed = 0;
    loop {
        let (want, own, cable) = {
            let a = air.borrow();
            (a.want.clone(), a.own.clone(), a.cable)
        };
        let set = !want.0.is_empty();
        let open = !cable && (!set || failed >= 2);
        let config = match (open, set) {
            (true, true) => Config::AccessPointStation(station(&want), access_point(&own)),
            (true, false) => Config::AccessPoint(access_point(&own)),
            (false, _) => Config::Station(station(&want)),
        };
        if wifi.set_config(&config).is_err() {
            esp_println::println!("The Wi-Fi setting was refused");
        }
        air.borrow_mut().own_on = open;
        let new = |a: &Air| a.want != want || a.cable != cable;
        if !set {
            until(air, new).await;
            failed = 0;
            continue;
        }
        if open {
            // No search while someone is on our own network: searching changes the channel and would drop them
            let quiet = async {
                Timer::after(RETRY).await;
                until(air, |a| !a.guest).await;
            };
            if let Either::Second(()) = select(quiet, until(air, new)).await {
                failed = 0;
                continue;
            }
        }
        match select(with_timeout(Duration::from_secs(15), wifi.connect_async()), until(air, |a| a.want != want)).await {
            Either::First(Ok(Ok(_))) if open => failed = 0, // our own network closes on the next round
            Either::First(Ok(Ok(_))) => {
                failed = 0;
                select(wifi.wait_for_disconnect_async(), until(air, |a| a.want != want)).await;
            }
            Either::First(_) => failed += 1,
            Either::Second(()) => failed = 0,
        }
        Timer::after_secs(1).await;
    }
}

fn station((ssid, pass): &(String, String)) -> StationConfig {
    StationConfig::default().with_ssid(ssid.as_str().try_into().unwrap_or_default()).with_authentication(auth(pass))
}

fn access_point((ssid, pass): &(String, String)) -> AccessPointConfig {
    AccessPointConfig::default().with_ssid(ssid.as_str().try_into().unwrap_or_default()).with_authentication(auth(pass)).with_channel(6)
}

fn auth(pass: &str) -> AuthenticationMethodConfig {
    match pass.try_into() {
        Ok(p) if !pass.is_empty() => AuthenticationMethodConfig::Wpa2Personal(p),
        _ => AuthenticationMethodConfig::Open,
    }
}
