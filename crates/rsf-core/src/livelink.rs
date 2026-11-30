//! iPhone Live Link Face (Epic Games): its UDP stream into the tracking
//! state. For testing face tracking on desktop VRChat without a headset.
//!
//! Wire format: Unreal Engine's `FAppleARKitLiveLinkRemoteListener`
//! (packet version 6), as documented by
//! <https://github.com/aelzeiny/Live-Link-Face-iPhone-App-Deserialization>
//! (read for the layout only; it has no licence, nothing is copied) and
//! confirmed by VRCFaceTracking's Live Link module
//! (<https://github.com/Dazbii/VRCFaceTracking-LiveLink>, Apache-2.0,
//! whose "last 244 bytes are 61 big-endian floats" rule and eye / openness
//! behaviour are followed; the updated copy under VRCFaceTracking/ has no
//! licence and only its behaviour is followed). The phone sends to the
//! "Target" IP and port 11111 set in the app (Settings → Live Link →
//! Targets); the PC sends nothing back. Capture mode must be ARKit (not
//! MetaHuman Animator).
//!
//! ## Datagram (all integers and floats big-endian)
//!
//! | field | size | notes |
//! |---|---|---|
//! | version | u8 | 6 |
//! | device id length | i32 | then that many UTF-8 bytes (a UUID, 36) |
//! | subject name length | i32 | then that many UTF-8 bytes |
//! | frame number | i32 | |
//! | sub frame | f32 | |
//! | frame rate numerator | i32 | |
//! | frame rate denominator | i32 | |
//! | blendshape count | u8 | 61 |
//! | values | f32 × 61 | [`NAMES`] order |
//!
//! The 61 values: the 52 ARKit coefficients ([`crate::arkit::idx`] order,
//! 0..1), then head yaw / pitch / roll and left eye yaw / pitch / roll
//! and right eye yaw / pitch / roll (radians as ARKit reports them).
//!
//! ## Mapping (as VRCFaceTracking's module does)
//!
//! Shapes through [`crate::arkit`] (no left / right swap). Gaze is the
//! eye yaw as x and the negated eye pitch as y, per eye, raw (the module
//! sets them without scaling) and clamped to -1..1; openness is
//! `1 - clamp(blink + blink * squint)`.

use crate::arkit::{self, Arkit};
use crate::tracking::{Touched, Tracking};

/// UDP port the app sends to (and Unreal Engine listens on).
pub const PORT: u16 = 11111;

/// Packet version this reads.
pub const VERSION: u8 = 6;

/// Values per packet: 52 ARKit + 3 head + 6 eye rotations.
pub const VALUES: usize = 61;

/// Indices of the rotation curves after the 52 ARKit coefficients.
pub mod rot {
    pub const HEAD_YAW: usize = 52;
    pub const HEAD_PITCH: usize = 53;
    pub const HEAD_ROLL: usize = 54;
    pub const LEFT_EYE_YAW: usize = 55;
    pub const LEFT_EYE_PITCH: usize = 56;
    pub const LEFT_EYE_ROLL: usize = 57;
    pub const RIGHT_EYE_YAW: usize = 58;
    pub const RIGHT_EYE_PITCH: usize = 59;
    pub const RIGHT_EYE_ROLL: usize = 60;
}

/// Longest device id / subject name accepted (Unreal reserves 256).
const MAX_NAME: usize = 1024;

/// One parsed packet.
#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub device_id: String,
    pub subject: String,
    pub frame: i32,
    pub values: [f32; VALUES],
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn i32(&mut self) -> Option<i32> {
        self.take(4)
            .map(|b| i32::from_be_bytes(b.try_into().unwrap()))
    }
    fn f32(&mut self) -> Option<f32> {
        self.take(4)
            .map(|b| f32::from_be_bytes(b.try_into().unwrap()))
    }
    fn string(&mut self) -> Option<String> {
        let n = usize::try_from(self.i32()?)
            .ok()
            .filter(|n| *n <= MAX_NAME)?;
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

/// Parses one datagram: version 6, 61 finite values, nothing left over.
pub fn parse(data: &[u8]) -> Option<Packet> {
    let mut r = Reader(data);
    if r.u8()? != VERSION {
        return None;
    }
    let device_id = r.string()?;
    let subject = r.string()?;
    let frame = r.i32()?;
    let _sub_frame = r.f32()?;
    let _fps_num = r.i32()?;
    let _fps_den = r.i32()?;
    if usize::from(r.u8()?) != VALUES {
        return None;
    }
    let mut values = [0.0; VALUES];
    for v in &mut values {
        *v = r.f32()?;
        if !v.is_finite() {
            return None;
        }
    }
    r.0.is_empty().then_some(Packet {
        device_id,
        subject,
        frame,
        values,
    })
}

/// Applies a packet.
pub fn apply_packet(t: &mut Tracking, p: &Packet) -> Touched {
    let mut a = Arkit::default();
    for (i, v) in p.values[..arkit::COUNT].iter().enumerate() {
        a.set(i, *v);
    }
    let touched = arkit::apply(t, &a);
    let g = |i: usize| p.values[i].clamp(-1.0, 1.0);
    t.left.gaze = [g(rot::LEFT_EYE_YAW), -g(rot::LEFT_EYE_PITCH)];
    t.right.gaze = [g(rot::RIGHT_EYE_YAW), -g(rot::RIGHT_EYE_PITCH)];
    touched
}

/// Parses and applies one datagram. Nothing is touched for a bad one.
pub fn apply(t: &mut Tracking, data: &[u8]) -> Touched {
    match parse(data) {
        Some(p) => apply_packet(t, &p),
        None => Touched::default(),
    }
}

/// Builds a packet (what the app sends): for tests, including the
/// socket side's.
pub fn build(device: &str, subject: &str, values: &[f32]) -> Vec<u8> {
    let mut d = vec![VERSION];
    for s in [device, subject] {
        d.extend((s.len() as i32).to_be_bytes());
        d.extend(s.as_bytes());
    }
    d.extend(7i32.to_be_bytes());
    d.extend(0.5f32.to_be_bytes());
    d.extend(60i32.to_be_bytes());
    d.extend(1i32.to_be_bytes());
    d.push(values.len() as u8);
    for v in values {
        d.extend(v.to_be_bytes());
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arkit::idx;
    use crate::tracking::shape;

    fn values(set: &[(usize, f32)]) -> Vec<f32> {
        let mut v = vec![0.0; VALUES];
        for (i, x) in set {
            v[*i] = *x;
        }
        v
    }

    const DEVICE: &str = "6B3A5C61-0E5F-4D1B-8D55-4F6A1C2D3E4F";

    #[test]
    fn layout_offsets() {
        let d = build(DEVICE, "iPhone", &values(&[(idx::JAW_OPEN, 0.5)]));
        // 1 + (4 + 36) + (4 + 6) + 16 + 1 + 244
        assert_eq!(d.len(), 1 + 40 + 10 + 16 + 1 + 244);
        assert_eq!(d[0], 6);
        assert_eq!(&d[1..5], &36i32.to_be_bytes());
        assert_eq!(&d[41..45], &6i32.to_be_bytes());
        assert_eq!(d[1 + 40 + 10 + 16], 61, "count byte");
        let first = 1 + 40 + 10 + 16 + 1;
        let jaw = first + 4 * idx::JAW_OPEN;
        assert_eq!(&d[jaw..jaw + 4], &0.5f32.to_be_bytes());
        let p = parse(&d).unwrap();
        assert_eq!(p.device_id, DEVICE);
        assert_eq!(p.subject, "iPhone");
        assert_eq!(p.frame, 7);
        assert_eq!(p.values[idx::JAW_OPEN], 0.5);
        // An empty name still parses.
        assert!(parse(&build("", "", &values(&[]))).is_some());
    }

    #[test]
    fn applies_shapes_openness_and_gaze() {
        let d = build(
            DEVICE,
            "iPhone",
            &values(&[
                (idx::JAW_OPEN, 0.8),
                (idx::MOUTH_SMILE_LEFT, 0.6),
                (idx::EYE_BLINK_LEFT, 0.5),
                (idx::EYE_SQUINT_LEFT, 0.5),
                (idx::BROW_DOWN_RIGHT, 0.4),
                (idx::TONGUE_OUT, 0.3),
                (rot::LEFT_EYE_YAW, 0.25),
                (rot::LEFT_EYE_PITCH, 0.1),
                (rot::RIGHT_EYE_YAW, -0.3),
                (rot::RIGHT_EYE_PITCH, -2.0),
                (rot::HEAD_YAW, 0.9),
            ]),
        );
        let mut t = Tracking::default();
        let got = apply(&mut t, &d);
        assert!(got.eyes && got.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.8);
        // Not mirrored: Left is the left.
        assert_eq!(t.shapes[shape::MOUTH_CORNER_PULL_LEFT], 0.6);
        assert_eq!(t.shapes[shape::MOUTH_CORNER_PULL_RIGHT], 0.0);
        assert_eq!(t.shapes[shape::BROW_PINCH_RIGHT], 0.4);
        assert_eq!(t.shapes[shape::TONGUE_OUT], 0.3);
        assert!((t.left.openness - 0.25).abs() < 1e-6);
        assert_eq!(t.right.openness, 1.0);
        assert_eq!(t.left.gaze, [0.25, -0.1]);
        assert_eq!(t.right.gaze, [-0.3, 1.0], "pitch -2 clamps, then inverts");
    }

    #[test]
    fn values_are_clamped() {
        let d = build(
            DEVICE,
            "x",
            &values(&[(idx::JAW_OPEN, 3.0), (idx::EYE_WIDE_LEFT, -1.0)]),
        );
        let mut t = Tracking::default();
        apply(&mut t, &d);
        assert_eq!(t.shapes[shape::JAW_OPEN], 1.0);
        assert_eq!(t.shapes[shape::EYE_WIDE_LEFT], 0.0);
    }

    #[test]
    fn malformed_packets_are_rejected() {
        let good = build(DEVICE, "iPhone", &values(&[]));
        assert!(parse(&good).is_some());
        let mut t = Tracking::default();
        // Wrong version.
        let mut bad = good.clone();
        bad[0] = 5;
        assert_eq!(parse(&bad), None);
        // Truncated anywhere.
        for n in [0, 1, 4, 20, 60, 100, good.len() - 1] {
            assert_eq!(parse(&good[..n]), None, "{n}");
        }
        // Trailing bytes (a second packet or junk).
        let mut long = good.clone();
        long.push(6);
        assert_eq!(parse(&long), None);
        // Wrong count, short value list.
        assert_eq!(parse(&build(DEVICE, "x", &[0.0; 60])), None);
        assert_eq!(parse(&build(DEVICE, "x", &[0.0; 62])), None);
        // NaN / infinite values.
        let mut v = values(&[]);
        v[3] = f32::NAN;
        assert_eq!(parse(&build(DEVICE, "x", &v)), None);
        v[3] = f32::INFINITY;
        assert_eq!(parse(&build(DEVICE, "x", &v)), None);
        // Absurd or negative name length.
        for len in [-1i32, 5000, i32::MAX] {
            let mut d = vec![6u8];
            d.extend(len.to_be_bytes());
            d.extend([0u8; 400]);
            assert_eq!(parse(&d), None, "{len}");
        }
        for junk in [
            &b""[..],
            b"hello",
            &[0xff; 300][..],
            b"iFacialMocap-ish|text-5",
        ] {
            assert!(!apply(&mut t, junk).any());
        }
        assert_eq!(t, Tracking::default());
    }
}
