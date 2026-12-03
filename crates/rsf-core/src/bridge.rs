//! The running bridge: tracker data in, avatar parameters out. The app
//! owns the sockets and feeds this; everything here is testable.

use crate::avatar::{Avatar, Plan};
use crate::tracking::{PupilRange, Touched, Tracking};
use rsf_osc::Message;
use serde::{Deserialize, Serialize};

/// A tracker that stopped sending for this long goes back to neutral.
pub const QUIET_S: f64 = 3.0;

/// The first shapes (squint and widen) come with the eyes.
const EYE_SHAPES: usize = 4;

/// Where tracking data comes from. The order is the Automatic choice when
/// several send at once: headsets and their trackers before the phone and
/// webcam sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
    pub const ALL: [Source; 17] = [
        Source::Frame,
        Source::BabbleOsc,
        Source::Beyond,
        Source::VirtualDesktop,
        Source::Alvr,
        Source::SteamLink,
        Source::Pico,
        Source::SRanipal,
        Source::ViveStreaming,
        Source::Psvr2,
        Source::BrokenEye,
        Source::Varjo,
        Source::Etvr,
        Source::IFacialMocap,
        Source::LiveLinkFace,
        Source::MeowFace,
        Source::Vmc,
    ];

    /// The gaze value this source gives for eyes turned about 30 degrees,
    /// as far as they comfortably go: VRChat's native EyeLook keys are at
    /// full strength there.
    pub fn full_gaze(self) -> f32 {
        match self {
            // Angle / 45 degrees.
            Source::Frame | Source::BabbleOsc => 30.0 / 45.0,
            // Already a share of the calibrated range / a blendshape weight.
            Source::Etvr
            | Source::Pico
            | Source::IFacialMocap
            | Source::LiveLinkFace
            | Source::MeowFace
            | Source::Vmc => 1.0,
            // A direction (sine, tangent or radians): 0.50 to 0.58 at 30.
            _ => 0.5,
        }
    }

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

/// What one source last said. Each writes into its own, so two sources
/// running at once can't overwrite each other.
#[derive(Debug)]
struct Slot {
    source: Source,
    tracking: Tracking,
    /// When it last sent anything.
    at: f64,
    /// What it has sent since it was last quiet.
    has: Touched,
}

#[derive(Debug)]
pub struct Bridge {
    slots: Vec<Slot>,
    /// Use only this source for the eyes / the face (None = automatic).
    pub want_eyes: Option<Source>,
    pub want_face: Option<Source>,
    /// The sources in use right now.
    pub eyes: Option<Source>,
    pub face: Option<Source>,
    /// Eye movement multiplier (1 = as the tracker says).
    pub gaze_gain: f32,
    /// The chosen sources put together, before smoothing.
    pub tracking: Tracking,
    plan: Option<Plan>,
    pub avatar: Option<Avatar>,
    pupils: PupilRange,
    pub afk: bool,
    /// Calms the raw samples before they reach VRChat.
    pub smoother: crate::smooth::EyeSmoother,
    /// The same for the face expressions.
    pub face_smoother: crate::smooth::FaceSmoother,
    /// The smoothed tracking of the last tick: what VRChat gets (the
    /// window's preview shows this, so the smoothing settings are visible).
    pub calm: Tracking,
}

impl Default for Bridge {
    fn default() -> Bridge {
        Bridge {
            slots: Vec::new(),
            want_eyes: None,
            want_face: None,
            eyes: None,
            face: None,
            gaze_gain: 1.0,
            tracking: Tracking::default(),
            plan: None,
            avatar: None,
            pupils: Default::default(),
            afk: false,
            smoother: Default::default(),
            face_smoother: Default::default(),
            calm: Tracking::default(),
        }
    }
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

    /// Let `source` write what it has; `f` says what it touched.
    pub fn read(&mut self, source: Source, now: f64, f: impl FnOnce(&mut Tracking) -> Touched) {
        let i = match self.slots.iter().position(|s| s.source == source) {
            Some(i) => i,
            None => {
                self.slots.push(Slot {
                    source,
                    tracking: Tracking::default(),
                    at: f64::NEG_INFINITY,
                    has: Touched::default(),
                });
                self.slots.len() - 1
            }
        };
        let s = &mut self.slots[i];
        let touched = f(&mut s.tracking);
        if touched.any() {
            s.at = now;
            s.has |= touched;
        }
    }

    /// Every source that is sending, in use or not.
    pub fn sending(&self) -> Vec<Source> {
        let live = self.slots.iter().filter(|s| s.has.any());
        live.map(|s| s.source).collect()
    }

    /// Put the chosen sources together. One quiet for [`QUIET_S`] goes
    /// back to neutral and another may take over.
    fn combine(&mut self, now: f64) {
        for s in &mut self.slots {
            if s.has.any() && now - s.at > QUIET_S {
                s.tracking = Tracking::default();
                s.has = Touched::default();
            }
        }
        let pick = |want: Option<Source>, has: fn(&Slot) -> bool| {
            self.slots
                .iter()
                .filter(|s| has(s) && want.is_none_or(|w| w == s.source))
                .min_by_key(|s| s.source)
        };
        let eyes = pick(self.want_eyes, |s| s.has.eyes);
        // EyeTrackVR's brows come with its eyes: kept when nothing else
        // sends a face.
        let face = pick(self.want_face, |s| s.has.face);
        let shapes = face.or(eyes.filter(|_| self.want_face.is_none()));
        let mut t = Tracking::default();
        if let Some(e) = eyes {
            t.left = e.tracking.left;
            t.right = e.tracking.right;
            t.shapes[..EYE_SHAPES].copy_from_slice(&e.tracking.shapes[..EYE_SHAPES]);
            t.full_gaze = e.source.full_gaze();
        }
        if let Some(f) = shapes {
            t.shapes[EYE_SHAPES..].copy_from_slice(&f.tracking.shapes[EYE_SHAPES..]);
        }
        if self.gaze_gain != 1.0 {
            for g in [&mut t.left.gaze, &mut t.right.gaze] {
                *g = g.map(|v| (v * self.gaze_gain).clamp(-1.0, 1.0));
            }
        }
        let (eyes, face) = (eyes.map(|s| s.source), face.map(|s| s.source));
        self.eyes = eyes;
        self.face = face;
        self.tracking = t;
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

    /// One output tick: what to send to VRChat now.
    pub fn tick(&mut self, now: f64) -> Vec<Message> {
        self.combine(now);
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
        b.read(Source::Vmc, 0.0, |t| {
            t.shapes[jaw] = 1.0;
            FACE
        });
        assert!(b.tick(0.01).is_empty(), "no avatar, nothing sent");
        assert!(
            b.calm.shapes[jaw] > 0.0 && b.calm.shapes[jaw] < 1.0,
            "smoothed: {}",
            b.calm.shapes[jaw]
        );
        assert_eq!(b.tracking.shapes[jaw], 1.0, "raw input untouched");
    }
    use crate::avatar::{AvatarParam, ParamType};

    const EYES: Touched = Touched {
        eyes: true,
        face: false,
    };
    const FACE: Touched = Touched {
        eyes: false,
        face: true,
    };

    fn look(b: &mut Bridge, s: Source, now: f64, x: f32) {
        b.read(s, now, |t| {
            t.left.gaze[0] = x;
            EYES
        });
    }

    #[test]
    fn two_sources_at_once_dont_fight() {
        let mut b = bridge();
        look(&mut b, Source::SteamLink, 0.0, 0.2);
        assert_eq!(eye_x(&b.tick(0.0)), Some(0.2));
        // A second one starts: the order decides, whoever sent last.
        look(&mut b, Source::Frame, 0.1, 0.4);
        assert_eq!(eye_x(&b.tick(0.1)), Some(0.4));
        look(&mut b, Source::SteamLink, 0.2, 0.3);
        b.tick(0.2);
        assert_eq!(
            (b.eyes, b.tracking.left.gaze[0]),
            (Some(Source::Frame), 0.4)
        );
        // It goes quiet: the other takes over.
        look(&mut b, Source::SteamLink, 3.4, 0.3);
        assert_eq!(eye_x(&b.tick(3.4)), Some(0.3));
    }

    #[test]
    fn eyes_and_face_can_come_from_different_sources() {
        use crate::tracking::shape::{EYE_WIDE_LEFT, JAW_OPEN};
        let mut b = bridge();
        let both = |b: &mut Bridge, s, v: f32| {
            b.read(s, 0.0, |t| {
                t.left.gaze[0] = v;
                t.shapes[EYE_WIDE_LEFT] = v;
                t.shapes[JAW_OPEN] = v;
                Touched {
                    eyes: true,
                    face: true,
                }
            })
        };
        both(&mut b, Source::BabbleOsc, 0.2);
        both(&mut b, Source::VirtualDesktop, 0.7);
        b.want_eyes = Some(Source::VirtualDesktop);
        b.want_face = Some(Source::BabbleOsc);
        b.tick(0.0);
        let t = &b.tracking;
        assert_eq!((t.left.gaze[0], t.shapes[EYE_WIDE_LEFT]), (0.7, 0.7));
        assert_eq!(t.shapes[JAW_OPEN], 0.2);
        // A chosen source that isn't sending: nothing else steps in.
        b.want_eyes = Some(Source::Varjo);
        b.tick(0.1);
        assert_eq!((b.eyes, b.tracking.left.gaze[0]), (None, 0.0));
    }

    #[test]
    fn the_order_is_the_list() {
        assert!(Source::ALL.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn native_avatars_get_the_full_eye_range() {
        let mut b = bridge();
        // 30 degrees right: full strength, whatever the source's unit.
        for (s, v) in [(Source::Frame, 30.0 / 45.0), (Source::Psvr2, 0.5)] {
            let mut t = Tracking::default();
            t.right.gaze[0] = v;
            t.full_gaze = s.full_gaze();
            assert_eq!(t.native_blob()[0], 255, "{s:?}");
        }
        // Parameters are untouched by that, but follow the multiplier.
        look(&mut b, Source::Frame, 0.0, 0.4);
        assert_eq!(eye_x(&b.tick(0.0)), Some(0.4));
        b.gaze_gain = 2.0;
        assert_eq!(eye_x(&b.tick(0.01)), Some(0.8));
        look(&mut b, Source::Frame, 0.0, 0.9);
        assert_eq!(eye_x(&b.tick(0.02)), Some(1.0));
    }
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
        look(&mut b, Source::Frame, 0.0, 0.4);
        assert_eq!(eye_x(&b.tick(0.01)), Some(0.4));
        assert_eq!(b.eyes, Some(Source::Frame));
        // Silent past the limit: back to looking ahead.
        assert_eq!(eye_x(&b.tick(3.5)), Some(0.0));
        assert_eq!(b.eyes, None);
    }

    #[test]
    fn afk_rests_the_eyes_and_avatar_changes_are_reported() {
        let mut b = bridge();
        look(&mut b, Source::BabbleOsc, 0.0, 0.4);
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
        look(&mut b, Source::Frame, 0.0, 0.4);
        assert!(b.tick(0.0).is_empty());
    }
}
