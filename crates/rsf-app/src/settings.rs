//! settings.toml: which trackers to listen for, where VRChat is, and
//! updates.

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
    /// iPhone iFacialMocap (UDP 49983, listens on the LAN: the phone
    /// sends to this PC).
    pub ifacialmocap: bool,
    pub ifacialmocap_port: u16,
    /// iPhone Live Link Face (UDP 11111, listens on the LAN).
    pub live_link_face: bool,
    pub live_link_face_port: u16,
    /// Android MeowFace (UDP 12345, listens on the LAN).
    pub meowface: bool,
    pub meowface_port: u16,
    /// Webcam / any VMC sender, e.g. VSeeFace (UDP 39539, this PC only).
    pub vmc: bool,
    pub vmc_port: u16,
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
            ifacialmocap: true,
            ifacialmocap_port: rsf_core::ifacialmocap::PORT,
            live_link_face: true,
            live_link_face_port: rsf_core::livelink::PORT,
            meowface: true,
            meowface_port: rsf_core::meowface::PORT,
            vmc: true,
            vmc_port: rsf_core::vmc::PORT,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Use only this source for the eyes / the face; unset = automatic.
    pub eye_source: Option<rsf_core::bridge::Source>,
    pub face_source: Option<rsf_core::bridge::Source>,
    /// How far the avatar's eyes move, percent of what the tracker says.
    pub eye_movement: u32,
    pub sources: Sources,
    /// VRChat's OSC input port.
    pub vrchat_port: u16,
    /// Eye smoothing (One Euro filter).
    pub smoothing: rsf_core::smooth::Smoothing,
    /// Face expression smoothing; lighter by default so lip sync keeps
    /// up (older settings files get this default).
    pub face_smoothing: rsf_core::smooth::Smoothing,
    /// Updates (About tab). Not the bridge's business: changing them
    /// never restarts the bridge.
    pub updates: UpdatesCfg,
}

/// Updates (GitHub builds; Steam updates its own builds). By default a
/// newer version is downloaded, checked and installed in the background,
/// and starts the next time SteamVR starts RSFaceTracking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesCfg {
    /// Ask GitHub for a newer version at start and every 6 hours.
    pub check: bool,
    /// Download, verify and install a newer version without a click (it
    /// starts next time; never a restart mid-session).
    pub auto_install: bool,
    /// Also offer test (pre-release) builds.
    pub prereleases: bool,
    /// A version the user chose to skip (its tag).
    pub skipped: String,
    /// The version that ran last; a different one now means "just
    /// updated" (said once).
    pub last_version: String,
    /// Which [`UPDATES_REVISION`] these preferences were brought up to.
    /// Missing in older files (0), so they get [`UpdatesCfg::migrate`].
    #[serde(default)]
    pub revision: u32,
}

/// Bump when the update defaults change in a way existing settings
/// should pick up once (see [`UpdatesCfg::migrate`]).
/// 1: automatic installs, and test builds following this build's channel.
pub const UPDATES_REVISION: u32 = 1;

impl UpdatesCfg {
    /// Fresh preferences for a build on the test channel (`prerelease`)
    /// or the stable one.
    pub fn for_channel(prerelease: bool) -> Self {
        Self {
            check: true,
            auto_install: true,
            // Test builds follow your channel: a beta build hears of the
            // next beta, a stable build only of stable releases.
            prereleases: prerelease,
            skipped: String::new(),
            last_version: String::new(),
            revision: UPDATES_REVISION,
        }
    }

    /// Bring preferences from before [`UPDATES_REVISION`] up to it, once:
    /// checks and automatic installs on, test builds following this
    /// build's channel. Later changes by the user stick (the revision is
    /// stored). True when anything changed.
    pub fn migrate(&mut self, prerelease_build: bool) -> bool {
        if self.revision >= UPDATES_REVISION {
            return false;
        }
        let fresh = Self::for_channel(prerelease_build);
        self.check = fresh.check;
        self.auto_install = fresh.auto_install;
        self.prereleases = fresh.prereleases;
        self.revision = UPDATES_REVISION;
        true
    }

    /// First start of a new version? Returns it once ("Updated to ...")
    /// and remembers it. A first install (nothing ran before) and local
    /// builds say nothing.
    pub fn take_updated(&mut self, current: &str, dev_build: bool) -> Option<String> {
        if dev_build {
            return None;
        }
        let last = std::mem::replace(&mut self.last_version, current.to_string());
        (!last.is_empty() && last != current).then(|| current.to_string())
    }
}

impl Default for UpdatesCfg {
    fn default() -> Self {
        Self::for_channel(crate::update::is_prerelease_build())
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            sources: Sources::default(),
            vrchat_port: 9000,
            eye_source: None,
            face_source: None,
            eye_movement: 100,
            smoothing: Default::default(),
            face_smoothing: rsf_core::smooth::Smoothing::Light,
            updates: UpdatesCfg::default(),
        }
    }
}

/// The user's config folder: `%APPDATA%` (Windows), `$XDG_CONFIG_HOME` or
/// `~/.config` (elsewhere).
pub fn config_home() -> PathBuf {
    config_home_from(cfg!(windows), |k| std::env::var_os(k))
}

/// [`config_home`] with the platform and environment passed in.
pub fn config_home_from(
    windows: bool,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> PathBuf {
    // Per the XDG spec a relative or empty value is ignored.
    let abs = |k: &str| env(k).map(PathBuf::from).filter(|p| p.has_root());
    if windows {
        return env("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
    }
    abs("XDG_CONFIG_HOME")
        .or_else(|| abs("HOME").map(|h| h.join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Settings {
    /// `%APPDATA%\RSFaceTracking` on Windows, `$XDG_CONFIG_HOME/RSFaceTracking`
    /// (else `~/.config/RSFaceTracking`) on Linux; the working directory if
    /// neither can be found.
    pub fn dir() -> PathBuf {
        config_home().join("RSFaceTracking")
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
    fn config_home_follows_the_platform() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| std::ffi::OsString::from(*v))
            }
        };
        let win = env(&[("APPDATA", "C:\\Users\\u\\AppData\\Roaming")]);
        assert_eq!(
            config_home_from(true, win),
            PathBuf::from("C:\\Users\\u\\AppData\\Roaming")
        );
        assert_eq!(config_home_from(true, env(&[])), PathBuf::from("."));
        let xdg = env(&[("XDG_CONFIG_HOME", "/cfg"), ("HOME", "/home/u")]);
        assert_eq!(config_home_from(false, xdg), PathBuf::from("/cfg"));
        let home = env(&[("HOME", "/home/u")]);
        assert_eq!(
            config_home_from(false, home),
            PathBuf::from("/home/u/.config")
        );
        // A relative XDG value is ignored, as the spec says.
        let rel = env(&[("XDG_CONFIG_HOME", "cfg"), ("HOME", "/home/u")]);
        assert_eq!(
            config_home_from(false, rel),
            PathBuf::from("/home/u/.config")
        );
        assert_eq!(config_home_from(false, env(&[])), PathBuf::from("."));
    }

    #[test]
    fn older_settings_get_light_face_smoothing() {
        let s: Settings = toml::from_str("smoothing = \"heavy\"\n").unwrap();
        assert_eq!(s.smoothing, rsf_core::smooth::Smoothing::Heavy);
        assert_eq!(s.face_smoothing, rsf_core::smooth::Smoothing::Light);
        let mut b = s.clone();
        b.face_smoothing = rsf_core::smooth::Smoothing::Off;
        assert!(b.bridge_differs(&s), "changing it restarts the bridge");
    }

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
        assert!(partial.updates.check && partial.updates.auto_install);
        assert_eq!(partial.updates.revision, UPDATES_REVISION);
        assert!(partial.updates.skipped.is_empty());
    }

    #[test]
    fn phone_and_webcam_sources_default_on_with_their_ports() {
        let s = Sources::default();
        assert!(s.ifacialmocap && s.live_link_face && s.meowface && s.vmc);
        assert_eq!(
            (
                s.ifacialmocap_port,
                s.live_link_face_port,
                s.meowface_port,
                s.vmc_port
            ),
            (49983, 11111, 12345, 39539)
        );
        // Settings files from before these sources get the defaults.
        let old: Settings = toml::from_str(
            "[sources]
etvr = false
",
        )
        .unwrap();
        assert!(old.sources.ifacialmocap && old.sources.vmc_port == 39539);
    }

    #[test]
    fn update_preferences_never_restart_the_bridge() {
        let a = Settings::default();
        let mut b = a.clone();
        b.updates.check = false;
        b.updates.auto_install = false;
        b.updates.prereleases = !a.updates.prereleases;
        b.updates.skipped = "v9.9.9".into();
        b.updates.last_version = "0.0.1".into();
        b.updates.revision = 0;
        assert!(!b.bridge_differs(&a));
        b.sources.pico = false;
        assert!(b.bridge_differs(&a));
    }

    #[test]
    fn test_builds_follow_the_channel() {
        assert!(UpdatesCfg::for_channel(true).prereleases);
        assert!(!UpdatesCfg::for_channel(false).prereleases);
        for pre in [true, false] {
            let c = UpdatesCfg::for_channel(pre);
            assert!(c.check && c.auto_install);
            assert_eq!(c.revision, UPDATES_REVISION);
        }
        // This build: a pre-release (or local "-dev") build has them on.
        assert_eq!(
            UpdatesCfg::default().prereleases,
            crate::update::CURRENT.contains('-')
        );
    }

    /// settings.toml as RSFaceTracking 0.1.0-beta.2 wrote it: no
    /// auto_install, last_version or revision; the user had turned the
    /// check and test builds off.
    const OLD: &str = "[sources]\nframe = true\n\n[updates]\ncheck = false\nprereleases = false\nskipped = \"v0.1.0-beta.3\"\n";

    #[test]
    fn old_settings_are_migrated_once_and_later_changes_stick() {
        let mut s: Settings = toml::from_str(OLD).unwrap();
        assert_eq!(s.updates.revision, 0, "a missing revision is the oldest");
        // A beta build picks up the new defaults.
        assert!(s.updates.migrate(true));
        assert!(s.updates.check && s.updates.auto_install && s.updates.prereleases);
        assert_eq!(s.updates.revision, UPDATES_REVISION);
        assert_eq!(s.updates.skipped, "v0.1.0-beta.3", "a skip is kept");
        // Stored, and the user's later change sticks through restarts.
        s.updates.auto_install = false;
        s.updates.prereleases = false;
        let mut again: Settings = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!again.updates.migrate(true));
        assert!(!again.updates.auto_install && !again.updates.prereleases);
        assert_eq!(again, s);
        // A stable build: test builds off.
        let mut st: Settings = toml::from_str(OLD).unwrap();
        st.updates.prereleases = true;
        assert!(st.updates.migrate(false));
        assert!(!st.updates.prereleases && st.updates.auto_install);
        // Fresh settings already are at the revision.
        let mut fresh = Settings::default();
        assert!(!fresh.updates.migrate(true));
        assert!(fresh.updates.check && fresh.updates.auto_install);
    }

    #[test]
    fn updated_is_said_once_per_new_version() {
        let mut u = UpdatesCfg::default();
        // First install: nothing to say, but remembered.
        assert_eq!(u.take_updated("0.1.0-beta.2", false), None);
        assert_eq!(u.last_version, "0.1.0-beta.2");
        assert_eq!(u.take_updated("0.1.0-beta.2", false), None);
        // A new version starts: once.
        assert_eq!(
            u.take_updated("0.1.0-beta.3", false).as_deref(),
            Some("0.1.0-beta.3")
        );
        assert_eq!(u.take_updated("0.1.0-beta.3", false), None);
        // Local builds never say it, nor overwrite what ran last.
        assert_eq!(u.take_updated("0.2.0-dev", true), None);
        assert_eq!(u.last_version, "0.1.0-beta.3");
    }
}
