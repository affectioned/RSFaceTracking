//! EyeTrackVR: its OSC output on UDP 8889 (what its VRCFaceTracking module
//! listens on), with its gaze shared memory `Local\EyeTrackVR.Gaze.v1` as a
//! fallback while no OSC arrives. The mapping is opened read-only and never
//! created by us.
#![allow(dead_code)] // wired into engine.rs by the integrator

use rsf_core::etvr;
use rsf_core::tracking::{Touched, Tracking};
use std::net::{Ipv4Addr, UdpSocket};

/// OSC quiet this long: the shared memory may drive the eyes.
const OSC_QUIET_S: f64 = 0.5;
/// Shared memory sample count unchanged this long: EyeTrackVR stalled.
const SHM_STALE_S: f64 = 0.5;

pub struct EtvrIo {
    port: u16,
    sock: Option<UdpSocket>,
    bind_problem: Option<String>,
    last_osc: Option<f64>,
    shm: Shm,
    buf: Vec<u8>,
}

impl EtvrIo {
    /// Binds 0.0.0.0:`port` (8889 = [`etvr::PORT`], the module's default).
    pub fn new(port: u16) -> EtvrIo {
        let (sock, bind_problem) = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)) {
            Ok(s) => {
                let _ = s.set_nonblocking(true);
                (Some(s), None)
            }
            Err(e) => {
                tracing::warn!("EyeTrackVR: binding UDP {port}: {e}");
                (
                    None,
                    Some(format!(
                        "EyeTrackVR: port {port} is taken (is VRCFaceTracking still running?)"
                    )),
                )
            }
        };
        EtvrIo {
            port,
            sock,
            bind_problem,
            last_osc: None,
            shm: Shm::default(),
            buf: vec![0u8; 65536],
        }
    }

    /// Reads everything waiting. Never blocks.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        let mut touched = Touched::default();
        if let Some(s) = &self.sock {
            while let Ok((n, _)) = s.recv_from(&mut self.buf) {
                for m in rsf_osc::decode(&self.buf[..n]) {
                    touched |= etvr::apply(t, &m);
                }
            }
        }
        if touched.any() {
            self.last_osc = Some(now);
        }
        let osc_quiet = self.last_osc.is_none_or(|at| now - at > OSC_QUIET_S);
        if osc_quiet {
            if let Some(s) = self.shm.read(now) {
                touched |= etvr::apply_shm(t, &s);
            }
        }
        touched
    }

    /// The UDP port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn problem(&self) -> Option<String> {
        self.bind_problem.clone()
    }
}

/// The shared memory, reopened every 2 s while it's missing.
#[derive(Default)]
struct Shm {
    #[cfg(windows)]
    view: Option<imp::View>,
    retry_at: f64,
    last_count: Option<u32>,
    changed_at: f64,
}

impl Shm {
    fn read(&mut self, now: f64) -> Option<etvr::ShmSample> {
        #[cfg(windows)]
        {
            if self.view.is_none() {
                if now < self.retry_at {
                    return None;
                }
                self.retry_at = now + 2.0;
                self.view = imp::View::open();
                if self.view.is_some() {
                    tracing::info!("EyeTrackVR gaze shared memory found");
                    self.last_count = None;
                }
            }
            let v = self.view.as_ref()?;
            // Seqlock: a few tries for a copy that isn't mid-update.
            let s = (0..3).find_map(|_| {
                let a = v.copy();
                let b = v.copy();
                (a == b).then(|| etvr::parse_shm(&a)).flatten()
            })?;
            if self.last_count != Some(s.sample_count) {
                self.last_count = Some(s.sample_count);
                self.changed_at = now;
            }
            if now - self.changed_at > SHM_STALE_S {
                // Kept open: EyeTrackVR may resume. The block just isn't used.
                return None;
            }
            Some(s)
        }
        #[cfg(not(windows))]
        {
            let _ = (now, self.retry_at, self.last_count, self.changed_at);
            None
        }
    }
}

#[cfg(windows)]
mod imp {
    use rsf_core::etvr::SHM_LEN;
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
        MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
    };

    pub struct View {
        handle: HANDLE,
        addr: MEMORY_MAPPED_VIEW_ADDRESS,
    }

    impl View {
        pub fn open() -> Option<View> {
            // SAFETY: read-only view of an existing named section, unmapped
            // and closed in Drop. Only SHM_LEN bytes are ever read, checked
            // against the region size VirtualQuery reports.
            unsafe {
                let handle =
                    OpenFileMappingW(FILE_MAP_READ.0, false, w!("Local\\EyeTrackVR.Gaze.v1"))
                        .ok()?;
                let addr = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
                if addr.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return None;
                }
                let mut info = MEMORY_BASIC_INFORMATION::default();
                let got = VirtualQuery(
                    Some(addr.Value),
                    &mut info,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if got == 0 || info.RegionSize < SHM_LEN {
                    let _ = UnmapViewOfFile(addr);
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(View { handle, addr })
            }
        }

        pub fn copy(&self) -> Vec<u8> {
            let mut out = vec![0u8; SHM_LEN];
            // SAFETY: SHM_LEN is within the mapped region (checked in open).
            // Volatile reads: the writer changes the block underneath us.
            unsafe {
                let src = self.addr.Value as *const u8;
                for (i, o) in out.iter_mut().enumerate() {
                    *o = std::ptr::read_volatile(src.add(i));
                }
            }
            out
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            // SAFETY: both came from `open`.
            unsafe {
                let _ = UnmapViewOfFile(self.addr);
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_osc::{encode_bundle, Arg, Message};

    #[test]
    fn osc_over_loopback_is_applied() {
        let mut io = EtvrIo::new(0);
        let to = io.sock.as_ref().unwrap().local_addr().unwrap();
        let tx = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let packet = encode_bundle(&[
            Message::new("/avatar/parameters/v2/EyeLeftX", vec![Arg::Float(0.5)]),
            Message::new("/avatar/parameters/v2/EyeLidLeft", vec![Arg::Float(0.75)]),
            Message::new(
                "/avatar/parameters/v2/BrowExpressionRight",
                vec![Arg::Float(1.0)],
            ),
        ]);
        tx.send_to(&packet, (Ipv4Addr::LOCALHOST, to.port()))
            .unwrap();
        let mut t = Tracking::default();
        t.left.openness = 0.0;
        let mut got = Touched::default();
        for _ in 0..100 {
            got |= io.poll(&mut t, 1.0);
            if got.eyes && got.face {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: true
            }
        );
        assert_eq!(t.left.gaze[0], 0.5);
        assert_eq!(t.left.openness, 1.0);
        assert_eq!(io.problem(), None);
    }

    #[test]
    fn a_taken_port_is_reported() {
        let held = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let io = EtvrIo::new(port);
        assert!(io.problem().unwrap().contains(&port.to_string()));
    }
}
