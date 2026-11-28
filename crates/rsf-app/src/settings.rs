//! settings.toml: which trackers to listen for, and where VRChat is.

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
}

impl Default for Sources {
    fn default() -> Sources {
        Sources {
            frame: true,
            babble_osc: true,
            babble_port: 8888,
            beyond: true,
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
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            sources: Sources::default(),
            vrchat_port: 9000,
            smoothing: Default::default(),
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
        assert_eq!(
            toml::from_str::<Settings>(&toml::to_string_pretty(&s).unwrap()).unwrap(),
            s
        );
        let partial: Settings = toml::from_str("[sources]\nframe = false\n").unwrap();
        assert!(
            !partial.sources.frame && partial.sources.babble_osc && partial.vrchat_port == 9000
        );
    }
}
