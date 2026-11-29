//! Matching the current avatar's parameters and producing what to send.
//!
//! Matching and encoding follow VRCFaceTracking (Apache-2.0, see
//! docs/VRCFaceTracking-LICENSE.txt: `OSC/DataTypes/BaseParameter.cs`,
//! `BinaryBaseParameter.cs`, `Params/Expressions/NativeParameters.cs`):
//! - a parameter matches when the avatar's address *ends with* `/NAME`
//!   (any prefix, e.g. `FT/`), but not right after a `vN/` segment, so
//!   legacy names never grab v2 ones;
//! - binary parameters are bool bits `NAME1`, `NAME2`, `NAME4` … of
//!   `|v|` scaled to `2^bits`, with `NAMENegative` for the sign;
//! - avatars with VRChat's native face tracking get only the
//!   `/tracking/face/v1` blob; avatars without eye parameters get VRChat's
//!   built-in eye tracking (`/tracking/eye/*`).

use crate::params::{self, Def, Kind, ValueFn, View};
use crate::tracking::{PupilRange, Tracking};
use rsf_osc::{Arg, Message};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamType {
    Float,
    Bool,
    Int,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AvatarParam {
    /// Full OSC address, e.g. `/avatar/parameters/FT/v2/EyeLeftX`.
    pub address: String,
    pub ty: ParamType,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Avatar {
    pub id: String,
    pub name: String,
    /// The avatar has VRChat's native Face Tracking section.
    pub full_face_tracking: bool,
    pub params: Vec<AvatarParam>,
}

/// `address` ends with `/name` (not right after `vN/`), or is `name`.
fn matches(address: &str, name: &str) -> bool {
    if address == name {
        return true;
    }
    let Some(prefix) = address.strip_suffix(name).and_then(|p| p.strip_suffix('/')) else {
        return false;
    };
    !ends_with_version(prefix)
}

/// `…v2`: a `v` then one or more digits at the end.
fn ends_with_version(s: &str) -> bool {
    let digits = s.bytes().rev().take_while(u8::is_ascii_digit).count();
    digits > 0 && s[..s.len() - digits].ends_with('v')
}

/// For a bool `address` that is `…/NAME<digits>`: those digits.
fn binary_index(address: &str, name: &str) -> Option<u32> {
    let digits = address.bytes().rev().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let (head, num) = address.split_at(address.len() - digits);
    if !matches(head, name) {
        return None;
    }
    num.parse().ok()
}

/// One avatar parameter we drive, and how.
enum Bound {
    Float(ValueFn),
    BoolBelow(ValueFn, f32),
    Bool(ValueFn),
    /// One bit of a binary parameter.
    Bit {
        value: ValueFn,
        shift: u32,
        steps: u32,
        negative: bool,
    },
    /// The sign of a binary parameter.
    Negative(ValueFn),
}

struct Out {
    address: String,
    how: Bound,
    last: Option<Arg>,
}

/// What a given avatar gets, built once per avatar change.
pub struct Plan {
    outs: Vec<Out>,
    /// Send `/tracking/eye/LeftRightPitchYaw` (no eye gaze params).
    native_gaze: bool,
    /// Send `/tracking/eye/EyesClosedAmount` (no eye lid params).
    native_closed: bool,
    /// Send only the native face blob.
    full_face: bool,
    last_gaze: Option<[f32; 4]>,
    last_closed: Option<f32>,
}

impl Plan {
    pub fn new(avatar: &Avatar) -> Plan {
        let defs = params::all();
        let mut plan = Plan {
            outs: Vec::new(),
            native_gaze: false,
            native_closed: false,
            full_face: avatar.full_face_tracking,
            last_gaze: None,
            last_closed: None,
        };
        if plan.full_face {
            return plan;
        }
        let find = |name: &str, ty: ParamType| {
            avatar
                .params
                .iter()
                .find(|p| p.ty == ty && matches(&p.address, name))
        };
        for d in &defs {
            match d.kind {
                Kind::Float => {
                    if let Some(p) = find(&d.name, ParamType::Float) {
                        plan.outs.push(Out {
                            address: p.address.clone(),
                            how: Bound::Float(d.value.clone()),
                            last: None,
                        });
                    }
                }
                Kind::BoolBelow(th) => {
                    if let Some(p) = find(&d.name, ParamType::Bool) {
                        plan.outs.push(Out {
                            address: p.address.clone(),
                            how: Bound::BoolBelow(d.value.clone(), th),
                            last: None,
                        });
                    }
                }
                Kind::Bool => {
                    if let Some(p) = find(&d.name, ParamType::Bool) {
                        plan.outs.push(Out {
                            address: p.address.clone(),
                            how: Bound::Bool(d.value.clone()),
                            last: None,
                        });
                    }
                }
                Kind::Binary => plan.bind_binary(avatar, d),
            }
        }
        // VRCFaceTracking checks against v2 and the legacy *eye* names only
        // (`IsEyeParameter`): a legacy lip name like `JawX` at the end of
        // an `…Eye…` address must not switch built-in eye tracking off.
        let mut eye_defs = params::v2();
        eye_defs.extend(params::legacy_eye());
        plan.native_gaze =
            !has_eye_param(avatar, &eye_defs, |a| a.contains('X') || a.contains('Y'));
        plan.native_closed = !has_eye_param(avatar, &eye_defs, |a| {
            a.contains("Open") || a.contains("Lid")
        });
        plan
    }

    fn bind_binary(&mut self, avatar: &Avatar, d: &Def) {
        let negative_name = format!("{}Negative", d.name);
        let negative = avatar
            .params
            .iter()
            .find(|p| p.ty == ParamType::Bool && matches(&p.address, &negative_name));
        // Bits: NAME1, NAME2, NAME4 … (powers of two only).
        let mut bits: Vec<(String, u32)> = Vec::new();
        for p in avatar.params.iter().filter(|p| p.ty == ParamType::Bool) {
            if let Some(i) = binary_index(&p.address, &d.name) {
                if i > 0
                    && i.is_power_of_two()
                    && !bits.iter().any(|(_, s)| *s == i.trailing_zeros())
                {
                    bits.push((p.address.clone(), i.trailing_zeros()));
                }
            }
        }
        if bits.is_empty() {
            return;
        }
        let steps = 1u32 << bits.len();
        if let Some(n) = negative {
            self.outs.push(Out {
                address: n.address.clone(),
                how: Bound::Negative(d.value.clone()),
                last: None,
            });
        }
        for (address, shift) in bits {
            self.outs.push(Out {
                address,
                how: Bound::Bit {
                    value: d.value.clone(),
                    shift,
                    steps,
                    negative: negative.is_some(),
                },
                last: None,
            });
        }
    }

    /// How many avatar parameters this plan drives (UI / logs).
    pub fn driven(&self) -> usize {
        self.outs.len()
    }

    pub fn mode(&self) -> &'static str {
        if self.full_face {
            "VRChat native face tracking"
        } else if !self.outs.is_empty() {
            "face-tracking parameters"
        } else {
            "VRChat built-in eye tracking"
        }
    }

    /// Everything that changed since the last call.
    pub fn frame(&mut self, t: &Tracking, pupils: &mut PupilRange) -> Vec<Message> {
        let view = View {
            t,
            pupil_norm: pupils.update(t),
        };
        let mut out = Vec::new();
        if self.full_face {
            // Sent every tick, like VRChat expects for the blob.
            out.push(Message::new(
                "/tracking/face/v1",
                vec![Arg::Blob(t.native_blob().to_vec())],
            ));
            return out;
        }
        for o in &mut self.outs {
            let arg = match &o.how {
                Bound::Float(v) => Arg::Float(v(&view)),
                Bound::BoolBelow(v, th) => Arg::Bool(v(&view) < *th),
                Bound::Bool(v) => Arg::Bool(v(&view) != 0.0),
                Bound::Negative(v) => Arg::Bool(v(&view) < 0.0),
                Bound::Bit {
                    value,
                    shift,
                    steps,
                    negative,
                } => Arg::Bool(bit(value(&view), *shift, *steps, *negative)),
            };
            if o.last.as_ref() != Some(&arg) {
                o.last = Some(arg.clone());
                out.push(Message::new(o.address.clone(), vec![arg]));
            }
        }
        if self.native_gaze {
            let deg = |g: [f32; 2]| [-g[1].atan().to_degrees(), g[0].atan().to_degrees()];
            let (l, r) = (deg(t.left.gaze), deg(t.right.gaze));
            let v = [l[0], l[1], r[0], r[1]];
            if self.last_gaze != Some(v) {
                self.last_gaze = Some(v);
                out.push(Message::new(
                    "/tracking/eye/LeftRightPitchYaw",
                    v.iter().map(|x| Arg::Float(*x)).collect(),
                ));
            }
        }
        if self.native_closed {
            let v = 1.0 - t.combined_openness();
            if self.last_closed != Some(v) {
                self.last_closed = Some(v);
                out.push(Message::new(
                    "/tracking/eye/EyesClosedAmount",
                    vec![Arg::Float(v)],
                ));
            }
        }
        out
    }
}

/// Bit `shift` of `|v|` scaled to `steps` (all bits at full value; a
/// negative value is 0 unless the avatar has a Negative parameter).
fn bit(v: f32, shift: u32, steps: u32, negative: bool) -> bool {
    if !negative && v < 0.0 {
        return false;
    }
    let a = v.abs();
    if a > 0.99999 {
        return true;
    }
    let big = (a * steps as f32) as u32;
    (big >> shift) & 1 == 1
}

/// The avatar has an eye parameter we know (address mentions "Eye" and
/// passes `extra`, and ends with one of our parameter names).
fn has_eye_param(avatar: &Avatar, defs: &[Def], extra: impl Fn(&str) -> bool) -> bool {
    avatar
        .params
        .iter()
        .filter(|p| {
            let name = p.address.rsplit('/').next().unwrap_or("");
            name.contains("Eye") && extra(name)
        })
        .any(|p| defs.iter().any(|d| p.address.ends_with(&d.name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::shape;

    fn p(addr: &str, ty: ParamType) -> AvatarParam {
        AvatarParam {
            address: format!("/avatar/parameters/{addr}"),
            ty,
        }
    }

    fn avatar(params: Vec<AvatarParam>) -> Avatar {
        Avatar {
            id: "avtr_test".into(),
            name: "Test".into(),
            full_face_tracking: false,
            params,
        }
    }

    fn sent(msgs: &[Message]) -> Vec<(String, Arg)> {
        msgs.iter()
            .map(|m| {
                (
                    m.addr.trim_start_matches("/avatar/parameters/").to_string(),
                    m.args[0].clone(),
                )
            })
            .collect()
    }

    #[test]
    fn names_match_with_any_prefix_but_not_across_versions() {
        assert!(matches("/avatar/parameters/FT/v2/EyeLeftX", "v2/EyeLeftX"));
        assert!(matches("/avatar/parameters/v2/EyeLeftX", "v2/EyeLeftX"));
        assert!(matches("LeftEyeLid", "LeftEyeLid"));
        assert!(
            !matches("/avatar/parameters/FT/v2/EyesX", "EyesX"),
            "legacy name inside a v2 path"
        );
        assert!(!matches("/avatar/parameters/MyEyeLeftX", "v2/EyeLeftX"));
        assert!(!matches(
            "/avatar/parameters/FT/v2/EyeLeftX1",
            "v2/EyeLeftX"
        ));
        assert_eq!(
            binary_index("/avatar/parameters/FT/v2/EyeLeftX4", "v2/EyeLeftX"),
            Some(4)
        );
        assert_eq!(
            binary_index("/avatar/parameters/FT/v2/EyeLeftX", "v2/EyeLeftX"),
            None
        );
    }

    #[test]
    fn binary_bits_match_vrcft() {
        // 3 bits -> 8 steps: 0.5 -> 4 -> 100b.
        assert_eq!(
            [
                bit(0.5, 0, 8, false),
                bit(0.5, 1, 8, false),
                bit(0.5, 2, 8, false)
            ],
            [false, false, true]
        );
        // 0.99 -> 7 -> 111b; full value sets everything.
        assert!((0..3).all(|s| bit(0.99, s, 8, false)));
        assert!((0..3).all(|s| bit(1.0, s, 8, false)));
        // Negative without a Negative param: cut to 0.
        assert!((0..3).all(|s| !bit(-0.9, s, 8, false)));
        assert!(bit(-0.5, 2, 8, true), "|v| with a Negative param");
    }

    #[test]
    fn floats_bools_and_binary_go_out_and_only_on_change() {
        let a = avatar(vec![
            p("FT/v2/EyeLeftX", ParamType::Float),
            p("FT/v2/EyeOpen", ParamType::Bool),
            p("FT/v2/EyeLidLeft1", ParamType::Bool),
            p("FT/v2/EyeLidLeft2", ParamType::Bool),
            p("FT/v2/EyeLidLeft4", ParamType::Bool),
            p("Unrelated", ParamType::Float),
        ]);
        let mut plan = Plan::new(&a);
        assert_eq!(plan.driven(), 5);
        let mut pupils = PupilRange::default();
        let mut t = Tracking::default();
        t.left.gaze = [0.3, 0.0];
        t.left.openness = 0.4;
        let first = sent(&plan.frame(&t, &mut pupils));
        assert!(first.contains(&("FT/v2/EyeLeftX".into(), Arg::Float(0.3))));
        // EyeOpen = 0.7, bool means "below 0.5": false.
        assert!(first.contains(&("FT/v2/EyeOpen".into(), Arg::Bool(false))));
        // EyeLidLeft = 0.4*0.75 = 0.3 -> 2.4 -> 2 = 010b.
        assert!(first.contains(&("FT/v2/EyeLidLeft1".into(), Arg::Bool(false))));
        assert!(first.contains(&("FT/v2/EyeLidLeft2".into(), Arg::Bool(true))));
        assert!(first.contains(&("FT/v2/EyeLidLeft4".into(), Arg::Bool(false))));
        // The avatar has eye params: no built-in eye tracking.
        assert!(!first.iter().any(|(a, _)| a.starts_with("/tracking")));
        assert!(plan.frame(&t, &mut pupils).is_empty(), "nothing changed");
        t.left.gaze = [0.5, 0.0];
        assert_eq!(
            sent(&plan.frame(&t, &mut pupils)),
            vec![("FT/v2/EyeLeftX".into(), Arg::Float(0.5))]
        );
    }

    #[test]
    fn avatars_without_eye_params_get_vrchat_eye_tracking() {
        let mut plan = Plan::new(&avatar(vec![p("SomeToggle", ParamType::Bool)]));
        assert_eq!(plan.mode(), "VRChat built-in eye tracking");
        let mut t = Tracking::default();
        t.left.gaze = [1.0, 1.0]; // 45° right, 45° up
        t.right.openness = 0.0;
        let msgs = plan.frame(&t, &mut PupilRange::default());
        let gaze = msgs
            .iter()
            .find(|m| m.addr == "/tracking/eye/LeftRightPitchYaw")
            .unwrap();
        let v: Vec<f32> = gaze
            .args
            .iter()
            .map(|a| if let Arg::Float(f) = a { *f } else { f32::NAN })
            .collect();
        assert!(
            (v[0] + 45.0).abs() < 1e-4 && (v[1] - 45.0).abs() < 1e-4,
            "{v:?}: pitch is +down"
        );
        let closed = msgs
            .iter()
            .find(|m| m.addr == "/tracking/eye/EyesClosedAmount")
            .unwrap();
        assert_eq!(closed.args[0], Arg::Float(0.5));
    }

    #[test]
    fn native_face_tracking_avatars_get_only_the_blob() {
        let mut a = avatar(vec![p("FT/v2/EyeLeftX", ParamType::Float)]);
        a.full_face_tracking = true;
        let mut plan = Plan::new(&a);
        let mut t = Tracking::default();
        t.shapes[shape::EYE_WIDE_LEFT] = 1.0;
        let msgs = plan.frame(&t, &mut PupilRange::default());
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].addr, "/tracking/face/v1");
        let Arg::Blob(b) = &msgs[0].args[0] else {
            panic!()
        };
        assert_eq!(b.len(), 102);
        assert_eq!(
            plan.frame(&t, &mut PupilRange::default()).len(),
            1,
            "every tick"
        );
    }

    #[test]
    fn legacy_avatars_are_driven_too() {
        let a = avatar(vec![
            p("LeftEyeX", ParamType::Float),
            p("LeftEyeLid", ParamType::Float),
            p("EyesWidenToggle", ParamType::Bool),
        ]);
        let mut plan = Plan::new(&a);
        assert_eq!(plan.driven(), 3);
        let mut t = Tracking::default();
        t.left.gaze = [-0.2, 0.0];
        let mut pupils = PupilRange::default();
        let s = sent(&plan.frame(&t, &mut pupils));
        assert!(s.contains(&("LeftEyeX".into(), Arg::Float(-0.2))));
        // A plain open eye is exactly 0.8: not widened.
        assert!(s.contains(&("EyesWidenToggle".into(), Arg::Bool(false))));
        t.shapes[shape::EYE_WIDE_LEFT] = 0.5;
        t.shapes[shape::EYE_WIDE_RIGHT] = 0.5;
        assert!(sent(&plan.frame(&t, &mut pupils))
            .contains(&("EyesWidenToggle".into(), Arg::Bool(true))));
    }

    #[test]
    fn face_params_go_through_the_same_machinery() {
        let a = avatar(vec![
            p("FT/v2/JawOpen", ParamType::Float),
            p("FT/v2/MouthSmileLeft", ParamType::Float),
            p("FT/v2/JawX1", ParamType::Bool),
            p("FT/v2/JawX2", ParamType::Bool),
            p("FT/v2/JawX4", ParamType::Bool),
            p("FT/v2/JawXNegative", ParamType::Bool),
            // Legacy SRanipal names, with and without a prefix.
            p("FT/JawOpen", ParamType::Float),
            p("TongueSteps", ParamType::Float),
            // Ends in a legacy lip name but isn't one (no `/` before it),
            // and must not count as an eye parameter either.
            p("MyEyeJawX", ParamType::Float),
        ]);
        let mut plan = Plan::new(&a);
        assert_eq!(plan.driven(), 8);
        let mut t = Tracking::default();
        t.shapes[shape::JAW_OPEN] = 0.8;
        t.shapes[shape::MOUTH_CLOSED] = 0.3;
        t.shapes[shape::JAW_LEFT] = 0.7;
        t.shapes[shape::JAW_RIGHT] = 0.2;
        t.shapes[shape::MOUTH_CORNER_PULL_LEFT] = 1.0;
        let s = sent(&plan.frame(&t, &mut PupilRange::default()));
        let float = |addr: &str| {
            s.iter()
                .find_map(|(a, v)| match v {
                    Arg::Float(f) if a == addr => Some(*f),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{addr} not sent"))
        };
        assert_eq!(float("FT/v2/JawOpen"), 0.8);
        assert!((float("FT/v2/MouthSmileLeft") - 0.8).abs() < 1e-6);
        // Legacy JawOpen is gated by the closed lips.
        assert!((float("FT/JawOpen") - 0.5).abs() < 1e-6);
        assert_eq!(float("TongueSteps"), -1.0, "tongue fully in");
        // JawX = -0.5: |v| 0.5 of 8 steps = 4 = 100b, plus the sign.
        for (addr, want) in [
            ("FT/v2/JawX1", false),
            ("FT/v2/JawX2", false),
            ("FT/v2/JawX4", true),
            ("FT/v2/JawXNegative", true),
        ] {
            assert!(s.contains(&(addr.into(), Arg::Bool(want))), "{addr}");
        }
        assert!(!s.iter().any(|(a, _)| a == "MyEyeJawX"));
        // No eye parameters: VRChat's own eye tracking keeps going.
        assert!(s
            .iter()
            .any(|(a, _)| a == "/tracking/eye/LeftRightPitchYaw"));
        assert!(s.iter().any(|(a, _)| a == "/tracking/eye/EyesClosedAmount"));
    }
}
