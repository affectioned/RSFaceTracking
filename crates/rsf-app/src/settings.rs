//! settings.toml: which trackers to listen for, where VRChat is, and
//! the update check.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sources {
    /// Steam Frame via Babble Frame Runtime's link (UDP 6767).
    pub frame: bool,
    /// Plain Babble OSC (desktop Baballonia / the Frame's OSC output).
    pub babble_osc: bool,
    pub babble_port: u16,
    /// Bigscreen Beyond 2e (shared memory from Bigscreen's client).
    pub beyond: bool,
    /// Quest Pro through Virtual Desktop (shared memory).
    pub virtual_desktop: bool,
    /// Quest Pro / Pico through ALVR (UDP 41463).
    pub alvr: bool,
    /// Quest Pro through Steam Link's face-tracking OSC.
    pub steam_link: bool,
    pub steam_link_port: u16,
    /// PICO 4 Pro / Enterprise (UDP 29765 / 29763).
    pub pico: bool,
    /// HTC Vive Pro Eye / Facial Tracker (the user's SRanipal.dll).
    pub sranipal: bool,
    /// SRanipal.dll or its folder; empty = look in the usual places.
    pub sranipal_dll: String,
    /// HTC Focus 3 / XR Elite / Focus Vision (the user's VS_PC_SDK.dll).
    pub vive_streaming: bool,
    pub vive_streaming_dll: String,
    /// PlayStation VR2 through PSVR2 Toolkit.
    pub psvr2: bool,
    /// Pimax Crystal and others through BrokenEye (TCP 5555).
    pub brokeneye: bool,
    pub brokeneye_port: u16,
    /// Varjo (the user's VarjoLib.dll).
    pub varjo: bool,
    pub varjo_dll: String,
    /// EyeTrackVR OSC.
    pub etvr: bool,
    pub etvr_port: u16,
}

impl Default for Sources {
    fn default() -> Sources {
        Sources {
            frame: true,
            babble_osc: true,
            babble_port: 8888,
            beyond: true,
            virtual_desktop: true,
            alvr: true,
            steam_link: true,
            steam_link_port: rsf_core::quest::steamlink::PORT,
            pico: true,
            sranipal: true,
            sranipal_dll: String::new(),
            vive_streaming: true,
            vive_streaming_dll: String::new(),
            psvr2: true,
            brokeneye: true,
            brokeneye_port: rsf_core::brokeneye::PORT,
            varjo: true,
            varjo_dll: String::new(),
            etvr: true,
            etvr_port: rsf_core::etvr::PORT,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub sources: Sources,
    /// VRChat's OSC input port.
    pub vrchat_port: u16,
    /// Eye smoothing (One Euro filter).
    pub smoothing: rsf_core::smooth::Smoothing,
    /// The update check (About tab). Not the bridge's business: changing
    /// it never restarts the bridge.
    pub updates: UpdatesCfg,
}

/// The update notice (GitHub builds; Steam updates its own builds).
/// Only ever tells you: installing is always your click.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesCfg {
    /// Ask GitHub for a newer version at start and every 6 hours.
    pub check: bool,
    /// Also offer test (pre-release) builds.
    pub prereleases: bool,
    /// A version the user chose to skip (its tag).
    pub skipped: String,
}

impl Default for UpdatesCfg {
    fn default() -> Self {
        Self {
            check: true,
            // On while RSFaceTracking is in beta: every release so far is
            // a pre-release, so with this off nobody would hear of one.
            // Turn the default off with the first stable release.
            prereleases: true,
            skipped: String::new(),
        }
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            sources: Sources::default(),
            vrchat_port: 9000,
            smoothing: Default::default(),
            updates: UpdatesCfg::default(),
        }
    }
}

impl Settings {
    pub fn dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("RSFaceTracking")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("settings.toml")
    }

    pub fn load(path: &Path) -> Settings {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Settings::default();
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!("{} is broken ({e}); using defaults", path.display());
            let _ = std::fs::rename(path, path.with_extension("toml.broken"));
            Settings::default()
        })
    }

    /// Whether `self` and `other` differ in anything the bridge uses
    /// (everything but the update preferences).
    pub fn bridge_differs(&self, other: &Settings) -> bool {
        let mut a = self.clone();
        a.updates = other.updates.clone();
        a != *other
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?).context("writing settings")?;
        std::fs::rename(&tmp, path).context("replacing settings")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_defaults() {
        let mut s = Settings::default();
        s.sources.beyond = false;
        s.updates.skipped = "v0.1.0-beta.2".into();
        assert_eq!(
            toml::from_str::<Settings>(&toml::to_string_pretty(&s).unwrap()).unwrap(),
            s
        );
        let partial: Settings = toml::from_str("[sources]\nframe = false\n").unwrap();
        assert!(
            !partial.sources.frame && partial.sources.babble_osc && partial.vrchat_port == 9000
        );
        assert!(partial.updates.check && partial.updates.prereleases);
        assert!(partial.updates.skipped.is_empty());
    }

    #[test]
    fn update_preferences_never_restart_the_bridge() {
        let a = Settings::default();
        let mut b = a.clone();
        b.updates.check = false;
        b.updates.skipped = "v9.9.9".into();
        assert!(!b.bridge_differs(&a));
        b.sources.pico = false;
        assert!(b.bridge_differs(&a));
    }
}
