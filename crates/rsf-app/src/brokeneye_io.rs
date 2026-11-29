//! BrokenEye (Pimax Crystal and other Tobii headsets): a TCP client for
//! its RAW API on 127.0.0.1:5555. Connecting happens on a short-lived
//! helper thread (a refused connect on Windows takes about a second), so
//! `poll` never blocks; it retries every few seconds.
#![allow(dead_code)] // wired into engine.rs by the integrator

use rsf_core::brokeneye::{self, Filtered, Framer};
use rsf_core::tracking::{Touched, Tracking};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

/// Between connection attempts.
const RETRY_S: f64 = 3.0;
/// Connected but silent this long: drop it and reconnect (BrokenEye
/// streams continuously while it has a tracker).
const SILENT_S: f64 = 5.0;

pub struct BrokenEyeIo {
    addr: SocketAddr,
    stream: Option<TcpStream>,
    connecting: Option<mpsc::Receiver<std::io::Result<TcpStream>>>,
    retry_at: f64,
    /// Failed attempts since the last good connection.
    failures: u32,
    last_data: f64,
    framer: Framer,
    filter: Filtered,
    buf: Vec<u8>,
}

impl BrokenEyeIo {
    /// A client for BrokenEye on 127.0.0.1:`port` (5555 =
    /// [`brokeneye::PORT`]). Doesn't connect until the first `poll`.
    pub fn new(port: u16) -> BrokenEyeIo {
        BrokenEyeIo {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            stream: None,
            connecting: None,
            retry_at: 0.0,
            failures: 0,
            last_data: 0.0,
            framer: Framer::default(),
            filter: Filtered::default(),
            buf: vec![0u8; 16384],
        }
    }

    /// Reads everything waiting and applies whole frames. Never blocks.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.connect_step(now);
        let mut touched = Touched::default();
        let Some(s) = self.stream.as_mut() else {
            return touched;
        };
        let mut lost = false;
        loop {
            match s.read(&mut self.buf) {
                Ok(0) => {
                    lost = true;
                    break;
                }
                Ok(n) => self.framer.push(&self.buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    lost = true;
                    break;
                }
            }
        }
        loop {
            match self.framer.next_frame() {
                Ok(Some(json)) => {
                    self.last_data = now;
                    match brokeneye::parse(&json) {
                        Some(f) => touched |= self.filter.apply(t, &f),
                        None => tracing::debug!("BrokenEye: unreadable frame"),
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("BrokenEye: bad stream ({e:?}), reconnecting");
                    lost = true;
                    break;
                }
            }
        }
        if !lost && now - self.last_data > SILENT_S {
            tracing::info!("BrokenEye went silent, reconnecting");
            lost = true;
        }
        if lost {
            tracing::info!("BrokenEye disconnected");
            self.drop_stream(now);
        }
        touched
    }

    fn drop_stream(&mut self, now: f64) {
        self.stream = None;
        self.framer.clear();
        self.retry_at = now + RETRY_S;
    }

    fn connect_step(&mut self, now: f64) {
        if self.stream.is_some() {
            return;
        }
        if let Some(rx) = &self.connecting {
            match rx.try_recv() {
                Ok(Ok(s)) => {
                    tracing::info!("BrokenEye connected on {}", self.addr);
                    self.stream = Some(s);
                    self.connecting = None;
                    self.failures = 0;
                    self.last_data = now;
                    self.filter = Filtered::default();
                }
                Ok(Err(e)) => {
                    if self.failures == 0 {
                        tracing::info!("BrokenEye not reachable on {}: {e}", self.addr);
                    }
                    self.failures = self.failures.saturating_add(1);
                    self.connecting = None;
                    self.retry_at = now + RETRY_S;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.connecting = None;
                    self.retry_at = now + RETRY_S;
                }
            }
            return;
        }
        if now < self.retry_at {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let addr = self.addr;
        let spawned = std::thread::Builder::new()
            .name("brokeneye-connect".into())
            .spawn(move || {
                let _ = tx.send(connect(addr));
            });
        match spawned {
            Ok(_) => self.connecting = Some(rx),
            Err(_) => self.retry_at = now + RETRY_S,
        }
    }

    pub fn connected(&self) -> bool {
        self.stream.is_some()
    }

    /// Shown once an attempt has failed and nothing is connected.
    pub fn problem(&self) -> Option<String> {
        (self.stream.is_none() && self.failures > 0).then(|| {
            format!(
                "BrokenEye isn't running (nothing on {}): start BrokenEye after Pimax Play",
                self.addr
            )
        })
    }
}

/// Connect, ask for eye data, and make the stream non-blocking.
fn connect(addr: SocketAddr) -> std::io::Result<TcpStream> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    let _ = s.set_nodelay(true);
    s.set_write_timeout(Some(Duration::from_secs(2)))?;
    s.write_all(&[brokeneye::REQUEST_EYES])?;
    s.set_nonblocking(true)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Instant;

    fn frame(json: &str) -> Vec<u8> {
        let mut b = vec![0u8];
        b.extend_from_slice(&(json.len() as u32).to_le_bytes());
        b.extend_from_slice(json.as_bytes());
        b
    }

    /// Polls until `done` or 5 s pass; returns what was touched.
    fn pump(
        io: &mut BrokenEyeIo,
        t: &mut Tracking,
        t0: Instant,
        done: impl Fn(&BrokenEyeIo, Touched) -> bool,
    ) -> Touched {
        let mut got = Touched::default();
        while t0.elapsed() < Duration::from_secs(5) {
            got |= io.poll(t, t0.elapsed().as_secs_f64());
            if done(io, got) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    #[test]
    fn a_fake_server_streams_eye_frames() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let fake = std::thread::spawn(move || {
            let (mut c, _) = server.accept().unwrap();
            let mut req = [0u8; 1];
            c.read_exact(&mut req).unwrap();
            assert_eq!(req[0], 0, "asks for eye data");
            let json = r#"{"left":{"gaze_direction_is_valid":true,"gaze_direction":[0.25,0.1,0.96],
                "openness_is_valid":true,"openness":1,"wide":0.5},
                "right":{"openness_is_valid":true,"openness":1}}"#;
            // Split across writes to exercise reassembly.
            let f = frame(json);
            c.write_all(&f[..3]).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            c.write_all(&f[3..]).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        });
        let mut io = BrokenEyeIo::new(port);
        let mut t = Tracking::default();
        let got = pump(&mut io, &mut t, Instant::now(), |_, g| g.eyes);
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: true
            }
        );
        assert_eq!(t.left.gaze, [-0.25, 0.1]);
        assert_eq!(t.shapes[rsf_core::tracking::shape::BROW_OUTER_UP_LEFT], 0.5);
        assert!(io.connected());
        assert_eq!(io.problem(), None);
        fake.join().unwrap();
        // Server gone: noticed, and reported after a failed retry.
        let t0 = Instant::now();
        pump(&mut io, &mut t, t0, |io, _| !io.connected());
        assert!(!io.connected());
    }

    #[test]
    fn nothing_listening_is_reported_without_blocking() {
        // A port that was free a moment ago.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut io = BrokenEyeIo::new(port);
        let mut t = Tracking::default();
        let t0 = Instant::now();
        let first = Instant::now();
        io.poll(&mut t, 0.0);
        assert!(
            first.elapsed() < Duration::from_millis(100),
            "poll never blocks"
        );
        pump(&mut io, &mut t, t0, |io, _| io.problem().is_some());
        assert!(io.problem().unwrap().contains("BrokenEye"));
        assert_eq!(t, Tracking::default());
    }
}
