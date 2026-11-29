//! PlayStation VR2 eye tracking through PSVR2 Toolkit.
//!
//! PSVR2 Toolkit (<https://github.com/BnuuySolutions/PSVR2Toolkit>, MIT,
//! read at `16981865`) modifies Sony's SteamVR driver and shares the
//! headset's Tobii gaze state with other apps. Two ways in:
//!
//! - **C API** (current): `psvr2_toolkit_capi.dll`, found through the
//!   directory written to `%TEMP%\psvr2tk_capi_path.txt`, hands out a copy
//!   of the raw `hmd2_gaze_status_t` ([`GazeStatus`], 328 bytes).
//! - **Legacy IPC** (older installs, and what the VRCFaceTracking module
//!   v0.0.3 uses): `psvr2_toolkit_legacy_ipc_server.exe` on TCP
//!   127.0.0.1:3364, see [`ipc`].
//!
//! The conversion matches the official VRCFaceTracking module
//! (<https://github.com/BnuuySolutions/PSVR2Toolkit.VRCFT>, MIT, read at
//! `787df8c7`, `Psvr2TrackingModule.cs`), so avatars see the same values:
//! - gaze = the per-eye unit direction's (x, y) with **x negated** (the
//!   Tobii convention is +x = the user's left);
//! - openness = `blink ? 0 : 1` (the headset only reports a blink bool)
//!   through a 15-sample moving average ([`LowPass`], ported from
//!   ghostiam's `LowPassFilter.cs`, MIT, which that module copies);
//! - pupil diameter in mm passed through; the module pins VRCFaceTracking's
//!   dilation range to [`PUPIL_RANGE_MM`].
//!
//! Each value is only written while its validity flag is set.
//!
//! **Licence note:** PSVR2 Toolkit's code is MIT, but its README adds that
//! the eye-tracking data "must not be used in commercial environments
//! and/or for commercial purposes". RSFaceTracking is free; a paid Steam
//! release has to revisit this source.
//!
//! MIT License, Copyright (c) 2025-2026 Bnuuy Solutions (struct layouts,
//! IPC protocol, module conversion).

use crate::tracking::{Touched, Tracking};
use std::mem::{offset_of, size_of};

/// `hmd2_gaze_status_t.magic` for a gaze state packet ("GS").
pub const MAGIC: [u8; 2] = *b"GS";

/// Pupil range (mm) the VRCFaceTracking module forces on every update
/// (`_minDilation = 0`, `_maxDilation = 10`), so `v2/PupilDilation` is
/// the average pupil / 10. For the integrator: [`crate::tracking::PupilRange`]
/// learns its range instead; pin it to this while PS VR2 is the source to
/// match exactly.
pub const PUPIL_RANGE_MM: (f32, f32) = (0.0, 10.0);

/// Samples in the openness moving average (`k_noiseFilterSamples`).
pub const OPENNESS_SAMPLES: usize = 15;

/// `hmd2_gaze_bool_t`: a `uint32_t` enum, 0 / 1.
pub type GazeBool = u32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// `hmd2_gaze_wearable_eye_t` (`projects/common/hmd2_gaze.h`), 72 bytes:
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | bool32 | is_gaze_origin_valid |
/// | 4   | vec3 | gaze_origin_mm |
/// | 16  | bool32 | is_gaze_dir_valid |
/// | 20  | vec3 | gaze_dir_norm |
/// | 32  | bool32 | is_pupil_dia_valid |
/// | 36  | f32 | pupil_dia_mm |
/// | 40  | bool32 | is_pupil_pos_in_sensor_area_valid |
/// | 44  | vec2 | pupil_pos_in_sensor_area |
/// | 52  | bool32 | is_pos_guide_valid |
/// | 56  | vec2 | pos_guide |
/// | 64  | bool32 | is_blink_valid |
/// | 68  | bool32 | blink |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WearableEye {
    pub is_gaze_origin_valid: GazeBool,
    pub gaze_origin_mm: Vec3,
    pub is_gaze_dir_valid: GazeBool,
    pub gaze_dir_norm: Vec3,
    pub is_pupil_dia_valid: GazeBool,
    pub pupil_dia_mm: f32,
    pub is_pupil_pos_in_sensor_area_valid: GazeBool,
    pub pupil_pos_in_sensor_area: Vec2,
    pub is_pos_guide_valid: GazeBool,
    pub pos_guide: Vec2,
    pub is_blink_valid: GazeBool,
    pub blink: GazeBool,
}

/// `hmd2_gaze_wearable_data_t`, 192 bytes (8-aligned):
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | i64 | timestamp |
/// | 8   | u32 | frame_counter |
/// | 12  | eye (72) | left |
/// | 84  | eye (72) | right |
/// | 156 | bool32 | is_gaze_origin_combined_valid |
/// | 160 | vec3 | gaze_origin_combined_mm |
/// | 172 | bool32 | is_gaze_dir_combined_valid |
/// | 176 | vec3 | gaze_dir_combined_norm |
/// | 188 | bool32 | is_convergence_distance_valid |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WearableData {
    pub timestamp: i64,
    pub frame_counter: u32,
    pub left: WearableEye,
    pub right: WearableEye,
    pub is_gaze_origin_combined_valid: GazeBool,
    pub gaze_origin_combined_mm: Vec3,
    pub is_gaze_dir_combined_valid: GazeBool,
    pub gaze_dir_combined_norm: Vec3,
    pub is_convergence_distance_valid: GazeBool,
}

/// `hmd2_gaze_foveated_gaze_t`, 56 bytes:
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | i64 | timestamp |
/// | 8   | u32 | frame_counter |
/// | 12  | u32 | tracking_state |
/// | 16  | vec3 | gaze_dir_left_norm |
/// | 28  | vec3 | gaze_dir_right_norm |
/// | 40  | vec3 | gaze_dir_combined_norm |
/// | 52  | f32 | convergence_distance_mm |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FoveatedGaze {
    pub timestamp: i64,
    pub frame_counter: u32,
    pub tracking_state: u32,
    pub gaze_dir_left_norm: Vec3,
    pub gaze_dir_right_norm: Vec3,
    pub gaze_dir_combined_norm: Vec3,
    pub convergence_distance_mm: f32,
}

/// `hmd2_gaze_status_t`, 0x148 = 328 bytes (the header has a
/// `static_assert` on it; natural alignment, no pack pragma):
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | u8 × 2 | magic ("GS") |
/// | 2   | u16 | version |
/// | 4   | u32 | size |
/// | 8   | f32 | exp_l |
/// | 12  | f32 | exp_r |
/// | 16  | u32 | led_status |
/// | 20  | u32 | exp_counter_l |
/// | 24  | u32 | exp_counter_r |
/// | 28  | u32 | led_counter |
/// | 32  | i32 | dsp_return_code |
/// | 36  | vec3 × 2 | lens_config (left, right) |
/// | 60  | u32 | user_calibration_id |
/// | 64  | vec3 | fr_gaze_origin |
/// | 76  | u8 | enabled_eye (0 L, 1 R, 2 both) |
/// | 77  | u8 | motor_sequence |
/// | 78  | u8 | motor_strength |
/// | 80  | [`WearableData`] (192) | wearable |
/// | 272 | [`FoveatedGaze`] (56) | foveated |
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GazeStatus {
    pub magic: [u8; 2],
    pub version: u16,
    pub size: u32,
    pub exp_l: f32,
    pub exp_r: f32,
    pub led_status: u32,
    pub exp_counter_l: u32,
    pub exp_counter_r: u32,
    pub led_counter: u32,
    pub dsp_return_code: i32,
    pub lens_config: [Vec3; 2],
    pub user_calibration_id: u32,
    pub fr_gaze_origin: Vec3,
    pub enabled_eye: u8,
    pub motor_sequence: u8,
    pub motor_strength: u8,
    pub wearable: WearableData,
    pub foveated: FoveatedGaze,
}

const _: () = {
    assert!(size_of::<Vec2>() == 8);
    assert!(size_of::<Vec3>() == 12);
    assert!(size_of::<WearableEye>() == 72);
    assert!(offset_of!(WearableEye, gaze_origin_mm) == 4);
    assert!(offset_of!(WearableEye, is_gaze_dir_valid) == 16);
    assert!(offset_of!(WearableEye, gaze_dir_norm) == 20);
    assert!(offset_of!(WearableEye, is_pupil_dia_valid) == 32);
    assert!(offset_of!(WearableEye, pupil_dia_mm) == 36);
    assert!(offset_of!(WearableEye, pupil_pos_in_sensor_area) == 44);
    assert!(offset_of!(WearableEye, pos_guide) == 56);
    assert!(offset_of!(WearableEye, is_blink_valid) == 64);
    assert!(offset_of!(WearableEye, blink) == 68);
    assert!(size_of::<WearableData>() == 192);
    assert!(offset_of!(WearableData, frame_counter) == 8);
    assert!(offset_of!(WearableData, left) == 12);
    assert!(offset_of!(WearableData, right) == 84);
    assert!(offset_of!(WearableData, is_gaze_origin_combined_valid) == 156);
    assert!(offset_of!(WearableData, gaze_origin_combined_mm) == 160);
    assert!(offset_of!(WearableData, is_gaze_dir_combined_valid) == 172);
    assert!(offset_of!(WearableData, gaze_dir_combined_norm) == 176);
    assert!(offset_of!(WearableData, is_convergence_distance_valid) == 188);
    assert!(size_of::<FoveatedGaze>() == 56);
    assert!(offset_of!(FoveatedGaze, gaze_dir_left_norm) == 16);
    assert!(offset_of!(FoveatedGaze, convergence_distance_mm) == 52);
    assert!(size_of::<GazeStatus>() == 0x148);
    assert!(offset_of!(GazeStatus, version) == 2);
    assert!(offset_of!(GazeStatus, size) == 4);
    assert!(offset_of!(GazeStatus, dsp_return_code) == 32);
    assert!(offset_of!(GazeStatus, lens_config) == 36);
    assert!(offset_of!(GazeStatus, user_calibration_id) == 60);
    assert!(offset_of!(GazeStatus, fr_gaze_origin) == 64);
    assert!(offset_of!(GazeStatus, enabled_eye) == 76);
    assert!(offset_of!(GazeStatus, motor_strength) == 78);
    assert!(offset_of!(GazeStatus, wearable) == 80);
    assert!(offset_of!(GazeStatus, foveated) == 272);
};

/// One eye's reading, whichever route it came by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeSample {
    /// Unit gaze direction (Tobii space: +x = the user's left).
    pub gaze_dir: Option<[f32; 3]>,
    pub pupil_mm: Option<f32>,
    pub blink: Option<bool>,
    /// The IPC server's `open` when `isOpenEnabled` (today always
    /// `blink ? 0 : 1`); preferred over `blink` like the module does.
    pub open: Option<f32>,
}

impl EyeSample {
    pub fn from_wearable(e: &WearableEye) -> EyeSample {
        let on = |b: GazeBool| b != 0;
        let d = e.gaze_dir_norm;
        EyeSample {
            gaze_dir: on(e.is_gaze_dir_valid).then_some([d.x, d.y, d.z]),
            pupil_mm: on(e.is_pupil_dia_valid).then_some(e.pupil_dia_mm),
            blink: on(e.is_blink_valid).then_some(on(e.blink)),
            open: None,
        }
    }
}

/// Ghostiam's `LowPassFilter` (MIT), as the PS VR2 module uses it: a ring
/// of `count - 1` samples starting at 0 (so the eyes fade open over the
/// first samples), averaged.
#[derive(Clone, Debug)]
pub struct LowPass {
    samples: Vec<f32>,
    index: usize,
}

impl LowPass {
    pub fn new(count: usize) -> LowPass {
        LowPass {
            samples: vec![0.0; count.max(2) - 1],
            index: 0,
        }
    }

    pub fn filter(&mut self, v: f32) -> f32 {
        // The original advances before writing; same order kept.
        self.index += 1;
        if self.index == self.samples.len() {
            self.index = 0;
        }
        self.samples[self.index] = v;
        self.samples.iter().sum::<f32>() / self.samples.len() as f32
    }
}

/// Per-source state that outlives one reading (the openness filters).
#[derive(Clone, Debug)]
pub struct Psvr2 {
    open: [LowPass; 2],
}

impl Default for Psvr2 {
    fn default() -> Psvr2 {
        Psvr2 {
            open: [
                LowPass::new(OPENNESS_SAMPLES),
                LowPass::new(OPENNESS_SAMPLES),
            ],
        }
    }
}

impl Psvr2 {
    /// Apply one new C API sample. Packets without the "GS" magic are
    /// ignored (nothing written yet, or not a gaze state).
    pub fn apply_status(&mut self, t: &mut Tracking, s: &GazeStatus) -> Touched {
        if s.magic != MAGIC {
            return Touched::default();
        }
        self.apply(
            t,
            [
                EyeSample::from_wearable(&s.wearable.left),
                EyeSample::from_wearable(&s.wearable.right),
            ],
        )
    }

    /// Apply one sample per eye, `[left, right]`.
    pub fn apply(&mut self, t: &mut Tracking, eyes: [EyeSample; 2]) -> Touched {
        let mut touched = false;
        for (i, s) in eyes.iter().enumerate() {
            let e = if i == 0 { &mut t.left } else { &mut t.right };
            let open = s
                .open
                .filter(|v| v.is_finite())
                .or(s.blink.map(|b| if b { 0.0 } else { 1.0 }));
            // The module only writes openness while the blink flag is valid.
            if let (Some(o), Some(_)) = (open, s.blink) {
                e.openness = self.open[i].filter(o).clamp(0.0, 1.0);
                touched = true;
            }
            if let Some([x, y, z]) = s.gaze_dir {
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    e.gaze = [(-x).clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)];
                    touched = true;
                }
            }
            if let Some(mm) = s.pupil_mm.filter(|v| v.is_finite()) {
                e.pupil_mm = mm;
                touched = true;
            }
        }
        Touched {
            eyes: touched,
            face: false,
        }
    }
}

/// PSVR2 Toolkit's legacy TCP IPC (`projects/psvr2_toolkit_legacy_ipc_server/
/// ipc_protocol.h`, `main.cpp`). Little-endian.
///
/// Every message is an 8-byte header, then `dataLen` bytes:
///
/// | off | type | field |
/// |-----|------|-------|
/// | 0   | u16 | type ([`CMD_HANDSHAKE`] …) |
/// | 2   | (pad 2) | |
/// | 4   | i32 | dataLen |
///
/// - Handshake request (8 bytes): `u16 ipcVersion` @0, pad, `u32 processId` @4.
/// - Handshake result (4 bytes): `u8 result` @0 (0 failed, 1 ok, 2 client
///   too new), pad, `u16 serverIpcVersion` @2. A failed handshake can be
///   retried on the same connection.
/// - Gaze request: no data. The reply is two eyes, left then right,
///   `#pragma pack(1)`, 1-byte bools, sized by the handshake's version:
///   v1 33 B/eye, v2 38 B/eye, v3 56 B/eye ([`parse_gaze`]).
pub mod ipc {
    use super::EyeSample;

    pub const PORT: u16 = 3364;
    /// Highest version we speak (the server's current one).
    pub const VERSION: u16 = 3;
    pub const HEADER_LEN: usize = 8;

    pub const CMD_PING: u16 = 0;
    pub const CMD_PONG: u16 = 1;
    pub const CMD_HANDSHAKE: u16 = 2;
    pub const CMD_HANDSHAKE_RESULT: u16 = 3;
    pub const CMD_GAZE_REQUEST: u16 = 4;
    pub const CMD_GAZE_RESULT: u16 = 5;

    pub const HANDSHAKE_FAILED: u8 = 0;
    pub const HANDSHAKE_OK: u8 = 1;
    pub const HANDSHAKE_OUTDATED: u8 = 2;

    /// Bytes per eye in each version's gaze reply.
    pub const EYE_LEN_V1: usize = 33;
    pub const EYE_LEN_V2: usize = 38;
    pub const EYE_LEN_V3: usize = 56;

    /// Biggest message we accept (a v3 gaze reply is 8 + 112).
    const MAX_DATA: usize = 1024;

    pub fn message(kind: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + data.len());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(data.len() as i32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    pub fn handshake(version: u16, pid: u32) -> Vec<u8> {
        let mut d = [0u8; 8];
        d[0..2].copy_from_slice(&version.to_le_bytes());
        d[4..8].copy_from_slice(&pid.to_le_bytes());
        message(CMD_HANDSHAKE, &d)
    }

    pub fn gaze_request() -> Vec<u8> {
        message(CMD_GAZE_REQUEST, &[])
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Msg {
        Handshake {
            result: u8,
            version: u16,
        },
        Gaze([EyeSample; 2]),
        Pong,
        /// A message we don't use (trigger effects, future types).
        Other(u16),
    }

    /// Splits the TCP stream into messages.
    #[derive(Debug, Default)]
    pub struct Reader {
        buf: Vec<u8>,
    }

    impl Reader {
        pub fn push(&mut self, bytes: &[u8]) {
            self.buf.extend_from_slice(bytes);
        }

        /// The next complete message. `Err` = garbage on the stream (the
        /// caller should reconnect).
        pub fn next_msg(&mut self) -> Result<Option<Msg>, String> {
            if self.buf.len() < HEADER_LEN {
                return Ok(None);
            }
            let kind = u16::from_le_bytes([self.buf[0], self.buf[1]]);
            let len = i32::from_le_bytes([self.buf[4], self.buf[5], self.buf[6], self.buf[7]]);
            if !(0..=MAX_DATA as i32).contains(&len) {
                return Err(format!("bad message length {len}"));
            }
            let len = len as usize;
            if self.buf.len() < HEADER_LEN + len {
                return Ok(None);
            }
            let data: Vec<u8> = self
                .buf
                .drain(..HEADER_LEN + len)
                .skip(HEADER_LEN)
                .collect();
            Ok(Some(match kind {
                CMD_PONG => Msg::Pong,
                CMD_HANDSHAKE_RESULT if data.len() >= 4 => Msg::Handshake {
                    result: data[0],
                    version: u16::from_le_bytes([data[2], data[3]]),
                },
                CMD_GAZE_RESULT => match parse_gaze(&data) {
                    Some(g) => Msg::Gaze(g),
                    None => Msg::Other(kind),
                },
                k => Msg::Other(k),
            }))
        }
    }

    fn f32_at(b: &[u8], at: usize) -> f32 {
        f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    fn eye(b: &[u8], eye_len: usize) -> EyeSample {
        let on = |at: usize| b[at] != 0;
        // Common to all versions: originValid @0, origin @1, dirValid @13,
        // dir @14, pupilValid @26, pupil @27.
        let gaze_dir = on(13).then(|| [f32_at(b, 14), f32_at(b, 18), f32_at(b, 22)]);
        let pupil_mm = on(26).then(|| f32_at(b, 27));
        // Blink valid, blink, (openEnabled, open) by version.
        let (bv, bl, oe) = match eye_len {
            EYE_LEN_V1 => (31, 32, None),
            EYE_LEN_V2 => (31, 32, Some(33)),
            _ => (49, 50, Some(51)),
        };
        let blink = on(bv).then(|| on(bl));
        let open = oe.filter(|&at| on(at)).map(|at| f32_at(b, at + 1));
        EyeSample {
            gaze_dir,
            pupil_mm,
            blink,
            open,
        }
    }

    /// A gaze reply, by its size: 66 (v1), 76 (v2) or 112 (v3) bytes.
    pub fn parse_gaze(d: &[u8]) -> Option<[EyeSample; 2]> {
        let n = match d.len() {
            l if l == 2 * EYE_LEN_V1 => EYE_LEN_V1,
            l if l == 2 * EYE_LEN_V2 => EYE_LEN_V2,
            l if l == 2 * EYE_LEN_V3 => EYE_LEN_V3,
            _ => return None,
        };
        Some([eye(&d[..n], n), eye(&d[n..], n)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye(dir: [f32; 3], pupil: f32, blink: bool) -> WearableEye {
        WearableEye {
            is_gaze_dir_valid: 1,
            gaze_dir_norm: Vec3 {
                x: dir[0],
                y: dir[1],
                z: dir[2],
            },
            is_pupil_dia_valid: 1,
            pupil_dia_mm: pupil,
            is_blink_valid: 1,
            blink: blink as u32,
            ..Default::default()
        }
    }

    fn status(l: WearableEye, r: WearableEye) -> GazeStatus {
        let mut s = GazeStatus {
            magic: MAGIC,
            ..Default::default()
        };
        s.wearable.left = l;
        s.wearable.right = r;
        s
    }

    /// Four bytes at `at` inside the struct, to check fields land where
    /// the C header puts them.
    fn word(s: &GazeStatus, at: usize) -> [u8; 4] {
        assert!(at + 4 <= size_of::<GazeStatus>());
        // SAFETY: in bounds (checked above), and every offset the tests
        // read is inside an initialised field, never padding.
        unsafe {
            std::ptr::read_unaligned((s as *const GazeStatus as *const u8).add(at) as *const [u8; 4])
        }
    }

    #[test]
    fn status_layout_matches_the_header() {
        assert_eq!(size_of::<GazeStatus>(), 328);
        let mut s = status(eye([0.25, -0.5, 0.8], 4.5, true), eye([0.0; 3], 0.0, false));
        s.foveated.convergence_distance_mm = 7.0;
        s.version = 7;
        assert_eq!(&word(&s, 0)[..], &[b'G', b'S', 7, 0]);
        let f = |at: usize| f32::from_le_bytes(word(&s, at));
        let u = |at: usize| u32::from_le_bytes(word(&s, at));
        // wearable @80, left @+12: dir valid @16, dir @20, pupil @36, blink @68.
        assert_eq!(u(80 + 12 + 16), 1);
        assert_eq!(f(80 + 12 + 20), 0.25);
        assert_eq!(f(80 + 12 + 24), -0.5);
        assert_eq!(f(80 + 12 + 36), 4.5);
        assert_eq!(u(80 + 12 + 68), 1);
        assert_eq!(f(272 + 52), 7.0);
    }

    #[test]
    fn gaze_x_is_flipped_and_y_kept() {
        let mut p = Psvr2::default();
        let mut t = Tracking::default();
        // Tobii +x is the user's left: a gaze to the user's right is -x.
        let s = status(
            eye([-0.3, 0.2, 0.93], 3.0, false),
            eye([0.1, -0.4, 0.9], 3.5, false),
        );
        assert!(p.apply_status(&mut t, &s).eyes);
        assert_eq!(t.left.gaze, [0.3, 0.2]);
        assert_eq!(t.right.gaze, [-0.1, -0.4]);
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (3.0, 3.5));
    }

    #[test]
    fn blink_is_smoothed_into_openness() {
        let mut p = Psvr2::default();
        let mut t = Tracking::default();
        let open = status(eye([0.0; 3], 3.0, false), eye([0.0; 3], 3.0, false));
        // The filter starts at zero: eyes fade open over 14 samples.
        p.apply_status(&mut t, &open);
        assert!((t.left.openness - 1.0 / 14.0).abs() < 1e-6);
        for _ in 0..20 {
            p.apply_status(&mut t, &open);
        }
        assert!((t.left.openness - 1.0).abs() < 1e-6);
        // A blink on the left eye only, for 7 samples: half closed.
        let blink = status(eye([0.0; 3], 3.0, true), eye([0.0; 3], 3.0, false));
        for _ in 0..7 {
            p.apply_status(&mut t, &blink);
        }
        assert!((t.left.openness - 0.5).abs() < 1e-6, "{}", t.left.openness);
        assert!((t.right.openness - 1.0).abs() < 1e-6);
    }

    #[test]
    fn invalid_fields_are_left_alone() {
        let mut p = Psvr2::default();
        let mut t = Tracking::default();
        t.left.gaze = [0.5, 0.5];
        t.left.pupil_mm = 4.0;
        let mut s = status(WearableEye::default(), WearableEye::default());
        assert!(!p.apply_status(&mut t, &s).any(), "nothing valid");
        assert_eq!(t.left.gaze, [0.5, 0.5]);
        assert_eq!(t.left.pupil_mm, 4.0);
        assert_eq!(t.left.openness, 1.0);
        // Wrong magic: ignored even with valid data.
        s.wearable.left = eye([0.9, 0.0, 0.1], 2.0, true);
        s.magic = [0, 0];
        assert!(!p.apply_status(&mut t, &s).any());
        assert_eq!(t.left.gaze, [0.5, 0.5]);
        // NaN gaze ignored.
        s.magic = MAGIC;
        s.wearable.left.gaze_dir_norm.x = f32::NAN;
        p.apply_status(&mut t, &s);
        assert_eq!(t.left.gaze, [0.5, 0.5]);
    }

    fn ipc_eye(v: usize, dir: [f32; 3], pupil: f32, blink: bool, open: Option<f32>) -> Vec<u8> {
        let mut b = vec![1u8];
        b.extend([0.0f32; 3].iter().flat_map(|f| f.to_le_bytes()));
        b.push(1);
        b.extend(dir.iter().flat_map(|f| f.to_le_bytes()));
        b.push(1);
        b.extend(pupil.to_le_bytes());
        if v == 3 {
            b.push(0);
            b.extend([0u8; 8]);
            b.push(0);
            b.extend([0u8; 8]);
        }
        b.push(1);
        b.push(blink as u8);
        if v >= 2 {
            b.push(open.is_some() as u8);
            b.extend(open.unwrap_or(0.0).to_le_bytes());
        }
        b
    }

    #[test]
    fn ipc_gaze_replies_of_every_version_parse() {
        for (v, len) in [(1, 33), (2, 38), (3, 56)] {
            let mut d = ipc_eye(v, [0.1, 0.2, 0.9], 3.0, true, Some(0.0));
            assert_eq!(d.len(), len, "v{v}");
            d.extend(ipc_eye(v, [-0.1, 0.0, 1.0], 4.0, false, Some(1.0)));
            let [l, r] = ipc::parse_gaze(&d).unwrap();
            assert_eq!(l.gaze_dir, Some([0.1, 0.2, 0.9]), "v{v}");
            assert_eq!((l.pupil_mm, l.blink), (Some(3.0), Some(true)));
            assert_eq!((r.pupil_mm, r.blink), (Some(4.0), Some(false)));
            assert_eq!(r.open, (v >= 2).then_some(1.0));
        }
        assert!(ipc::parse_gaze(&[0u8; 70]).is_none());
    }

    #[test]
    fn ipc_stream_splits_into_messages() {
        let hs = ipc::handshake(3, 1234);
        assert_eq!(hs.len(), 16);
        assert_eq!(&hs[0..2], &2u16.to_le_bytes());
        assert_eq!(&hs[4..8], &8i32.to_le_bytes());
        assert_eq!(&hs[8..10], &3u16.to_le_bytes());
        assert_eq!(&hs[12..16], &1234u32.to_le_bytes());
        assert_eq!(ipc::gaze_request(), vec![4, 0, 0, 0, 0, 0, 0, 0]);

        let mut stream = ipc::message(ipc::CMD_HANDSHAKE_RESULT, &[1, 0, 3, 0]);
        let mut gaze = ipc_eye(3, [0.0, 0.0, 1.0], 3.0, false, None);
        gaze.extend(ipc_eye(3, [0.0, 0.0, 1.0], 3.0, false, None));
        stream.extend(ipc::message(ipc::CMD_GAZE_RESULT, &gaze));
        let mut r = ipc::Reader::default();
        // Fed a byte at a time: messages only come out whole.
        let mut got = Vec::new();
        for b in &stream {
            r.push(&[*b]);
            while let Some(m) = r.next_msg().unwrap() {
                got.push(m);
            }
        }
        assert_eq!(
            got[0],
            ipc::Msg::Handshake {
                result: ipc::HANDSHAKE_OK,
                version: 3
            }
        );
        assert!(matches!(got[1], ipc::Msg::Gaze(_)));
        assert_eq!(got.len(), 2);
        // A hostile length is an error, not an allocation.
        let mut r = ipc::Reader::default();
        r.push(&[5, 0, 0, 0, 0xff, 0xff, 0xff, 0x7f]);
        assert!(r.next_msg().is_err());
    }

    #[test]
    fn ipc_open_value_is_preferred_and_only_used_with_blink_valid() {
        let mut p = Psvr2::default();
        let mut t = Tracking::default();
        let s = EyeSample {
            blink: Some(false),
            open: Some(0.0),
            ..Default::default()
        };
        for _ in 0..20 {
            p.apply(&mut t, [s, EyeSample::default()]);
        }
        assert_eq!(t.left.openness, 0.0, "open wins over blink");
        assert_eq!(t.right.openness, 1.0, "no blink flag: untouched");
    }
}
