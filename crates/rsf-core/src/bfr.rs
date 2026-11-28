//! "BFR Link v1": how Babble Frame Runtime on the Steam Frame finds a PC
//! receiver and streams to it (UDP port 6767). Its default output, so a
//! Frame works with no headset-side settings.
//!
//! Implemented from the wire format (interoperability; Babble's code is
//! GPL and isn't used):
//! - control datagrams are JSON starting with `{`, carrying
//!   `"proto":"bfr-link","v":1,"type":…`:
//!   - `beacon` (headset, broadcast) → we answer `offer`
//!   - `query` (we broadcast at start) → headsets answer with a `beacon`
//!   - `ping` (headset, ~1 Hz per network path) → we answer `pong` with
//!     the number of data packets received
//!   - `bye` ends a session (either side)
//! - data datagrams are OSC bundles of eye values (see `babble`), only
//!   accepted from the session's headset;
//! - one headset at a time; 3 s without pings or data ends the session.
//!
//! Pure state machine: the app owns the socket.

use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};

pub const PORT: u16 = 6767;
const TIMEOUT_S: f64 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub sid: String,
    /// The headset's name as it announced itself.
    pub name: String,
    peers: Vec<IpAddr>,
    last: f64,
}

/// What a datagram (or a tick) asks the app to do.
#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub replies: Vec<(SocketAddr, Vec<u8>)>,
    pub data: Vec<rsf_osc::Message>,
    /// A session started (headset name).
    pub connected: Option<String>,
    /// The session ended: put its values back to neutral.
    pub ended: bool,
}

pub struct Link {
    mid: String,
    name: String,
    pub session: Option<Session>,
    rx: u64,
}

fn packet(kind: &str, fields: Value) -> Vec<u8> {
    let mut v = json!({"proto": "bfr-link", "v": 1, "type": kind});
    if let (Some(o), Value::Object(f)) = (v.as_object_mut(), fields) {
        o.extend(f);
    }
    v.to_string().into_bytes()
}

impl Link {
    /// `mid`: this receiver's id (random per run).
    pub fn new(mid: String, name: &str) -> Link {
        Link {
            mid,
            name: name.into(),
            session: None,
            rx: 0,
        }
    }

    /// Broadcast at start (and after a session ends) so headsets beacon.
    pub fn query(&self) -> Vec<u8> {
        packet("query", json!({"mid": self.mid}))
    }

    /// Sent to the headset on exit.
    pub fn bye(&self) -> Vec<u8> {
        packet("bye", json!({"mid": self.mid}))
    }

    fn offer(&self, busy: bool) -> Vec<u8> {
        packet(
            "offer",
            json!({"mid": self.mid, "name": self.name, "busy": busy, "eye": true, "face": true, "restart": false}),
        )
    }

    fn ours(&self, sid: &str) -> bool {
        self.session.as_ref().is_none_or(|s| s.sid == sid)
    }

    pub fn on_datagram(&mut self, from: SocketAddr, data: &[u8], now: f64) -> Step {
        let mut step = Step::default();
        if data.first() == Some(&b'{') {
            let Ok(v) = serde_json::from_slice::<Value>(data) else {
                return step;
            };
            if v["proto"] != "bfr-link" || v["v"] != 1 {
                return step;
            }
            let sid = v["sid"].as_str().unwrap_or("").to_string();
            match v["type"].as_str().unwrap_or("") {
                "beacon" if !sid.is_empty() => {
                    let busy = !self.ours(&sid);
                    step.replies.push((from, self.offer(busy)));
                }
                "ping" if !sid.is_empty() => {
                    if !self.ours(&sid) {
                        return step;
                    }
                    if self.session.is_none() {
                        let name = v["name"].as_str().unwrap_or("Steam Frame").to_string();
                        step.connected = Some(name.clone());
                        self.rx = 0;
                        self.session = Some(Session {
                            sid,
                            name,
                            peers: Vec::new(),
                            last: now,
                        });
                    }
                    let s = self.session.as_mut().expect("set above");
                    if !s.peers.contains(&from.ip()) {
                        s.peers.push(from.ip());
                    }
                    s.last = now;
                    let pong = packet(
                        "pong",
                        json!({"mid": self.mid, "seq": v["seq"].clone(), "rx": self.rx, "eye": true, "face": true, "restart": false}),
                    );
                    step.replies.push((from, pong));
                }
                "bye" if self.session.as_ref().is_some_and(|s| s.sid == sid) => {
                    self.session = None;
                    step.ended = true;
                }
                _ => {}
            }
            return step;
        }
        // Data: only from the headset we're talking to.
        let Some(s) = self.session.as_mut() else {
            return step;
        };
        if !s.peers.contains(&from.ip()) {
            return step;
        }
        s.last = now;
        self.rx += 1;
        step.data = rsf_osc::decode(data);
        step
    }

    /// Ends a session that went quiet.
    pub fn tick(&mut self, now: f64) -> Step {
        let mut step = Step::default();
        if self
            .session
            .as_ref()
            .is_some_and(|s| now - s.last > TIMEOUT_S)
        {
            self.session = None;
            step.ended = true;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_osc::{encode_bundle, Arg, Message};

    fn headset() -> SocketAddr {
        "192.168.1.50:6767".parse().unwrap()
    }

    fn ctl(kind: &str, extra: Value) -> Vec<u8> {
        packet(kind, extra)
    }

    fn parse(b: &[u8]) -> Value {
        serde_json::from_slice(b).unwrap()
    }

    #[test]
    fn a_frame_connects_streams_and_times_out() {
        let mut l = Link::new("pc1".into(), "RSFaceTracking");
        assert_eq!(parse(&l.query())["type"], "query");

        // Beacon → offer, not busy.
        let s = l.on_datagram(
            headset(),
            &ctl("beacon", json!({"sid": "f1", "name": "Frame", "eye": true})),
            0.0,
        );
        let offer = parse(&s.replies[0].1);
        assert_eq!(
            (
                offer["type"].as_str(),
                offer["busy"].as_bool(),
                offer["eye"].as_bool()
            ),
            (Some("offer"), Some(false), Some(true))
        );

        // Data before the session: ignored.
        let data = encode_bundle(&[Message::new("/LeftEyeX", vec![Arg::Float(0.5)])]);
        assert!(l.on_datagram(headset(), &data, 0.1).data.is_empty());

        // Ping starts the session and gets a pong with seq echoed.
        let s = l.on_datagram(
            headset(),
            &ctl("ping", json!({"sid": "f1", "seq": 7, "path": "lan"})),
            0.2,
        );
        assert_eq!(s.connected.as_deref(), Some("Steam Frame"));
        let pong = parse(&s.replies[0].1);
        assert_eq!(
            (
                pong["type"].as_str(),
                pong["seq"].as_i64(),
                pong["rx"].as_u64()
            ),
            (Some("pong"), Some(7), Some(0))
        );

        // Data now flows and is counted.
        assert_eq!(l.on_datagram(headset(), &data, 0.3).data.len(), 1);
        let s = l.on_datagram(headset(), &ctl("ping", json!({"sid": "f1", "seq": 8})), 1.0);
        assert_eq!(parse(&s.replies[0].1)["rx"].as_u64(), Some(1));

        // A stranger's data is ignored.
        assert!(l
            .on_datagram("10.0.0.9:6767".parse().unwrap(), &data, 1.1)
            .data
            .is_empty());

        // Quiet for 3 s: session over.
        assert!(!l.tick(3.9).ended);
        assert!(l.tick(4.1).ended);
        assert!(l.session.is_none());
    }

    #[test]
    fn one_headset_at_a_time_and_bye_ends_it() {
        let mut l = Link::new("pc1".into(), "RSFaceTracking");
        l.on_datagram(headset(), &ctl("ping", json!({"sid": "f1", "seq": 1})), 0.0);
        // A second headset is told we're busy and can't take over.
        let other: SocketAddr = "192.168.1.60:6767".parse().unwrap();
        let s = l.on_datagram(other, &ctl("beacon", json!({"sid": "f2"})), 0.5);
        assert_eq!(parse(&s.replies[0].1)["busy"], true);
        assert!(l
            .on_datagram(other, &ctl("ping", json!({"sid": "f2", "seq": 1})), 0.6)
            .replies
            .is_empty());
        assert!(
            l.on_datagram(headset(), &ctl("bye", json!({"sid": "f1"})), 0.7)
                .ended
        );
        assert!(l.session.is_none());
    }

    #[test]
    fn junk_is_ignored() {
        let mut l = Link::new("pc1".into(), "x");
        for junk in [
            &b"{not json"[..],
            br#"{"proto":"other","v":1,"type":"beacon","sid":"a"}"#,
            br#"{"proto":"bfr-link","v":2,"type":"beacon","sid":"a"}"#,
            b"\x00\x01",
        ] {
            assert_eq!(l.on_datagram(headset(), junk, 0.0), Step::default());
        }
    }
}
