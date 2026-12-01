//! The headset sources beyond the Steam Frame, Babble OSC and the Beyond:
//! one poller per enabled source, read every bridge tick. Each source's
//! own problems and setup hints are shown on its Sources card, not as
//! alarms: someone without that headset shouldn't see red for it.

use crate::settings::Sources;
use rsf_core::bridge::Source;
use rsf_core::tracking::{Touched, Tracking};
use std::path::PathBuf;

/// What every source can do.
trait Poll {
    fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched;
    fn problem(&self) -> Option<String>;
    fn hint(&self) -> Option<String> {
        None
    }
}

macro_rules! poll_impl {
    ($t:ty) => {
        impl Poll for $t {
            fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
                <$t>::poll(self, t, now)
            }
            fn problem(&self) -> Option<String> {
                <$t>::problem(self)
            }
        }
    };
    ($t:ty, hint) => {
        impl Poll for $t {
            fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
                <$t>::poll(self, t, now)
            }
            fn problem(&self) -> Option<String> {
                <$t>::problem(self)
            }
            fn hint(&self) -> Option<String> {
                <$t>::hint(self)
            }
        }
    };
}

poll_impl!(crate::quest_io::VirtualDesktop, hint);
poll_impl!(crate::quest_io::Alvr, hint);
poll_impl!(crate::quest_io::SteamLink, hint);
poll_impl!(crate::pico_io::PicoIo);
poll_impl!(crate::etvr_io::EtvrIo);
poll_impl!(crate::phone_io::IFacialMocapIo, hint);
poll_impl!(crate::phone_io::LiveLinkIo, hint);
poll_impl!(crate::phone_io::MeowFaceIo, hint);
poll_impl!(crate::phone_io::VmcIo, hint);
poll_impl!(crate::brokeneye_io::BrokenEyeIo);
poll_impl!(crate::sranipal_io::SRanipal);
poll_impl!(crate::vivestreaming_io::ViveStreaming);
poll_impl!(crate::psvr2_io::Psvr2);
poll_impl!(crate::varjo_io::Varjo);

fn path(s: &str) -> Option<PathBuf> {
    let s = s.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

pub struct More {
    sources: Vec<(Source, Box<dyn Poll>)>,
}

impl More {
    pub fn new(s: &Sources) -> More {
        // Windows only: Virtual Desktop (shared memory), HTC's, PSVR2
        // Toolkit's and Varjo's DLLs. Shown as "Windows only" elsewhere;
        // never started on Linux, whatever a copied settings file says.
        let win = cfg!(windows);
        let mut v: Vec<(Source, Box<dyn Poll>)> = Vec::new();
        if win && s.virtual_desktop {
            v.push((
                Source::VirtualDesktop,
                Box::new(crate::quest_io::VirtualDesktop::new()),
            ));
        }
        if s.alvr {
            v.push((Source::Alvr, Box::new(crate::quest_io::Alvr::new())));
        }
        if s.steam_link {
            v.push((
                Source::SteamLink,
                Box::new(crate::quest_io::SteamLink::new(s.steam_link_port)),
            ));
        }
        if s.pico {
            v.push((Source::Pico, Box::new(crate::pico_io::PicoIo::new())));
        }
        if win && s.sranipal {
            v.push((
                Source::SRanipal,
                Box::new(crate::sranipal_io::SRanipal::new(path(&s.sranipal_dll))),
            ));
        }
        if win && s.vive_streaming {
            v.push((
                Source::ViveStreaming,
                Box::new(crate::vivestreaming_io::ViveStreaming::new(path(
                    &s.vive_streaming_dll,
                ))),
            ));
        }
        if win && s.psvr2 {
            v.push((Source::Psvr2, Box::new(crate::psvr2_io::Psvr2::new())));
        }
        if s.brokeneye {
            v.push((
                Source::BrokenEye,
                Box::new(crate::brokeneye_io::BrokenEyeIo::new(s.brokeneye_port)),
            ));
        }
        if win && s.varjo {
            v.push((
                Source::Varjo,
                Box::new(crate::varjo_io::Varjo::new(path(&s.varjo_dll))),
            ));
        }
        if s.etvr {
            v.push((
                Source::Etvr,
                Box::new(crate::etvr_io::EtvrIo::new(s.etvr_port)),
            ));
        }
        // Phone and webcam sources (desktop testing without a headset).
        if s.ifacialmocap {
            v.push((
                Source::IFacialMocap,
                Box::new(crate::phone_io::IFacialMocapIo::new(s.ifacialmocap_port)),
            ));
        }
        if s.live_link_face {
            v.push((
                Source::LiveLinkFace,
                Box::new(crate::phone_io::LiveLinkIo::new(s.live_link_face_port)),
            ));
        }
        if s.meowface {
            v.push((
                Source::MeowFace,
                Box::new(crate::phone_io::MeowFaceIo::new(s.meowface_port)),
            ));
        }
        if s.vmc {
            v.push((
                Source::Vmc,
                Box::new(crate::phone_io::VmcIo::new(s.vmc_port)),
            ));
        }
        More { sources: v }
    }

    /// Read every source; the sources that sent something this tick.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Vec<(Source, Touched)> {
        let mut out = Vec::new();
        for (src, p) in &mut self.sources {
            let touched = p.poll(t, now);
            if touched.any() {
                out.push((*src, touched));
            }
        }
        out
    }

    /// Problems first, else setup hints, per source.
    pub fn notes(&self) -> Vec<(Source, String)> {
        self.sources
            .iter()
            .filter_map(|(src, p)| p.problem().or_else(|| p.hint()).map(|n| (*src, n)))
            .collect()
    }
}
