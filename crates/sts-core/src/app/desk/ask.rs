//! What the app asks before it does something: the interface lays it out, the words are here.

use super::{Desk, file_name};
use crate::rules::Act;
use crate::t;

/// Something that cannot be undone, waiting for confirmation.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    /// Cut the file on the card.
    Run(String),
    Delete(String),
    /// Upload the open job under this name; the card has a file with that name.
    Overwrite(String),
    /// Drop the unfinished job.
    Forget,
}

/// What to look at before cutting.
pub fn checklist() -> [&'static str; 3] {
    [t!("The sheet is on the table and fixed"), t!("Work zero or plate corner is correct"), t!("The emergency stop is within reach")]
}

pub enum Ask {
    /// Take control from a device that is sending the job line by line.
    Take,
    /// Close the app during a job.
    Close,
    /// Leave the app (a phone's back key) while it sends the job line by line.
    Leave,
    /// End the app on a phone, where it goes on without being seen.
    Quit,
    /// Start the open job.
    Start,
    /// Go on from the chosen point.
    Resume,
    /// Write an opened backup to the board.
    Restore,
    /// What [`Desk::confirm`] holds.
    Confirm(Confirm),
}

/// What cutting from the SD card means.
pub fn from_card() -> &'static str {
    t!("Written to the card first, then the machine cuts on its own. Continues even if the app closes")
}

pub struct Question {
    pub title: String,
    /// Empty if the title says it all.
    pub text: String,
    /// The button that does it.
    pub yes: &'static str,
    pub enabled: bool,
}

impl Desk {
    pub fn question(&self, ask: &Ask) -> Question {
        let q = |title: String, text: String, yes, enabled| Question { title, text, yes, enabled };
        match ask {
            Ask::Take => {
                let who = self.other_device().unwrap_or(t!("The other device"));
                q(t!("Stop the cut?").into(), t!("{} is cutting right now. If you take control, the cut stops and the torch goes out.", who), t!("Stop and take"), true)
            }
            Ask::Close => {
                let text = if self.ctl.as_ref().is_some_and(|c| c.sd_running()) {
                    t!("The cut is running from the SD card. The machine keeps cutting even if the app is closed.")
                } else {
                    t!("This app is sending the lines. If it closes, the cut stops halfway and the torch goes out.")
                };
                q(t!("Close the app?").into(), text.into(), t!("Close anyway"), true)
            }
            Ask::Leave => {
                let text = t!("This app is sending the lines. If you leave it, the cut pauses and the torch goes out. You can resume when you come back.");
                q(t!("Leave the app?").into(), text.into(), t!("Pause and leave"), true)
            }
            Ask::Quit if self.running() => Question { title: t!("Quit the app?").into(), yes: t!("Quit anyway"), ..self.question(&Ask::Close) },
            Ask::Quit => {
                let text = if self.ctl.is_some() { t!("The connection to the machine ends and the notification goes away.") } else { t!("No machine is connected.") };
                q(t!("Quit the app?").into(), text.into(), t!("Quit"), true)
            }
            Ask::Start => {
                let (title, yes) = if self.dry_run { (t!("Start the dry run?"), t!("Start dry run")) } else { (t!("Start cutting?"), t!("Start cutting")) };
                q(title.into(), String::new(), yes, !self.blocking_issue())
            }
            Ask::Resume => q(t!("Resume where it stopped").into(), t!("Cutting restarts at the blue mark, with a new pierce.").into(), t!("Cut from here"), self.can(Act::Move)),
            Ask::Restore => {
                let n = self.restore.as_ref().map_or(0, Vec::len);
                let text = t!("These values differ from the backup. The others stay as they are.");
                q(t!("Write {} settings to the board?", n), text.into(), t!("Write"), self.can(Act::BoardSettings))
            }
            Ask::Confirm(Confirm::Run(f)) => {
                let text = t!("The board cuts the file by itself: the job continues even if the app closes. Pause and STOP work.");
                q(t!("Cut {}?", file_name(f)), text.into(), t!("Start cutting"), self.can(Act::Move))
            }
            Ask::Confirm(Confirm::Delete(f)) => {
                let text = t!("The file is permanently deleted from the SD card. The file on your computer is not touched.");
                q(t!("Delete {}?", file_name(f)), text.into(), t!("Delete from card"), self.can(Act::Move))
            }
            Ask::Confirm(Confirm::Overwrite(_)) => q(t!("Overwrite?").into(), t!("The card has a file with this name. Uploading replaces it.").into(), t!("Overwrite"), self.can(Act::Move)),
            Ask::Confirm(Confirm::Forget) => q(t!("Discard the unfinished job?").into(), t!("Where the cut stopped is lost. The file stays.").into(), t!("Discard"), true),
        }
    }
}
