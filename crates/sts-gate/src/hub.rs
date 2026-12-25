//! The loop of the connections: carries incoming bytes to the [`Gate`] and hands out what has to go. Both the network card and
//! its counterpart on a computer use this; they only supply the [`Wire`].

use crate::web::{Conn, File};
use crate::{Card, Gate, Nonce, Out};
use alloc::string::String;
use alloc::vec::Vec;

/// A connection that reads and writes without waiting.
pub trait Wire {
    /// Number of bytes read; 0 if there are none right now, `None` if the connection has ended.
    fn read(&mut self, buf: &mut [u8]) -> Option<usize>;
    fn write(&mut self, bytes: &[u8]) -> Option<usize>;
}

/// Work for the outer layer.
#[derive(Debug, PartialEq)]
pub enum Todo {
    /// Write to grblHAL (in order).
    Board(Vec<u8>),
    /// Write the paired devices to permanent memory.
    Save(Vec<u8>),
    /// Restart the network card.
    Restart,
    /// A short pulse on the Pico's reset (RUN) line.
    Reset(Card),
    /// Save the Wi-Fi setting and connect.
    Wifi { ssid: String, pass: String },
}

struct Peer<W> {
    id: u32,
    wire: W,
    conn: Conn,
    /// When something was last asked for or sent on.
    moved: f64,
}

/// A browser that asked for a file and takes nothing of it for this long is gone. It would hold one of the few places for good.
const STUCK_S: f64 = 20.0;

pub struct Hub<W> {
    pub gate: Gate,
    peers: Vec<Peer<W>>,
    next: u32,
    /// If the data waiting for a device that does not read grows past this, the connection is closed.
    backlog: usize,
}

impl<W: Wire> Hub<W> {
    pub fn new(gate: Gate, backlog: usize) -> Self {
        Self { gate, peers: Vec::new(), next: 1, backlog }
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    pub fn join(&mut self, wire: W, nonce: Nonce, now: f64) {
        self.gate.connect(self.next, nonce, now);
        self.peers.push(Peer { id: self.next, wire, conn: Conn::default(), moved: now });
        self.next += 1;
    }

    /// Gives everything that arrived to the `Gate`. Returns the connections that ended.
    pub fn read(&mut self, files: &[File], buf: &mut [u8], now: f64) -> Vec<W> {
        let mut gone = Vec::new();
        for p in &mut self.peers {
            loop {
                match p.wire.read(buf) {
                    Some(0) => break,
                    Some(n) => {
                        p.moved = now;
                        let got = p.conn.push(&buf[..n], files);
                        self.gate.from_client(p.id, &got, now);
                        if p.conn.file.is_some() {
                            self.gate.disconnect(p.id, now); // a browser downloading files: the login time does not count
                        }
                    }
                    None => {
                        gone.push(p.id);
                        break;
                    }
                }
            }
        }
        self.drop_peers(&gone, now)
    }

    /// Sends what is waiting. `todo`: work for the outer layer; returns the connections to close.
    pub fn write(&mut self, todo: &mut Vec<Todo>, now: f64) -> Vec<W> {
        let mut close = Vec::new();
        for o in self.gate.take_out() {
            match o {
                Out::Board(b) => todo.push(Todo::Board(b)),
                Out::Client(id, b) => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.conn.send(&b);
                    }
                }
                Out::Close(id) => close.push(id),
                Out::Save(b) => todo.push(Todo::Save(b)),
                Out::Restart => todo.push(Todo::Restart),
                Out::Reset(c) => todo.push(Todo::Reset(c)),
                Out::Wifi { ssid, pass } => todo.push(Todo::Wifi { ssid, pass }),
            }
        }
        for p in &mut self.peers {
            loop {
                let from_file = p.conn.out.is_empty();
                let part = if from_file { p.conn.file.unwrap_or_default() } else { &p.conn.out };
                if part.is_empty() {
                    if p.conn.done() {
                        close.push(p.id);
                    }
                    break;
                }
                let sent = p.wire.write(part);
                if sent.is_some_and(|n| n > 0) {
                    p.moved = now;
                }
                match sent {
                    Some(0) if p.conn.out.len() < self.backlog && (p.conn.file.is_none() || now - p.moved < STUCK_S) => break,
                    None | Some(0) => {
                        close.push(p.id);
                        break;
                    }
                    Some(n) if from_file => p.conn.file = Some(&p.conn.file.unwrap_or_default()[n..]),
                    Some(n) => {
                        p.conn.out.drain(..n);
                    }
                }
            }
        }
        self.drop_peers(&close, now)
    }

    fn drop_peers(&mut self, ids: &[u32], now: f64) -> Vec<W> {
        ids.iter().for_each(|&id| self.gate.disconnect(id, now));
        self.peers.extract_if(.., |p| ids.contains(&p.id)).map(|p| p.wire).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Secret;
    use crate::update::Updater;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::RefCell;

    /// A slow browser that takes at most 100 bytes per round.
    struct Slow(&'static [u8], Rc<RefCell<Vec<u8>>>, bool);

    impl Wire for Slow {
        fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
            let b = core::mem::take(&mut self.0);
            buf[..b.len()].copy_from_slice(b);
            Some(b.len())
        }
        fn write(&mut self, bytes: &[u8]) -> Option<usize> {
            self.2 = !self.2;
            let n = if self.2 { bytes.len().min(100) } else { 0 };
            self.1.borrow_mut().extend_from_slice(&bytes[..n]);
            Some(n)
        }
    }

    #[test]
    fn a_slow_download_is_not_cut() {
        let up = Updater::new(sts_package::Identity::test_machine(), sts_package::Keys::built_in(), "0");
        let mut h = Hub::new(Gate::new(Secret::new([1; 10]), &[], up), 1000);
        let got = Rc::new(RefCell::new(Vec::new()));
        h.join(Slow(b"GET /a HTTP/1.1\r\n\r\n", got.clone(), false), [0; 16], 0.0);
        let body: &'static [u8] = vec![7; 20_000].leak();
        let files = [File { path: "/a", mime: "x", tag: "1", body }];
        let mut done = 0;
        for i in 0..400 {
            let now = f64::from(i) * 0.1;
            h.read(&files, &mut [0; 256], now);
            h.gate.tick(now);
            done += h.write(&mut Vec::new(), now).len();
        }
        assert!(got.borrow().ends_with(body) && done == 1, "{}", got.borrow().len());
    }

    /// Asks for a file and never takes a byte of it.
    struct Stuck(&'static [u8]);

    impl Wire for Stuck {
        fn read(&mut self, buf: &mut [u8]) -> Option<usize> {
            let b = core::mem::take(&mut self.0);
            buf[..b.len()].copy_from_slice(b);
            Some(b.len())
        }
        fn write(&mut self, _: &[u8]) -> Option<usize> {
            Some(0)
        }
    }

    #[test]
    fn a_download_nobody_takes_gives_its_place_back() {
        let up = Updater::new(sts_package::Identity::test_machine(), sts_package::Keys::built_in(), "0");
        let mut h = Hub::new(Gate::new(Secret::new([1; 10]), &[], up), 1000);
        h.join(Stuck(b"GET /a HTTP/1.1\r\n\r\n"), [0; 16], 0.0);
        let files = [File { path: "/a", mime: "x", tag: "1", body: b"page" }];
        for i in 0..600 {
            let now = f64::from(i) * 0.1;
            h.read(&files, &mut [0; 256], now);
            h.gate.tick(now);
            h.write(&mut Vec::new(), now);
        }
        assert!(h.is_empty());
    }
}
