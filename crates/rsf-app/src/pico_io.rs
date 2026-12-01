//! PICO 4 Pro / Enterprise: listens for the PC streaming app's face-tracking
//! datagrams (UDP 29765, and the legacy 29763) and checks, read-only, whether
//! PICO Connect is set up to send them.
#![allow(dead_code)] // wired into engine.rs by the integrator

use rsf_core::pico::{self, ConnectSetup, Format};
use rsf_core::tracking::{Touched, Tracking};
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;

/// No datagram for this long: the streaming app isn't sending.
const QUIET_S: f64 = 2.0;
/// How often PICO Connect's settings are looked at again.
const SETTINGS_EVERY_S: f64 = 10.0;

pub struct PicoIo {
    sockets: Vec<(Format, UdpSocket)>,
    bind_problems: Vec<String>,
    /// The first format seen; the other port is ignored from then on.
    locked: Option<Format>,
    last_data: Option<f64>,
    setup: Option<(String, ConnectSetup)>,
    next_settings: f64,
    buf: Vec<u8>,
}

impl PicoIo {
    /// Binds 127.0.0.1:29765 and :29763 (the sender is on this PC).
    pub fn new() -> PicoIo {
        let mut sockets = Vec::new();
        let mut bind_problems = Vec::new();
        for format in [Format::Header16, Format::BodyOnly] {
            let port = format.port();
            match UdpSocket::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(s) => {
                    let _ = s.set_nonblocking(true);
                    sockets.push((format, s));
                }
                Err(e) => {
                    tracing::warn!("PICO: binding UDP {port}: {e}");
                    bind_problems.push(format!(
                        "PICO: port {port} is taken (is VRCFaceTracking or another PICO module running?)"
                    ));
                }
            }
        }
        PicoIo {
            sockets,
            bind_problems,
            locked: None,
            last_data: None,
            setup: None,
            next_settings: 0.0,
            buf: vec![0u8; 2048],
        }
    }

    /// Reads everything waiting. Never blocks.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        let mut touched = Touched::default();
        for (format, s) in &self.sockets {
            while let Ok((n, _)) = s.recv_from(&mut self.buf) {
                if self.locked.is_some_and(|f| f != *format) {
                    continue;
                }
                let got = pico::apply(t, *format, &self.buf[..n]);
                if got.any() {
                    if self.locked.is_none() {
                        tracing::info!("PICO face tracking on UDP {}", format.port());
                        self.locked = Some(*format);
                    }
                    self.last_data = Some(now);
                }
                touched |= got;
            }
        }
        if now >= self.next_settings {
            self.next_settings = now + SETTINGS_EVERY_S;
            self.setup = read_setup();
        }
        touched
    }

    /// Whether data is arriving right now.
    pub fn live(&self, now: f64) -> bool {
        self.last_data.is_some_and(|t| now - t <= QUIET_S)
    }

    /// Something the user should fix: a port is taken, or (while nothing
    /// arrives) PICO Connect isn't set to send face tracking.
    pub fn problem(&self) -> Option<String> {
        if !self.bind_problems.is_empty() {
            return Some(self.bind_problems.join("; "));
        }
        if self.last_data.is_some() && self.locked.is_some() {
            // Data has come: the setup is evidently fine (live() says
            // whether it's still coming).
            return None;
        }
        match &self.setup {
            Some((app, ConnectSetup::NotSet(v))) => Some(format!(
                "{app} isn't sending face tracking (faceTrackingTransferProtocol is {}). {}",
                v.map_or("not set".to_string(), |v| v.to_string()),
                pico::CONNECT_SETUP_HINT
            )),
            Some((app, ConnectSetup::Unreadable)) => Some(format!(
                "{app}'s settings.json couldn't be read. {}",
                pico::CONNECT_SETUP_HINT
            )),
            _ => None,
        }
    }
}

/// PICO Connect's (or Business Streaming 2.x's) settings file, if present,
/// and what it says. Read only.
fn read_setup() -> Option<(String, ConnectSetup)> {
    // PICO Connect and Business Streaming only exist on Windows.
    if !cfg!(windows) {
        return None;
    }
    let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
    for app in ["PICO Connect", "Business Streaming"] {
        let path = appdata.join(app).join("settings.json");
        if let Ok(text) = std::fs::read_to_string(&path) {
            return Some((app.to_string(), pico::connect_setup(&text)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagrams_over_loopback_are_applied() {
        // The real ports may be in use on a dev machine: only test when free.
        let mut io = PicoIo::new();
        let Some((_, s)) = io.sockets.iter().find(|(f, _)| *f == Format::Header16) else {
            return;
        };
        let to = s.local_addr().unwrap();
        let mut d = vec![0x00, 0x33, 2, 1, 0, 1, 1, 0];
        d.extend_from_slice(&[0; 8]);
        let mut body = vec![0u8; pico::BODY_LEN];
        let at = 8 + 4 * pico::blend::JAW_OPEN;
        body[at..at + 4].copy_from_slice(&0.5f32.to_le_bytes());
        d.extend(body);
        let tx = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        tx.send_to(&d, to).unwrap();
        let mut t = Tracking::default();
        let mut got = Touched::default();
        for _ in 0..100 {
            got |= io.poll(&mut t, 1.0);
            if got.face {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(got.face);
        assert_eq!(t.shapes[rsf_core::tracking::shape::JAW_OPEN], 0.5);
        assert!(io.live(1.5));
        assert!(!io.live(4.0));
        if io.bind_problems.is_empty() {
            assert_eq!(io.problem(), None, "data came: nothing to fix");
        }
    }
}
