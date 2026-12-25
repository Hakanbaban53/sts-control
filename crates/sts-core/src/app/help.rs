//! Explanations on the pages that do not depend on what the machine does, all in one table.
//! What does depend on it is in `desk/notes.rs`.

use crate::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Help {
    /// What a page would show if the machine were connected.
    CardUnlinked,
    SettingsUnlinked,
    BoardUnlinked,
    PlateUnlinked,
    /// What a button does.
    Frame,
    DryRun,
    StartInMiddle,
    ResetPlacement,
    SaveBackup,
    LoadBackup,
    /// How something is done.
    Plate,
    Pairing,
    PairButton,
    Flash,
    Install,
    /// What is missing.
    NoBoard,
    NoFiles,
    NoFileAccess,
    NothingToUpload,
    NoEvents,
    NoCardSupport,
}

impl Help {
    pub fn text(self) -> &'static str {
        match self {
            Help::CardUnlinked => t!("Cutting files on the card appear here once connected."),
            Help::SettingsUnlinked => t!("Speed, acceleration, step and motor settings appear here once connected."),
            Help::BoardUnlinked => t!("Board information appears here once connected over USB."),
            Help::PlateUnlinked => t!("Points are taken from the torch position. Connect to the machine first."),
            Help::Frame => t!("Goes around with the torch off: is the sheet large enough"),
            Help::DryRun => t!("Follows the whole path without lighting the torch"),
            Help::StartInMiddle => t!("Continues the cut from the point you choose"),
            Help::ResetPlacement => t!("Restores the placement from the file"),
            Help::SaveBackup => t!("Writes all machine settings to a file"),
            Help::LoadBackup => t!("Shows what differs before writing anything"),
            Help::Plate => {
                t!(
                    "If the sheet lies at an angle, move the torch to its corners and save them in any order. Two corners (bottom or left edge) give the angle; a third also measures the sheet. Job zero is the sheet's lower left corner."
                )
            }
            Help::Pairing => t!("For the first connection press the pair button on the machine and enter the code from the label within 2 minutes."),
            Help::Flash => t!("Switch off the motor drivers and the plasma source while updating. Machine settings are kept."),
            Help::Install => t!("Do not switch the machine off while installing. Torch and motion stay locked."),
            Help::NoBoard if cfg!(target_os = "android") => t!("No board found. Plug it in with an OTG adapter; on some phones OTG is also turned on in the settings."),
            Help::NoBoard => t!("No board found. It appears here when plugged in. If not, try another cable, some only charge."),
            Help::PairButton => t!("Waiting for the pair button on the machine. This device connects by itself as soon as it is pressed."),
            Help::NoFiles => t!("No MPG, CAM, NC or G-code files in this folder."),
            Help::NoFileAccess => t!("The phone shows this app only folders, not the files in them. Allow access to all files on the page that opens, then come back."),
            Help::NothingToUpload => t!("Open a cutting file first. It is written to the card with placement and plate alignment applied."),
            Help::NoEvents => t!("Connections, jobs, alarms and changed settings are listed here with their time."),
            Help::NoCardSupport => t!("This firmware has no SD card support"),
        }
    }
}
