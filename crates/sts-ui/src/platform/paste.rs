//! Pasting into a text field from its menu or its button. The shortcut (Ctrl+V) comes in through eframe on its own.

use egui::{Context, Id};
use std::cell::RefCell;

thread_local! {
    /// Text on its way to the field that asked for it. In a browser the answer comes some frames later.
    static COMING: RefCell<Option<(Id, String)>> = const { RefCell::new(None) };
}

/// Asks for the text on the system's clipboard, for the field `id`.
pub fn ask(ctx: &Context, id: Id) {
    #[cfg(desktop)]
    {
        // Comes as if the shortcut had been pressed, to the field with the keyboard
        ctx.memory_mut(|m| m.request_focus(id));
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
    #[cfg(target_os = "android")]
    match sts_core::android::clipboard() {
        Ok(text) => give(ctx, id, text),
        Err(e) => log::warn!("reading the clipboard: {e}"),
    }
    #[cfg(target_arch = "wasm32")]
    crate::web::ask_paste(ctx.clone(), id);
}

pub fn give(ctx: &Context, id: Id, text: String) {
    COMING.set(Some((id, text)));
    ctx.request_repaint();
}

/// The text that came for this field, on one line.
pub fn take(id: Id) -> Option<String> {
    COMING.with_borrow_mut(|c| c.take_if(|(to, _)| *to == id)).map(|(_, text)| text.trim().replace(['\r', '\n'], " "))
}
