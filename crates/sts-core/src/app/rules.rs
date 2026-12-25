//! Where things are kept and when they may be done: all in one list ([`RULES`]).
//!
//! Buttons, keys and pages do not write their own conditions, they ask [`Desk::can`](crate::desk::Desk::can). For a new setting or action
//! one row here is enough. The real barrier is still in `Controller` and on the network card; this makes the screen say the same as they do.

use crate::t;

/// Actions and groups of settings that can be locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Everything that needs the machine at rest: start, go to zero, frame, set zero, save a plate corner.
    Move,
    Jog,
    /// Pausing and resuming the job that runs, and its speed.
    Steer,
    /// `$` settings written to the board.
    BoardSettings,
    /// A command typed by hand.
    Console,
    Firmware,
    /// Opening a file, placement, clearing plate corners: the job on screen changes, not the machine.
    Plan,
    /// Pierce, speed, cut chart, the operator PIN itself.
    Prefs,
    Counters,
    Disconnect,
    ReleaseControl,
    /// Removing a paired device.
    Devices,
    /// The Wi-Fi the machine joins.
    Wifi,
    /// Sending an update package to the network card and installing it.
    Package,
    /// Installing a new version of this app: it ends and opens again.
    Upgrade,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    Device,
    Board,
}

/// What prevents an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    NoLink,
    LinkLost,
    Watching,
    /// Not done over the network.
    UsbOnly,
    Running,
    /// A file on the card is being read: the drawing is about to change.
    Reading,
    /// Not at rest, whoever moves it.
    Moving,
    NotReady,
    Updating,
    /// The operator PIN is on and has not been entered.
    Operator,
    /// The cards have different package versions: a half-finished update.
    Versions,
}

impl Lock {
    pub fn text(self) -> &'static str {
        match self {
            Lock::NoLink => t!("Machine not connected."),
            Lock::LinkLost => t!("Connection lost."),
            Lock::Watching => t!("This device does not have control. Take control on the Machine page to change this."),
            Lock::UsbOnly => t!("Only possible over the USB cable."),
            Lock::Running => t!("Cannot be changed while a job is running."),
            Lock::Moving => t!("Possible once the machine has stopped."),
            Lock::Reading => t!("The file is being read from the card."),
            Lock::Operator => t!("Settings are locked. Enter the operator PIN on the System page."),
            Lock::Updating => t!("An update is being installed."),
            Lock::Versions => t!("The boards run different versions. Install the update package again on the System page."),
            Lock::NotReady => t!("Possible once the machine is ready. If there is an alarm, unlock first."),
        }
    }
}

/// Lock reasons are tried in the given order; the first match is shown.
const RULES: [(Act, Store, &[Lock]); 15] = {
    use Lock::*;
    [
        (Act::Move, Store::Board, &[NoLink, LinkLost, Updating, Versions, Watching, Running, Reading, NotReady]),
        (Act::Jog, Store::Board, &[NoLink, LinkLost, Updating, Watching, Running]),
        (Act::Steer, Store::Board, &[NoLink, LinkLost, Watching]),
        (Act::BoardSettings, Store::Board, &[Operator, NoLink, LinkLost, Updating, Watching, Running]),
        (Act::Console, Store::Board, &[Operator, NoLink, LinkLost, Updating, Watching, Running]),
        // An empty board that is not connected can be flashed too (BOOTSEL)
        (Act::Firmware, Store::Board, &[Operator, Watching, UsbOnly, Running]),
        (Act::Plan, Store::Device, &[Running]),
        (Act::Prefs, Store::Device, &[Operator]),
        (Act::Counters, Store::Device, &[Operator]),
        (Act::Disconnect, Store::Device, &[Running]),
        (Act::ReleaseControl, Store::Board, &[NoLink, LinkLost, Watching, Running]),
        (Act::Devices, Store::Board, &[Operator, NoLink, LinkLost, Watching]),
        // Changing the network can break the connection
        (Act::Wifi, Store::Board, &[Operator, NoLink, LinkLost, Updating, Watching, Running]),
        (Act::Package, Store::Board, &[Operator, NoLink, LinkLost, Updating, Watching, Running, NotReady]),
        (Act::Upgrade, Store::Device, &[Operator, Updating, Running, Moving]),
    ]
};

/// The state the rules look at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub linked: bool,
    pub lost: bool,
    pub watching: bool,
    pub network: bool,
    pub running: bool,
    pub reading: bool,
    /// Any motion or pause, a job of this app or not.
    pub moving: bool,
    pub ready: bool,
    pub updating: bool,
    pub versions_differ: bool,
    /// Behind the operator PIN.
    pub locked: bool,
}

pub fn store(act: Act) -> Store {
    RULES.iter().find(|r| r.0 == act).map_or(Store::Board, |r| r.1)
}

pub fn lock(act: Act, f: Facts) -> Option<Lock> {
    let Some((_, _, why)) = RULES.iter().find(|r| r.0 == act) else { return Some(Lock::NoLink) };
    why.iter().copied().find(|l| match l {
        Lock::NoLink => !f.linked,
        Lock::LinkLost => f.lost,
        Lock::Watching => f.watching,
        Lock::UsbOnly => f.network,
        // A watching device can disconnect whenever it likes, the job is not its own
        Lock::Running => f.running && !(act == Act::Disconnect && f.watching),
        Lock::Reading => f.reading,
        Lock::Moving => f.moving,
        Lock::NotReady => !f.ready,
        Lock::Updating => f.updating,
        Lock::Versions => f.versions_differ,
        Lock::Operator => f.locked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: Facts =
        Facts { linked: true, lost: false, watching: false, network: false, running: false, reading: false, moving: false, ready: true, updating: false, versions_differ: false, locked: false };

    #[test]
    fn everything_is_open_on_an_idle_usb_machine() {
        assert!(RULES.iter().all(|r| lock(r.0, IDLE).is_none()));
    }

    #[test]
    fn a_watcher_cannot_touch_anything_on_the_board() {
        let f = Facts { watching: true, network: true, ..IDLE };
        for (act, st, _) in RULES {
            assert_eq!(lock(act, f) == Some(Lock::Watching), st == Store::Board, "{act:?}");
        }
        assert_eq!(lock(Act::Disconnect, Facts { running: true, ..f }), None);
        assert_eq!(lock(Act::Steer, Facts { running: true, ready: false, locked: true, ..IDLE }), None, "whoever runs the job can always pause it");
    }

    #[test]
    fn the_operator_can_cut_but_not_change_settings() {
        let f = Facts { locked: true, ..IDLE };
        for a in [Act::Move, Act::Jog, Act::Plan, Act::Disconnect, Act::ReleaseControl] {
            assert_eq!(lock(a, f), None, "{a:?}");
        }
        for a in [Act::BoardSettings, Act::Console, Act::Firmware, Act::Prefs, Act::Counters, Act::Devices, Act::Wifi, Act::Package, Act::Upgrade] {
            assert_eq!(lock(a, f), Some(Lock::Operator), "{a:?}");
        }
    }

    #[test]
    fn nothing_moves_while_updating_or_with_mixed_versions() {
        let f = Facts { updating: true, network: true, ..IDLE };
        for a in [Act::Move, Act::Jog, Act::BoardSettings, Act::Console, Act::Package] {
            assert_eq!(lock(a, f), Some(Lock::Updating), "{a:?}");
        }
        let f = Facts { versions_differ: true, network: true, ..IDLE };
        assert_eq!(lock(Act::Move, f), Some(Lock::Versions));
        assert_eq!(lock(Act::Package, f), None, "the way to fix it must stay open");
    }

    #[test]
    fn the_app_is_replaced_only_while_the_machine_stands() {
        assert_eq!(lock(Act::Upgrade, Facts::default()), None, "without a machine there is nothing to disturb");
        assert_eq!(lock(Act::Upgrade, Facts { ready: false, ..IDLE }), None, "nor in an alarm");
        assert_eq!(lock(Act::Upgrade, Facts { running: true, moving: true, ..IDLE }), Some(Lock::Running));
        // Also when another device moves it, or a hand motion is on its way
        assert_eq!(lock(Act::Upgrade, Facts { watching: true, moving: true, ..IDLE }), Some(Lock::Moving));
        assert_eq!(lock(Act::Upgrade, Facts { updating: true, ..IDLE }), Some(Lock::Updating));
    }

    #[test]
    fn firmware_goes_over_usb_only_and_works_on_an_empty_board() {
        assert_eq!(lock(Act::Firmware, Facts { network: true, ..IDLE }), Some(Lock::UsbOnly));
        assert_eq!(lock(Act::Firmware, Facts::default()), None);
        assert_eq!(lock(Act::BoardSettings, Facts::default()), Some(Lock::NoLink));
        assert_eq!(lock(Act::BoardSettings, Facts { running: true, ..IDLE }), Some(Lock::Running));
    }
}
