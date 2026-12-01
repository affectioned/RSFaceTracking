//! The running bridge: tracker data in, avatar parameters out. The app
//! owns the sockets and feeds this; everything here is testable.

use crate::avatar::{Avatar, Plan};
use crate::tracking::{PupilRange, Tracking};
use rsf_osc::Message;

/// A tracker that stopped sending for this long goes back to neutral.
pub const QUIET_S: f64 = 3.0;

/// Where eye data comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Steam Frame via Babble Frame Runtime's link.
    Frame,
    /// Plain Babble OSC (desktop Baballonia, or the Frame's OSC output).
    BabbleOsc,
    /// Bigscreen Beyond 2e.
    Beyond,
    /// Quest Pro (or another headset) through Virtual Desktop.
    VirtualDesktop,
    /// Quest Pro / Pico through ALVR.
    Alvr,
    /// Quest Pro through Steam Link's face-tracking OSC.
    SteamLink,
    /// Pico 4 Pro / Enterprise through PICO Connect / Streaming Assistant.
    Pico,
    /// HTC Vive Pro Eye / Vive Facial Tracker through SRanipal.
    SRanipal,
    /// HTC Focus 3 / XR Elite / Focus Vision through Vive Streaming.
    ViveStreaming,
    /// PlayStation VR2 through PSVR2 Toolkit.
    Psvr2,
    /// Pimax Crystal (and others) through BrokenEye.
    BrokenEye,
    /// Varjo Aero / XR-3 / XR-4.
    Varjo,
    /// EyeTrackVR (DIY) OSC.
    Etvr,
    /// iPhone / Android iFacialMocap (desktop testing, no headset).
    IFacialMocap,
    /// iPhone Epic Live Link Face (desktop testing, no headset).
    LiveLinkFace,
    /// Android MeowFace (desktop testing, no headset).
    MeowFace,
    /// Webcam (or any VMC sender, e.g. VSeeFace) over the VMC protocol.
    Vmc,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Frame => "Steam Frame (Babble)",
            Source::BabbleOsc => "Babble OSC",
            Source::Beyond => "Bigscreen Beyond 2e",
            Source::VirtualDesktop => "Virtual Desktop",
            Source::Alvr => "ALVR",
            Source::SteamLink => "Steam Link",
            Source::Pico => "PICO",
            Source::SRanipal => "HTC SRanipal",
            Source::ViveStreaming => "Vive Streaming",
            Source::Psvr2 => "PS VR2",
            Source::BrokenEye => "BrokenEye",
            Source::Varjo => "Varjo",
            Source::Etvr => "EyeTrackVR",
            Source::IFacialMocap => "iFacialMocap (iPhone)",
            Source::LiveLinkFace => "Live Link Face (iPhone)",
            Source::MeowFace => "MeowFace (Android)",
            Source::Vmc => "Webcam (VMC)",
        }
    }
}

#[derive(Debug, Default)]
pub struct Bridge {
    pub tracking: Tracking,
    plan: Option<Plan>,
    pub avatar: Option<Avatar>,
    pupils: PupilRange,
    pub afk: bool,
    /// The source that last sent eye data, and when.
    pub source: Option<(Source, f64)>,
    /// Calms the raw samples before they reach VRChat.
    pub smoother: crate::smooth::EyeSmoother,
    /// The same for the face expressions.
    pub face_smoother: crate::smooth::FaceSmoother,
    /// The smoothed tracking of the last tick: what VRChat gets (the
    /// window's preview shows this, so the smoothing settings are visible).
    pub calm: Tracking,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Plan({}, {} params)", self.mode(), self.driven())
    }
}

impl Bridge {
    pub fn set_avatar(&mut self, a: Avatar) {
        let plan = Plan::new(&a);
        tracing::info!(
            "avatar {:?} ({}): {}, {} parameters",
            a.name,
            a.id,
            plan.mode(),
            plan.driven()
        );
        self.plan = Some(plan);
        self.avatar = Some(a);
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }

    /// Eye data arrived from `source`.
    pub fn eyes_from(&mut self, source: Source, now: f64) {
        self.source = Some((source, now));
    }

    /// A message VRChat sent us. Returns the new avatar id on a change
    /// (the app then reads that avatar).
    pub fn from_vrchat(&mut self, m: &Message) -> Option<String> {
        match m.addr.as_str() {
            "/avatar/change" => m.str().map(str::to_owned),
            "/avatar/parameters/AFK" => {
                self.afk = m.bool().unwrap_or(false);
                None
            }
            _ => None,
        }
    }

    /// The active source, if it's still sending.
    pub fn live_source(&self, now: f64) -> Option<Source> {
        self.source
            .filter(|(_, t)| now - t <= QUIET_S)
            .map(|(s, _)| s)
    }

    /// One output tick: what to send to VRChat now.
    pub fn tick(&mut self, now: f64) -> Vec<Message> {
        if self.source.is_some_and(|(_, t)| now - t > QUIET_S) {
            crate::babble::neutral_eyes(&mut self.tracking);
            // Face shapes rest too (eye shapes are the first four).
            for v in &mut self.tracking.shapes[4..] {
                *v = 0.0;
            }
            self.source = None;
        }
        // Smoothed every tick, avatar or not, so the preview shows it.
        let calm = self.smoother.apply(&self.tracking, now);
        self.calm = self.face_smoother.apply(&calm, now);
        let Some(plan) = self.plan.as_mut() else {
            return Vec::new();
        };
        // AFK: eyes rest (open, ahead) instead of freezing mid-blink.
        if self.afk {
            return plan.frame(&Tracking::default(), &mut self.pupils);
        }
        plan.frame(&self.calm, &mut self.pupils)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_shows_smoothed_values_even_without_an_avatar() {
        let mut b = Bridge {
            face_smoother: crate::smooth::FaceSmoother::new(crate::smooth::Smoothing::Heavy),
            ..Default::default()
        };
        let jaw = crate::tracking::SHAPE_NAMES
            .iter()
            .position(|n| *n == "JawOpen")
            .unwrap();
        b.tick(0.0);
        b.tracking.shapes[jaw] = 1.0;
        assert!(b.tick(0.01).is_empty(), "no avatar, nothing sent");
        assert!(
            b.calm.shapes[jaw] > 0.0 && b.calm.shapes[jaw] < 1.0,
            "smoothed: {}",
            b.calm.shapes[jaw]
        );
        assert_eq!(b.tracking.shapes[jaw], 1.0, "raw input untouched");
    }
    use crate::avatar::{AvatarParam, ParamType};
    use rsf_osc::Arg;

    fn bridge() -> Bridge {
        let mut b = Bridge::default();
        b.set_avatar(Avatar {
            id: "avtr_1".into(),
            name: "A".into(),
            full_face_tracking: false,
            params: vec![AvatarParam {
                address: "/avatar/parameters/FT/v2/EyeLeftX".into(),
                ty: ParamType::Float,
            }],
        });
        b
    }

    fn eye_x(msgs: &[Message]) -> Option<f32> {
        msgs.iter()
            .find(|m| m.addr.ends_with("EyeLeftX"))
            .and_then(Message::float)
    }

    #[test]
    fn data_flows_and_a_quiet_tracker_goes_neutral() {
        let mut b = bridge();
        b.tracking.left.gaze[0] = 0.4;
        b.eyes_from(Source::Frame, 0.0);
        assert_eq!(eye_x(&b.tick(0.01)), Some(0.4));
        assert_eq!(b.live_source(1.0), Some(Source::Frame));
        // Silent past the limit: back to looking ahead.
        assert_eq!(eye_x(&b.tick(3.5)), Some(0.0));
        assert_eq!(b.live_source(3.5), None);
    }

    #[test]
    fn afk_rests_the_eyes_and_avatar_changes_are_reported() {
        let mut b = bridge();
        b.tracking.left.gaze[0] = 0.4;
        b.eyes_from(Source::BabbleOsc, 0.0);
        b.tick(0.01);
        assert_eq!(
            b.from_vrchat(&Message::new(
                "/avatar/parameters/AFK",
                vec![Arg::Bool(true)]
            )),
            None
        );
        assert_eq!(eye_x(&b.tick(0.02)), Some(0.0));
        b.from_vrchat(&Message::new(
            "/avatar/parameters/AFK",
            vec![Arg::Bool(false)],
        ));
        assert_eq!(eye_x(&b.tick(0.03)), Some(0.4));
        assert_eq!(
            b.from_vrchat(&Message::new(
                "/avatar/change",
                vec![Arg::Str("avtr_2".into())]
            ))
            .as_deref(),
            Some("avtr_2")
        );
    }

    #[test]
    fn nothing_is_sent_before_an_avatar_is_known() {
        let mut b = Bridge::default();
        b.tracking.left.gaze[0] = 0.4;
        assert!(b.tick(0.0).is_empty());
    }
}
