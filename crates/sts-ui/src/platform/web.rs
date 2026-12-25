//! Network connection of the browser version: to the network card over WebSocket, with the same messages as the app.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use sts_core::controller::Transport;
use sts_core::{applog, t};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

#[derive(Default)]
struct Inbox {
    data: VecDeque<u8>,
    /// What was written before the connection was up.
    wait: Vec<u8>,
    closed: bool,
}

pub struct Ws {
    ws: WebSocket,
    addr: String,
    inbox: Rc<RefCell<Inbox>>,
    _on: [Closure<dyn FnMut(MessageEvent)>; 3],
}

impl Ws {
    pub fn open(addr: &str) -> io::Result<Self> {
        let addr = addr.trim().to_string();
        let ws = WebSocket::new(&format!("ws://{addr}{}", sts_core::WS_PATH)).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        ws.set_binary_type(BinaryType::Arraybuffer);
        let inbox = Rc::<RefCell<Inbox>>::default();
        let i = inbox.clone();
        let message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            if let Ok(b) = e.data().dyn_into::<js_sys::ArrayBuffer>() {
                i.borrow_mut().data.extend(js_sys::Uint8Array::new(&b).to_vec());
            }
        });
        let (i, w) = (inbox.clone(), ws.clone());
        let open = Closure::<dyn FnMut(MessageEvent)>::new(move |_| {
            let first = std::mem::take(&mut i.borrow_mut().wait);
            let _ = w.send_with_u8_array(&first);
        });
        let i = inbox.clone();
        let close = Closure::<dyn FnMut(MessageEvent)>::new(move |_| i.borrow_mut().closed = true);
        ws.set_onmessage(Some(message.as_ref().unchecked_ref()));
        ws.set_onopen(Some(open.as_ref().unchecked_ref()));
        ws.set_onclose(Some(close.as_ref().unchecked_ref()));
        Ok(Self { ws, addr, inbox, _on: [message, open, close] })
    }
}

impl Drop for Ws {
    fn drop(&mut self) {
        self.ws.set_onmessage(None);
        self.ws.set_onopen(None);
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}

impl Transport for Ws {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        if self.ws.ready_state() == WebSocket::CONNECTING {
            self.inbox.borrow_mut().wait.extend_from_slice(data);
            return Ok(());
        }
        self.ws.send_with_u8_array(data).map_err(|_| io::ErrorKind::ConnectionAborted.into())
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut i = self.inbox.borrow_mut();
        let n = i.data.len().min(buf.len());
        i.data.drain(..n).zip(buf).for_each(|(b, o)| *o = b);
        if n == 0 && i.closed { Err(io::Error::new(io::ErrorKind::ConnectionAborted, t!("connection closed"))) } else { Ok(n) }
    }
    fn name(&self) -> String {
        t!("Network {}", self.addr)
    }
}

/// The log lasts as long as the page. If the app crashes its buttons are dead, so the end of the log waits in the browser for the next visit.
pub fn start_log() {
    const KEY: &str = "sts-crash";
    const KEEP: usize = 1000;
    let store = || web_sys::window()?.local_storage().ok()?;
    if let Some(s) = store()
        && let Ok(Some(text)) = s.get_item(KEY)
    {
        applog::recall(&text);
        let _ = s.remove_item(KEY);
    }
    applog::start("browser");
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        before(p);
        let text = applog::text();
        let from = text.split_inclusive('\n').rev().take(KEEP).map(str::len).sum::<usize>();
        let _ = store().map(|s| s.set_item(KEY, &text[text.len() - from..]));
    }));
}

/// Name shown on other devices: "Android 3F". A browser does not tell the phone's model; the number at the end tells two devices of a kind apart.
pub fn device_name(id: u8) -> Option<String> {
    let agent = web_sys::window()?.navigator().user_agent().ok()?;
    let os = ["iPhone", "iPad", "Android", "Windows", "Mac", "Linux"].into_iter().find(|o| agent.contains(o))?;
    Some(format!("{os} {id:02X}"))
}

/// Address the page came from: the network card hands the page out itself.
pub fn host() -> Option<String> {
    let l = web_sys::window()?.location();
    // from an https page the browser does not allow connecting to the machine (unencrypted)
    (l.protocol().ok()? == "http:").then(|| l.host().ok()).flatten()
}

/// The link of the QR, if the page was opened with it. The code is removed from the address bar once read.
pub fn scanned() -> Option<String> {
    let host = host()?;
    let w = web_sys::window()?;
    let hash = w.location().hash().ok()?;
    if hash.is_empty() {
        return None;
    }
    let _ = w.history().ok()?.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some("/"));
    Some(format!("http://{host}/{hash}"))
}

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    /// In `index.html`: a small window with a real text field; gives the text, or nothing if it was closed.
    #[wasm_bindgen(js_name = stsPaste, catch)]
    fn sts_paste(title: &str, ok: &str, cancel: &str, dark: bool) -> Result<js_sys::Promise, wasm_bindgen::JsValue>;
}

/// A page that came over plain http may not read the clipboard, and the app is a drawing: the browser has no field there to offer its own
/// "Paste" on. So a real field is shown for a moment.
pub fn ask_paste(ctx: egui::Context, id: egui::Id) {
    let dark = ctx.global_style().visuals.dark_mode;
    let Ok(answer) = sts_paste(t!("Hold your finger on the box and tap Paste, the text then goes into the app."), t!("OK"), t!("Cancel"), dark) else { return };
    // The field in the drawing lets go of the keyboard: on a phone it would come up over the result
    ctx.memory_mut(|m| m.surrender_focus(id));
    wasm_bindgen_futures::spawn_local(async move {
        if let Some(text) = wasm_bindgen_futures::JsFuture::from(answer).await.ok().and_then(|t| t.as_string()) {
            crate::paste::give(&ctx, id, text);
        }
    });
}
