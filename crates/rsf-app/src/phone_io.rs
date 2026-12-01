//! Phone and webcam sources for testing face tracking on desktop VRChat
//! without a headset: iPhone iFacialMocap (UDP 49983), iPhone Live Link
//! Face (UDP 11111), Android MeowFace (UDP 12345) and VMC senders such as
//! VSeeFace (UDP 39539). All listen only: the phone apps send to this PC.
//!
//! The three phone sources bind 0.0.0.0, because the phone reaches the PC
//! over the LAN. The VMC source binds 127.0.0.1 (the sender is on this PC).

use rsf_core::tracking::{Touched, Tracking};
use rsf_core::{ifacialmocap, livelink, meowface, vmc};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

/// No datagram for this long: the phone / sender isn't sending.
const QUIET_S: f64 = 3.0;

/// This PC's LAN address, as the phone would reach it (the address the
/// default route would use; nothing is sent).
fn local_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// One bound UDP port and its bookkeeping.
struct Rx {
    name: &'static str,
    sock: Option<UdpSocket>,
    bind_problem: Option<String>,
    last_data: Option<f64>,
    buf: Vec<u8>,
}

impl Rx {
    fn bind(name: &'static str, addr: Ipv4Addr, port: u16, rival: &str) -> Rx {
        let (sock, bind_problem) = match UdpSocket::bind((addr, port)) {
            Ok(s) => {
                let _ = s.set_nonblocking(true);
                (Some(s), None)
            }
            Err(e) => {
                tracing::warn!("{name}: binding UDP {port}: {e}");
                (
                    None,
                    Some(format!("{name}: port {port} is taken ({rival})")),
                )
            }
        };
        Rx {
            name,
            sock,
            bind_problem,
            last_data: None,
            buf: vec![0u8; 65536],
        }
    }

    fn port(&self) -> Option<u16> {
        self.sock.as_ref()?.local_addr().ok().map(|a| a.port())
    }

    /// Hands every waiting datagram to `f` (which says what it touched; a
    /// datagram that touched nothing doesn't count as data). Never blocks.
    fn drain(
        &mut self,
        now: f64,
        mut f: impl FnMut(&[u8], SocketAddr, &UdpSocket) -> Touched,
    ) -> Touched {
        let mut touched = Touched::default();
        let Some(s) = &self.sock else {
            return touched;
        };
        while let Ok((n, from)) = s.recv_from(&mut self.buf) {
            let got = f(&self.buf[..n], from, s);
            if got.any() {
                if self.last_data.is_none() {
                    tracing::info!("{}: receiving from {}", self.name, from.ip());
                }
                self.last_data = Some(now);
            }
            touched |= got;
        }
        touched
    }

    fn live(&self, now: f64) -> bool {
        self.last_data.is_some_and(|t| now - t <= QUIET_S)
    }
}

/// A one-line setup note while nothing arrives; None once data flows.
fn waiting(rx: &Rx, now_live: bool, setup: impl FnOnce(&str) -> String) -> Option<String> {
    if now_live {
        return None;
    }
    let ip = local_ip().map_or("this PC's IP address".to_string(), |ip| ip.to_string());
    Some(setup(&ip)).map(|s| {
        if rx.last_data.is_some() {
            format!("Lost the signal. {s}")
        } else {
            s
        }
    })
}

// ── iFacialMocap ────────────────────────────────────────────────────────

pub struct IFacialMocapIo {
    rx: Rx,
    /// Where the handshake goes on the phone.
    phone_port: u16,
    /// The phone we answered, and when it last sent.
    remote: Option<(IpAddr, f64)>,
    now: f64,
}

impl IFacialMocapIo {
    /// Binds 0.0.0.0:`port` (49983 = [`ifacialmocap::PORT`]).
    pub fn new(port: u16) -> IFacialMocapIo {
        IFacialMocapIo {
            rx: Rx::bind(
                "iFacialMocap",
                Ipv4Addr::UNSPECIFIED,
                port,
                "is VRCFaceTracking or another iFacialMocap receiver running?",
            ),
            phone_port: ifacialmocap::PORT,
            remote: None,
            now: 0.0,
        }
    }

    pub fn port(&self) -> Option<u16> {
        self.rx.port()
    }

    /// Reads everything waiting. Never blocks. The first packet of a phone
    /// (or one after it had gone quiet) is answered with the handshake so
    /// the app switches to the v2 text and keeps streaming.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        let (remote, phone_port) = (&mut self.remote, self.phone_port);
        self.rx.drain(now, |d, from, sock| {
            let got = ifacialmocap::apply(t, d);
            if got.any() {
                let fresh = match *remote {
                    Some((ip, last)) => ip != from.ip() || now - last > QUIET_S,
                    None => true,
                };
                if fresh {
                    let _ = sock.send_to(
                        ifacialmocap::handshake().as_bytes(),
                        SocketAddr::new(from.ip(), phone_port),
                    );
                }
                *remote = Some((from.ip(), now));
            }
            got
        })
    }

    pub fn problem(&self) -> Option<String> {
        self.rx.bind_problem.clone()
    }

    pub fn hint(&self) -> Option<String> {
        let port = self.port()?;
        waiting(&self.rx, self.rx.live(self.now), |ip| {
            format!(
                "In iFacialMocap (same Wi-Fi as this PC): Settings › Destination IP address › {ip}, then open the tracking screen (UDP {port})."
            )
        })
    }
}

// ── Live Link Face ──────────────────────────────────────────────────────

pub struct LiveLinkIo {
    rx: Rx,
    now: f64,
}

impl LiveLinkIo {
    /// Binds 0.0.0.0:`port` (11111 = [`livelink::PORT`]).
    pub fn new(port: u16) -> LiveLinkIo {
        LiveLinkIo {
            rx: Rx::bind(
                "Live Link Face",
                Ipv4Addr::UNSPECIFIED,
                port,
                "is Unreal Engine or VRCFaceTracking running?",
            ),
            now: 0.0,
        }
    }

    pub fn port(&self) -> Option<u16> {
        self.rx.port()
    }

    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        self.rx.drain(now, |d, _, _| livelink::apply(t, d))
    }

    pub fn problem(&self) -> Option<String> {
        self.rx.bind_problem.clone()
    }

    pub fn hint(&self) -> Option<String> {
        let port = self.port()?;
        waiting(&self.rx, self.rx.live(self.now), |ip| {
            format!(
                "In Live Link Face (same Wi-Fi as this PC): Settings › Live Link › Targets › add {ip}:{port}; Capture Mode: ARKit; tap LIVE."
            )
        })
    }
}

// ── MeowFace ────────────────────────────────────────────────────────────

pub struct MeowFaceIo {
    rx: Rx,
    now: f64,
}

impl MeowFaceIo {
    /// Binds 0.0.0.0:`port` (12345 = [`meowface::PORT`]).
    pub fn new(port: u16) -> MeowFaceIo {
        MeowFaceIo {
            rx: Rx::bind(
                "MeowFace",
                Ipv4Addr::UNSPECIFIED,
                port,
                "is VRCFaceTracking running?",
            ),
            now: 0.0,
        }
    }

    pub fn port(&self) -> Option<u16> {
        self.rx.port()
    }

    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        self.rx.drain(now, |d, _, _| meowface::apply(t, d))
    }

    pub fn problem(&self) -> Option<String> {
        self.rx.bind_problem.clone()
    }

    pub fn hint(&self) -> Option<String> {
        let port = self.port()?;
        waiting(&self.rx, self.rx.live(self.now), |ip| {
            format!("In MeowFace: tap the top-left text and enter {ip} (port {port}).")
        })
    }
}

// ── VMC (webcam) ────────────────────────────────────────────────────────

pub struct VmcIo {
    rx: Rx,
    state: vmc::Vmc,
    now: f64,
}

impl VmcIo {
    /// Binds 127.0.0.1:`port` (39539 = [`vmc::PORT`]).
    pub fn new(port: u16) -> VmcIo {
        VmcIo {
            rx: Rx::bind(
                "Webcam (VMC)",
                Ipv4Addr::LOCALHOST,
                port,
                "is VRCFaceTracking or another VMC receiver running?",
            ),
            state: vmc::Vmc::default(),
            now: 0.0,
        }
    }

    pub fn port(&self) -> Option<u16> {
        self.rx.port()
    }

    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        let state = &mut self.state;
        self.rx.drain(now, |d, _, _| {
            let mut touched = Touched::default();
            for m in rsf_osc::decode(d) {
                touched |= state.apply(t, &m);
            }
            touched
        })
    }

    pub fn problem(&self) -> Option<String> {
        self.rx.bind_problem.clone()
    }

    pub fn hint(&self) -> Option<String> {
        let port = self.port()?;
        waiting(&self.rx, self.rx.live(self.now), |_| {
            format!(
                "Send VMC from your webcam tracker (e.g. VSeeFace: Settings › General › OSC/VMC sender, 127.0.0.1 port {port}, with perfect sync blendshapes)."
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_core::arkit::idx;
    use rsf_core::tracking::shape;
    use rsf_osc::{Arg, Message};
    use std::time::Duration;

    fn tx() -> UdpSocket {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
    }

    fn to(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    /// Polls until something arrives (or gives up).
    fn wait(mut poll: impl FnMut() -> Touched) -> Touched {
        let mut got = Touched::default();
        for _ in 0..200 {
            got |= poll();
            if got.any() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    #[test]
    fn ifacialmocap_text_over_loopback_and_the_handshake() {
        let mut io = IFacialMocapIo::new(0);
        assert_eq!(io.problem(), None);
        // A fake phone: receives the handshake on its "49983".
        let phone = tx();
        phone
            .set_read_timeout(Some(Duration::from_millis(1000)))
            .unwrap();
        io.phone_port = phone.local_addr().unwrap().port();
        let mut t = Tracking::default();
        assert!(io.hint().is_some(), "waiting: says how to connect");
        phone
            .send_to(
                b"jawOpen-50|eyeBlink_L-100|=head#0,0,0,0,0,0|rightEye#0,15,0|leftEye#0,0,0",
                to(io.port().unwrap()),
            )
            .unwrap();
        let got = wait(|| io.poll(&mut t, 1.0));
        assert!(got.eyes && got.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.5);
        assert_eq!(t.right.openness, 0.0, "mirrored: _L is the user's right");
        assert_eq!(t.right.gaze[0], 0.5);
        let mut b = [0u8; 256];
        let (n, _) = phone.recv_from(&mut b).expect("handshake sent back");
        assert_eq!(&b[..n], ifacialmocap::handshake().as_bytes());
        assert_eq!(io.hint(), None, "live: nothing to say");
        // The same phone again: no second handshake.
        phone
            .send_to(b"jawOpen-10", to(io.port().unwrap()))
            .unwrap();
        wait(|| io.poll(&mut t, 1.5));
        phone
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        assert!(phone.recv_from(&mut b).is_err());
        // Garbage doesn't count as data.
        let mut quiet = IFacialMocapIo::new(0);
        phone.send_to(b"hello", to(quiet.port().unwrap())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!quiet.poll(&mut t, 2.0).any());
        assert!(quiet.hint().is_some());
    }

    #[test]
    fn live_link_packets_over_loopback() {
        let mut io = LiveLinkIo::new(0);
        assert_eq!(io.problem(), None);
        let mut v = vec![0.0f32; livelink::VALUES];
        v[idx::JAW_OPEN] = 0.75;
        v[livelink::rot::LEFT_EYE_YAW] = 0.2;
        tx().send_to(
            &livelink::build("DEVICE", "iPhone", &v),
            to(io.port().unwrap()),
        )
        .unwrap();
        let mut t = Tracking::default();
        let got = wait(|| io.poll(&mut t, 1.0));
        assert!(got.eyes && got.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.75);
        assert_eq!(t.left.gaze[0], 0.2);
        assert_eq!(io.hint(), None);
        assert!(io.hint().is_none());
    }

    #[test]
    fn meowface_json_over_loopback() {
        let mut io = MeowFaceIo::new(0);
        assert_eq!(io.problem(), None);
        tx().send_to(
            br#"{"FaceFound":true,"EyeLeft":{"x":0,"y":10,"z":0},"EyeRight":{"x":0,"y":10,"z":0},"BlendShapes":[{"k":"jawOpen","v":0.4}]}"#,
            to(io.port().unwrap()),
        )
        .unwrap();
        let mut t = Tracking::default();
        let got = wait(|| io.poll(&mut t, 1.0));
        assert!(got.eyes && got.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.4);
        assert!((t.left.gaze[0] - 10.0 * 0.0174533).abs() < 1e-6);
    }

    #[test]
    fn vmc_osc_over_loopback() {
        let mut io = VmcIo::new(0);
        assert_eq!(io.problem(), None);
        let msgs = [
            Message::new(
                "/VMC/Ext/Blend/Val",
                vec![Arg::Str("jawOpen".into()), Arg::Float(0.3)],
            ),
            Message::new("/VMC/Ext/Blend/Apply", vec![]),
        ];
        // As a bundle, and (a second frame) as plain messages.
        let s = tx();
        s.send_to(&rsf_osc::encode_bundle(&msgs), to(io.port().unwrap()))
            .unwrap();
        let mut t = Tracking::default();
        let got = wait(|| io.poll(&mut t, 1.0));
        assert!(got.face);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.3);
        let m = Message::new(
            "/VMC/Ext/Blend/Val",
            vec![Arg::Str("jawOpen".into()), Arg::Float(0.9)],
        );
        s.send_to(&rsf_osc::encode_message(&m), to(io.port().unwrap()))
            .unwrap();
        s.send_to(&rsf_osc::encode_message(&msgs[1]), to(io.port().unwrap()))
            .unwrap();
        wait(|| io.poll(&mut t, 1.2));
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.9);
    }

    #[test]
    fn a_taken_port_is_reported() {
        let first = MeowFaceIo::new(0);
        let port = first.port().unwrap();
        let second = MeowFaceIo::new(port);
        let p = second.problem().expect("port in use");
        assert!(
            p.contains(&port.to_string()) && p.starts_with("MeowFace"),
            "{p}"
        );
        assert_eq!(second.hint(), None, "no port: nothing to explain");
    }

    #[test]
    fn quiet_sources_go_back_to_waiting() {
        let mut io = MeowFaceIo::new(0);
        tx().send_to(
            br#"{"BlendShapes":[{"k":"jawOpen","v":0.4}]}"#,
            to(io.port().unwrap()),
        )
        .unwrap();
        let mut t = Tracking::default();
        wait(|| io.poll(&mut t, 1.0));
        assert_eq!(io.hint(), None);
        io.poll(&mut t, 10.0);
        let h = io.hint().unwrap();
        assert!(h.starts_with("Lost the signal."), "{h}");
    }
}
