//! Cutting preferences, counters and the identity of this device. The machine's own `$` settings are not here but on the board.

use crate::auth;
use crate::remote::{Me, random};
use crate::shop::{Counters, CutRow};
use crate::{DeviceId, Lang, t};

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Theme {
    /// Whatever the operating system uses; dark if unknown.
    #[default]
    System,
    Light,
    Dark,
}

/// What the app keeps on this device.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub lang: Lang,
    pub pierce_s: f64,
    pub feed: f64,
    pub mark_cut: bool,
    /// Jog step (mm). 0: continuous while held.
    pub jog_step: f64,
    pub jog_feed: f64,
    pub last_port: String,
    pub wifi_addr: String,
    /// Name shown on other devices.
    pub device_name: String,
    /// Network identity of this device; chosen at random on the first start.
    pub device_id: DeviceId,
    /// Keys of the paired machines (`auth::pack`).
    pub machines: Vec<u8>,
    pub recent: Vec<String>,
    pub chart: Vec<CutRow>,
    /// When a file opens, apply the speed and pierce suggested by the cutting table.
    pub auto_chart: bool,
    /// Lifetime counters.
    pub total: Counters,
    /// Since the last electrode/nozzle change (can be reset).
    pub consumable: Counters,
    /// How far outside the part to go when tracing the frame (mm).
    pub frame_margin: f64,
    /// When resuming, follow the part already cut with the torch off.
    pub resume_along_path: bool,
    /// Connect by itself to a plasma board on USB at start-up and when one is plugged in.
    pub auto_connect: bool,
    /// Look for new versions of the app now and then.
    pub look_for_versions: bool,
    /// Also the ones that are still being tried.
    pub trial_versions: bool,
    /// Operator PIN (`lock::seal`); empty: none.
    pub pin: Vec<u8>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            lang: Lang::default(),
            pierce_s: 0.5,
            feed: 1000.0,
            mark_cut: false,
            jog_step: 10.0,
            jog_feed: 2000.0,
            last_port: String::new(),
            wifi_addr: "sts17.local".into(),
            device_name: device_name(),
            device_id: random(),
            machines: Vec::new(),
            recent: Vec::new(),
            chart: Vec::new(),
            auto_chart: true,
            total: Counters::default(),
            consumable: Counters::default(),
            frame_margin: 0.0,
            resume_along_path: true,
            auto_connect: true,
            look_for_versions: true,
            trial_versions: false,
            pin: Vec::new(),
        }
    }
}

/// Name of the computer; a general name if it cannot be found.
fn device_name() -> String {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    {
        let env = |k: &str| std::env::var(k).ok();
        let name = env("COMPUTERNAME").or_else(|| std::fs::read_to_string("/etc/hostname").ok()).or_else(|| env("HOSTNAME"));
        if let Some(n) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
            return n;
        }
    }
    if cfg!(target_os = "android") {
        t!("Phone")
    } else if cfg!(target_arch = "wasm32") {
        t!("Browser")
    } else {
        t!("Computer")
    }
    .into()
}

impl Settings {
    /// How it introduces itself to the network card.
    pub fn me(&self) -> Me {
        Me { id: self.device_id, name: self.device_name.clone(), machines: auth::unpack(&self.machines) }
    }
}
