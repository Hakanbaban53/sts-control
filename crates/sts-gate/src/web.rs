//! Network face of a single connection. Both the app (plain TCP) and a browser (HTTP, WebSocket) can come to the same port; they are
//! told apart by their first bytes. No hardware: incoming bytes are handed in, outgoing ones are taken from [`Conn::out`].

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use sha1::{Digest, Sha1};

/// An interface file downloaded by the browser. `body` is compressed with gzip.
#[derive(Clone, Copy, Debug)]
pub struct File {
    pub path: &'static str,
    pub mime: &'static str,
    /// Changes when the content changes; a browser does not download the same version again.
    pub tag: &'static str,
    pub body: &'static [u8],
}

impl File {
    /// `name`: file name before compression.
    pub fn mime(name: &str) -> &'static str {
        match name.rsplit('.').next() {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript",
            Some("png") => "image/png",
            Some("wasm") => "application/wasm",
            _ => "application/octet-stream",
        }
    }
}

/// WebSocket address of the interface.
pub const WS_PATH: &str = "/connect";
/// If the header of an HTTP request is longer than this the connection is closed.
const HEAD_MAX: usize = 4096;
/// Largest single WebSocket frame.
const FRAME_MAX: usize = 64 * 1024;

#[derive(Default, PartialEq)]
enum Mode {
    /// Not known yet.
    #[default]
    Sniff,
    App,
    Browser,
    /// A file was sent, closes when done.
    Done,
}

#[derive(Default)]
pub struct Conn {
    mode: Mode,
    buf: Vec<u8>,
    /// Bytes for the other side. After them goes [`Conn::file`], if there is one.
    pub out: Vec<u8>,
    pub file: Option<&'static [u8]>,
    closed: bool,
}

impl Conn {
    /// Picks out of the incoming bytes what goes to [`crate::Gate::from_client`].
    pub fn push(&mut self, bytes: &[u8], files: &[File]) -> Vec<u8> {
        if self.mode == Mode::App {
            return bytes.to_vec();
        }
        self.buf.extend_from_slice(bytes);
        if self.mode == Mode::Sniff {
            match self.buf.first() {
                None => {}
                Some(b'A'..=b'Z') => self.http(files),
                Some(_) => {
                    self.mode = Mode::App;
                    return core::mem::take(&mut self.buf);
                }
            }
        }
        if self.mode == Mode::Browser { self.frames() } else { Vec::new() }
    }

    /// Turns the content of [`crate::Out::Client`] into the form to send.
    pub fn send(&mut self, bytes: &[u8]) {
        if self.mode == Mode::Browser { self.frame(2, bytes) } else { self.out.extend_from_slice(bytes) }
    }

    /// Whether the connection should be closed once `out` and `file` have been sent.
    pub fn done(&self) -> bool {
        self.closed || self.mode == Mode::Done
    }

    fn http(&mut self, files: &[File]) {
        let Some(end) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            self.closed |= self.buf.len() > HEAD_MAX;
            return;
        };
        let rest = self.buf.split_off(end + 4);
        let head = String::from_utf8_lossy(&core::mem::replace(&mut self.buf, rest)).into_owned();
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or("").split(' ');
        let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
        let path = path.split(['?', '#']).next().unwrap_or("");
        let header = |name: &str| head.split("\r\n").skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
        if path == WS_PATH
            && let Some(key) = header("Sec-WebSocket-Key")
        {
            let accept = base64(&Sha1::new().chain_update(key).chain_update("258EAFA5-E914-47DA-95CA-C5AB0DC85B11").finalize());
            self.out.extend_from_slice(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").as_bytes());
            self.mode = Mode::Browser;
            return;
        }
        self.mode = Mode::Done;
        let path = if path == "/" { "/index.html" } else { path };
        let file = files.iter().find(|f| f.path == path);
        let head = match (method, file) {
            ("GET" | "HEAD", Some(f)) if header("If-None-Match").is_some_and(|t| t.trim_matches('"') == f.tag) => format!("HTTP/1.1 304 Not Modified\r\nETag: \"{}\"\r\n", f.tag),
            ("GET" | "HEAD", Some(f)) => {
                if method == "GET" {
                    self.file = Some(f.body);
                }
                // no-cache: the version is asked for every time, and nothing is downloaded again if it has not changed
                format!("HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nETag: \"{}\"\r\n", f.mime, f.body.len(), f.tag)
            }
            ("GET" | "HEAD", None) => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n".into(),
            _ => "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n".into(),
        };
        self.out.extend_from_slice(head.as_bytes());
        self.out.extend_from_slice(b"Connection: close\r\n\r\n");
    }

    fn frame(&mut self, op: u8, body: &[u8]) {
        self.out.push(0x80 | op);
        match body.len() {
            n @ 0..126 => self.out.push(crate::frame::len8(n)),
            n @ 126..=0xFFFF => {
                self.out.push(126);
                self.out.extend_from_slice(&crate::frame::len16(n).to_be_bytes());
            }
            n => {
                self.out.push(127);
                self.out.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        self.out.extend_from_slice(body);
    }

    /// Opens the browser's frames. Messages count as a stream of bytes, frame boundaries mean nothing.
    fn frames(&mut self) -> Vec<u8> {
        let mut got = Vec::new();
        while !self.closed {
            let [a, b, rest @ ..] = &self.buf[..] else { break };
            let (n, at) = match b & 0x7F {
                126 => match rest.first_chunk::<2>() {
                    Some(l) => (usize::from(u16::from_be_bytes(*l)), 4),
                    None => break,
                },
                127 => (FRAME_MAX + 1, 0),
                n => (usize::from(n), 2),
            };
            if b & 0x80 == 0 || n > FRAME_MAX {
                self.closed = true; // a browser masks every frame, and our messages are small
                break;
            }
            if self.buf.len() < at + 4 + n {
                break;
            }
            let op = a & 0x0F;
            let mask = [self.buf[at], self.buf[at + 1], self.buf[at + 2], self.buf[at + 3]];
            let body: Vec<u8> = self.buf[at + 4..at + 4 + n].iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m).collect();
            self.buf.drain(..at + 4 + n);
            match op {
                0..=2 => got.extend(body),
                8 => {
                    self.frame(8, &[]);
                    self.closed = true;
                }
                9 => self.frame(10, &body),
                _ => {}
            }
        }
        got
    }
}

fn base64(b: &[u8]) -> String {
    const L: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let v = c.iter().fold(0u32, |a, b| a << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            s.push(if i <= c.len() { char::from(L[(v >> (18 - 6 * i)) as usize & 63]) } else { '=' });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: [File; 1] = [File { path: "/index.html", mime: "text/html", tag: "v1", body: b"PAGE!" }];

    fn ask(req: &str) -> (Conn, String) {
        let mut c = Conn::default();
        for b in req.as_bytes().chunks(7) {
            assert!(c.push(b, &FILES).is_empty());
        }
        let s = String::from_utf8(c.out.clone()).unwrap();
        (c, s)
    }

    #[test]
    fn serves_the_page_once_and_then_says_unchanged() {
        let (c, s) = ask("GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(s.starts_with("HTTP/1.1 200 OK\r\n") && s.contains("Content-Length: 5\r\n") && s.ends_with("\r\n\r\n"));
        assert!(c.done() && c.file == Some(b"PAGE!"));
        let (c, s) = ask("GET /index.html?x=1 HTTP/1.1\r\nif-none-match: \"v1\"\r\n\r\n");
        assert!(s.starts_with("HTTP/1.1 304") && c.file.is_none());
        assert!(ask("GET /../gizli HTTP/1.1\r\n\r\n").1.starts_with("HTTP/1.1 404"));
        assert!(ask("POST / HTTP/1.1\r\n\r\n").1.starts_with("HTTP/1.1 405"));
        assert!(ask(&"GET /".repeat(1000)).0.done(), "a header that never ends");
    }

    #[test]
    fn websocket_carries_the_same_bytes_as_the_app() {
        // The example from RFC 6455
        let (mut c, s) = ask("GET /connect HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n");
        assert!(s.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n") && !c.done());
        c.out.clear();
        let hello = [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
        let mut got = Vec::new();
        for b in [&hello[..], &hello[..]].concat().chunks(3) {
            got.extend(c.push(b, &FILES));
        }
        assert_eq!(got, b"HelloHello");
        c.send(&[7; 300]);
        assert_eq!((&c.out[..4], c.out.len()), (&[0x82, 126, 1, 44][..], 304));
        c.out.clear();
        assert!(c.push(&[0x89, 0x80, 0, 0, 0, 0], &FILES).is_empty());
        assert_eq!(c.out, [0x8A, 0], "a ping is answered");
        c.push(&[0x88, 0x80, 0, 0, 0, 0], &FILES);
        assert!(c.done());
    }

    #[test]
    fn the_app_passes_through_untouched() {
        let mut c = Conn::default();
        assert_eq!(c.push(&[1, 0, 0], &FILES), [1, 0, 0]);
        assert_eq!(c.push(b"GET ", &FILES), b"GET ");
        c.send(b"xy");
        assert_eq!(c.out, b"xy");
    }
}
