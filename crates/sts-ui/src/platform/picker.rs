//! The system's own file dialogs, open while the window goes on.
//!
//! Lines, the position and STOP go through the loop that draws the window. A dialog that this loop waits for would hold all of them up,
//! and after a few seconds the system would call the app frozen. So a dialog is a future, looked at once in every frame.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake};

/// The second click of a double click comes sooner than this many seconds: it opens nothing.
const DOUBLE_S: f64 = 1.0;

struct Open<T> {
    dialog: Pin<Box<dyn Future<Output = Option<PathBuf>>>>,
    what: T,
    since: f64,
}

/// The dialogs that are open, each with what it was opened for.
///
/// There may be several. This window goes on, so the user can go back to it and lose the dialog behind it, and no system lets us raise or
/// close it. If the button then said that a dialog is open already, no file could be opened until the app is restarted. So pressing it again
/// opens a new one in front, and the lost one still works if it is found.
pub struct Pickers<T>(Vec<Open<T>>);

impl<T> Default for Pickers<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Pickers<T> {
    /// `dialog` gives the chosen path, or none if it was cancelled. It is opened by the next [`Self::answer`].
    /// Do not give it a parent window (`set_parent`): the system may then keep clicks from that window, and STOP is in it.
    pub fn open(&mut self, dialog: impl Future<Output = Option<PathBuf>> + 'static, what: T, now: f64) {
        if self.0.last().is_none_or(|o| now - o.since > DOUBLE_S) {
            self.0.push(Open { dialog: Box::pin(dialog), what, since: now });
        }
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// What was chosen, if a dialog was closed. Called in every frame, so on the thread of the window: macOS opens dialogs only there.
    /// A closed dialog asks for a new frame by itself.
    pub fn answer(&mut self, ctx: &egui::Context) -> Option<(PathBuf, T)> {
        let waker = Arc::new(Redraw(ctx.clone())).into();
        let mut i = 0;
        while let Some(o) = self.0.get_mut(i) {
            let Poll::Ready(path) = o.dialog.as_mut().poll(&mut Context::from_waker(&waker)) else {
                i += 1;
                continue;
            };
            let what = self.0.remove(i).what;
            if let Some(path) = path {
                ctx.request_repaint(); // it is taken after drawing, and another one may be ready
                return Some((path, what));
            }
        }
        None
    }
}

struct Redraw(egui::Context);

impl Wake for Redraw {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }
}
