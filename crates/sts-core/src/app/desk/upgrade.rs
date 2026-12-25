//! A new version of the app itself: when it is looked for, and that nothing is installed while the machine works.

use super::Desk;
use crate::controller::Tone;
use crate::rules::Act;
use crate::t;
use crate::updater::{How, News, Source, Step};

impl Desk {
    /// Starts looking for new versions. Tests that do not call this never touch the network.
    pub fn watch_versions(&mut self, from: Option<Source>, how: Option<How>) {
        if let Some(dir) = crate::data_dir() {
            self.updater.start(from, dir.join("update"), how);
        }
    }

    /// The screen is told what came of it.
    pub(super) fn watch_updater(&mut self) {
        let Some(news) = self.updater.poll(self.now, self.set.look_for_versions, self.set.trial_versions) else { return };
        let (text, tone, long) = match news {
            News::Found(v) => (t!("Version {} is available. It can be downloaded on the System page.", v), Tone::Good, 10.0),
            News::Ready(v) => (t!("Version {} is downloaded and can be installed.", v), Tone::Good, 10.0),
            News::Updated(v) => (t!("The app was updated to version {}.", v), Tone::Good, 10.0),
            News::NotUpdated(v) => (t!("Version {} was not installed, this is still the old one.", v), Tone::Bad, 10.0),
            News::Failed(why) => (why, Tone::Bad, 10.0),
        };
        self.say(text, tone, long);
    }

    /// Installs the downloaded version. From here until the app has ended nothing can be started on the machine (`Facts::updating`).
    pub fn install_version(&mut self) {
        if !self.refused(Act::Upgrade) {
            self.updater.install();
        }
    }

    /// The new version is in its place: the window closes, `updater::reopen` does the rest.
    pub fn leaving(&self) -> bool {
        self.updater.step == Step::Leaving
    }
}
