//! Meta Quest Pro sources: Virtual Desktop (shared memory), ALVR (UDP)
//! and Steam Link (OSC over UDP). The parsing lives in
//! `rsf_core::quest`; this owns the handles and sockets. Every `poll` is
//! non-blocking and meant for the bridge's 100 Hz tick.

// Wired into engine.rs by the integrator.
#![allow(dead_code)]

use rsf_core::quest::{alvr, steamlink, vd};
use rsf_core::tracking::{Touched, Tracking};
use std::net::{Ipv4Addr, UdpSocket};

/// No new data for this long: the source has stopped (for the hints).
const QUIET_S: f64 = 3.0;
/// A closed shared memory / unbound socket is retried this often.
const RETRY_S: f64 = 2.0;
/// Virtual Desktop's block unchanged and unsignalled for this long: let
/// go of it (the streamer may have quit) and look again every 2 s.
const VD_STALE_S: f64 = 1.0;

pub use alvr::PORT as ALVR_PORT;
pub use steamlink::PORT as STEAMLINK_PORT;

// ── Virtual Desktop ────────────────────────────────────────────────────

/// Virtual Desktop Streamer's `VirtualDesktop.BodyState`, opened
/// read-only and never created by us. Reads a consistent copy whenever
/// the block changes or its event is signalled.
pub struct VirtualDesktop {
    map_name: String,
    event_name: String,
    #[cfg(windows)]
    view: Option<imp::View>,
    last: Vec<u8>,
    changed_at: f64,
    retry_at: f64,
    /// When the block was last open (so "found but idle" survives the
    /// close / reopen cycle).
    seen_at: Option<f64>,
    /// When data that was actually valid last arrived.
    live_at: Option<f64>,
    now: f64,
    error: Option<String>,
}

impl Default for VirtualDesktop {
    fn default() -> VirtualDesktop {
        VirtualDesktop::new()
    }
}

impl VirtualDesktop {
    pub fn new() -> VirtualDesktop {
        VirtualDesktop::with_names(vd::MAP_NAME, vd::EVENT_NAME)
    }

    /// Other names (tests use their own mapping).
    fn with_names(map: &str, event: &str) -> VirtualDesktop {
        VirtualDesktop {
            map_name: map.into(),
            event_name: event.into(),
            #[cfg(windows)]
            view: None,
            last: Vec::new(),
            changed_at: 0.0,
            retry_at: 0.0,
            seen_at: None,
            live_at: None,
            now: 0.0,
            error: None,
        }
    }

    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        #[cfg(windows)]
        {
            if self.view.is_none() {
                if now < self.retry_at {
                    return Touched::default();
                }
                self.retry_at = now + RETRY_S;
                match imp::View::open(&self.map_name, &self.event_name) {
                    Ok(v) => {
                        if self.seen_at.is_none() {
                            tracing::info!("Virtual Desktop found");
                        }
                        self.view = Some(v);
                        self.error = None;
                        self.changed_at = now;
                        self.last.clear();
                    }
                    Err(e) => {
                        self.error = e;
                        return Touched::default();
                    }
                }
            }
            let v = self.view.as_ref().expect("opened above");
            self.seen_at = Some(now);
            let signalled = v.signalled();
            // No lock: take the block when two copies agree.
            let Some(snap) = (0..3).find_map(|_| {
                let a = v.copy();
                (a == v.copy()).then_some(a)
            }) else {
                return Touched::default();
            };
            if !signalled && snap == self.last {
                if now - self.changed_at > VD_STALE_S {
                    // The streamer stopped writing: let the name go.
                    self.view = None;
                    self.retry_at = now + RETRY_S;
                }
                return Touched::default();
            }
            self.changed_at = now;
            let touched = rsf_core::quest::vd::apply(t, &snap);
            if touched.any() {
                if quiet(self.live_at, now) {
                    tracing::info!("Virtual Desktop tracking active");
                }
                self.live_at = Some(now);
            }
            self.last = snap;
            touched
        }
        #[cfg(not(windows))]
        {
            let _ = t;
            Touched::default()
        }
    }

    /// Something the user must fix.
    pub fn problem(&self) -> Option<String> {
        self.error
            .as_ref()
            .map(|e| format!("Virtual Desktop: can't read its tracking data ({e})"))
    }

    /// What to do next while no data arrives.
    pub fn hint(&self) -> Option<String> {
        let now = self.now;
        if self.live_at.is_some_and(|t| now - t <= QUIET_S) {
            return None;
        }
        Some(
            if self.seen_at.is_some_and(|t| now - t <= QUIET_S + RETRY_S) {
                "Virtual Desktop is running but sends no tracking: turn on \
             \"Forward tracking data to PC\" in its Streaming tab, and start \
             SteamVR or a VR game"
                    .into()
            } else {
                "Start Virtual Desktop Streamer (1.30 or later) and connect the headset".into()
            },
        )
    }
}

/// Not heard from within [`QUIET_S`] (or never).
fn quiet(at: Option<f64>, now: f64) -> bool {
    !at.is_some_and(|t| now - t <= QUIET_S)
}

#[cfg(windows)]
mod imp {
    use rsf_core::quest::vd::LEN;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
        MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
    };
    use windows::Win32::System::Threading::{
        OpenEventW, WaitForSingleObject, SYNCHRONIZATION_SYNCHRONIZE,
    };

    pub struct View {
        map: HANDLE,
        addr: MEMORY_MAPPED_VIEW_ADDRESS,
        /// Optional: without it, changes in the block still count.
        event: Option<HANDLE>,
    }

    impl View {
        /// `Err(None)`: not there (streamer not running). `Err(Some(..))`:
        /// there but unusable.
        pub fn open(map: &str, event: &str) -> Result<View, Option<String>> {
            // SAFETY: read-only mapping of an existing named section (never
            // created here); unmapped / closed in Drop or on failure. Reads
            // stay within LEN, checked against the region VirtualQuery
            // reports.
            unsafe {
                let handle = match OpenFileMappingW(FILE_MAP_READ.0, false, &HSTRING::from(map)) {
                    Ok(h) => h,
                    Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Err(None),
                    Err(e) => return Err(Some(e.message().to_string())),
                };
                let addr = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
                if addr.Value.is_null() {
                    let e = windows::core::Error::from_win32();
                    let _ = CloseHandle(handle);
                    return Err(Some(e.message().to_string()));
                }
                let mut info = MEMORY_BASIC_INFORMATION::default();
                let got = VirtualQuery(
                    Some(addr.Value),
                    &mut info,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if got == 0 || info.RegionSize < LEN {
                    let _ = UnmapViewOfFile(addr);
                    let _ = CloseHandle(handle);
                    return Err(Some(format!(
                        "block is {} bytes, expected {LEN}",
                        info.RegionSize
                    )));
                }
                let event =
                    OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(event)).ok();
                Ok(View {
                    map: handle,
                    addr,
                    event,
                })
            }
        }

        /// Was the event signalled since the last look? (Doesn't wait.)
        pub fn signalled(&self) -> bool {
            // SAFETY: a handle we own.
            self.event
                .is_some_and(|e| unsafe { WaitForSingleObject(e, 0) } == WAIT_OBJECT_0)
        }

        pub fn copy(&self) -> Vec<u8> {
            let mut out = vec![0u8; LEN];
            // SAFETY: LEN is within the mapped region (checked in open).
            unsafe {
                std::ptr::copy_nonoverlapping(self.addr.Value as *const u8, out.as_mut_ptr(), LEN)
            };
            out
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            // SAFETY: all came from `open`.
            unsafe {
                let _ = UnmapViewOfFile(self.addr);
                let _ = CloseHandle(self.map);
                if let Some(e) = self.event {
                    let _ = CloseHandle(e);
                }
            }
        }
    }
}

// ── UDP sources ────────────────────────────────────────────────────────

/// A loopback UDP listener that re-binds every 2 s while its port is taken.
struct Listener {
    what: &'static str,
    port: u16,
    sock: Option<UdpSocket>,
    error: Option<String>,
    retry_at: f64,
    buf: Vec<u8>,
}

impl Listener {
    fn new(what: &'static str, port: u16) -> Listener {
        let mut l = Listener {
            what,
            port,
            sock: None,
            error: None,
            retry_at: 0.0,
            buf: vec![0u8; 65536],
        };
        l.bind(0.0);
        l
    }

    fn bind(&mut self, now: f64) {
        self.retry_at = now + RETRY_S;
        match UdpSocket::bind((Ipv4Addr::LOCALHOST, self.port)) {
            Ok(s) => {
                let _ = s.set_nonblocking(true);
                if self.error.take().is_some() {
                    tracing::info!("{}: port {} is free now", self.what, self.port);
                }
                self.sock = Some(s);
            }
            Err(e) => {
                if self.error.is_none() {
                    tracing::warn!("{}: binding UDP {}: {e}", self.what, self.port);
                }
                self.error = Some(e.to_string());
            }
        }
    }

    /// Every waiting datagram, oldest first.
    fn drain(&mut self, now: f64, mut each: impl FnMut(&[u8])) {
        if self.sock.is_none() && now >= self.retry_at {
            self.bind(now);
        }
        let Some(s) = &self.sock else { return };
        while let Ok((n, _)) = s.recv_from(&mut self.buf) {
            each(&self.buf[..n]);
        }
    }

    fn local_port(&self) -> Option<u16> {
        self.sock.as_ref()?.local_addr().ok().map(|a| a.port())
    }

    fn problem(&self) -> Option<String> {
        self.error
            .as_ref()
            .map(|_| crate::porttaken::message(self.what, self.port))
    }
}

/// ALVR's "VRCFaceTracking" sink: binary datagrams on 127.0.0.1:41463.
pub struct Alvr {
    udp: Listener,
    /// Any datagram (ALVR sends empty ones without face data).
    heard_at: Option<f64>,
    live_at: Option<f64>,
    now: f64,
}

impl Default for Alvr {
    fn default() -> Alvr {
        Alvr::new()
    }
}

impl Alvr {
    /// Listens on [`ALVR_PORT`] (fixed in ALVR).
    pub fn new() -> Alvr {
        Alvr::on_port(ALVR_PORT)
    }

    pub fn on_port(port: u16) -> Alvr {
        Alvr {
            udp: Listener::new("ALVR", port),
            heard_at: None,
            live_at: None,
            now: 0.0,
        }
    }

    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        let mut out = Touched::default();
        let mut heard = false;
        self.udp.drain(now, |d| {
            heard = true;
            out |= alvr::apply(t, d);
        });
        if heard {
            self.heard_at = Some(now);
        }
        if out.any() {
            if quiet(self.live_at, now) {
                tracing::info!("ALVR face tracking active");
            }
            self.live_at = Some(now);
        }
        out
    }

    pub fn problem(&self) -> Option<String> {
        self.udp.problem()
    }

    pub fn hint(&self) -> Option<String> {
        let now = self.now;
        if self.live_at.is_some_and(|t| now - t <= QUIET_S) || self.problem().is_some() {
            return None;
        }
        Some(if self.heard_at.is_some_and(|t| now - t <= QUIET_S) {
            "ALVR is connected but sends no eye or face data: in ALVR's \
             Headset settings set Face tracking sources to \"Prefer full face \
             tracking\", and allow eye and face tracking on the headset"
                .into()
        } else {
            "In ALVR's dashboard, Headset > Face tracking: turn it on with the \
             \"VRCFaceTracking\" sink, then connect the headset"
                .into()
        })
    }

    pub fn local_port(&self) -> Option<u16> {
        self.udp.local_port()
    }
}

/// Steam Link's face / eye OSC on 127.0.0.1:`port`.
pub struct SteamLink {
    udp: Listener,
    state: steamlink::SteamLink,
    live_at: Option<f64>,
    now: f64,
}

impl Default for SteamLink {
    fn default() -> SteamLink {
        SteamLink::new(STEAMLINK_PORT)
    }
}

impl SteamLink {
    /// [`STEAMLINK_PORT`] (9015) is what LinkFT uses; the user sets the
    /// same number in Steam Link.
    pub fn new(port: u16) -> SteamLink {
        SteamLink {
            udp: Listener::new("Steam Link", port),
            state: steamlink::SteamLink::new(),
            live_at: None,
            now: 0.0,
        }
    }

    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        self.now = now;
        let mut out = Touched::default();
        let state = &mut self.state;
        self.udp.drain(now, |d| {
            out |= state.apply(t, &rsf_osc::decode(d));
        });
        if out.any() {
            if quiet(self.live_at, now) {
                tracing::info!("Steam Link tracking active");
            }
            self.live_at = Some(now);
        }
        out
    }

    pub fn problem(&self) -> Option<String> {
        self.udp.problem()
    }

    pub fn hint(&self) -> Option<String> {
        let now = self.now;
        if self.live_at.is_some_and(|t| now - t <= QUIET_S) || self.problem().is_some() {
            return None;
        }
        Some(format!(
            "In Steam Link's settings on the headset: enable OSC, share eye \
             and face tracking data, and set the OSC output port to {}",
            self.udp.port
        ))
    }

    pub fn local_port(&self) -> Option<u16> {
        self.udp.local_port()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsf_core::tracking::shape;
    use rsf_osc::{Arg, Message};
    use std::time::{Duration, Instant};

    /// Poll until data arrives (loopback is quick but not instant).
    fn poll_until(mut f: impl FnMut() -> Touched) -> Touched {
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            let got = f();
            if got.any() || Instant::now() > end {
                return got;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn sender() -> UdpSocket {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
    }

    #[test]
    fn alvr_datagrams_arrive_and_hints_follow() {
        let mut a = Alvr::on_port(0);
        let port = a.local_port().expect("bound");
        let mut t = Tracking::default();
        assert!(a.poll(&mut t, 0.0) == Touched::default());
        assert!(a.hint().unwrap().contains("VRCFaceTracking\" sink"));
        let tx = sender();
        // Empty datagram: ALVR is there but has no face data.
        tx.send_to(&[], (Ipv4Addr::LOCALHOST, port)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!a.poll(&mut t, 0.1).any());
        assert!(a.hint().unwrap().contains("Prefer full face"));
        let mut d = b"Face2Fb\0".to_vec();
        for i in 0..70 {
            let v: f32 = if i == 24 { 0.75 } else { 0.0 };
            d.extend_from_slice(&v.to_le_bytes());
        }
        tx.send_to(&d, (Ipv4Addr::LOCALHOST, port)).unwrap();
        let got = poll_until(|| a.poll(&mut t, 0.2));
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: true
            }
        );
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.75);
        assert_eq!(a.hint(), None);
        assert_eq!(a.problem(), None);
    }

    #[test]
    fn a_taken_port_is_a_problem_until_it_frees_up() {
        let holder = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = holder.local_addr().unwrap().port();
        let mut a = Alvr::on_port(port);
        let mut t = Tracking::default();
        a.poll(&mut t, 0.0);
        let p = a.problem().expect("port taken");
        // Names the holder where the system tells us (Linux: this test
        // itself), else hints at VRCFaceTracking / Babble.
        assert!(p.contains(&port.to_string()) && p.contains("taken"), "{p}");
        assert_eq!(a.hint(), None, "the problem says it all");
        drop(holder);
        a.poll(&mut t, 1.0);
        assert!(a.problem().is_some(), "retries every 2 s, not every tick");
        a.poll(&mut t, 2.5);
        assert_eq!(a.problem(), None);
        assert_eq!(a.local_port(), Some(port));
    }

    #[test]
    fn steamlink_bundles_arrive() {
        let mut s = SteamLink::new(0);
        let port = s.local_port().expect("bound");
        let mut t = Tracking::default();
        s.poll(&mut t, 0.0);
        assert!(s.hint().unwrap().contains("OSC output port"));
        let bundle = rsf_osc::encode_bundle(&[
            Message::new(
                "/sl/eyeTrackedGazePoint",
                vec![Arg::Float(0.2), Arg::Float(0.0), Arg::Float(-1.0)],
            ),
            Message::new("/sl/xrfb/facew/JawDrop", vec![Arg::Float(0.4)]),
        ]);
        sender()
            .send_to(&bundle, (Ipv4Addr::LOCALHOST, port))
            .unwrap();
        let got = poll_until(|| s.poll(&mut t, 0.1));
        assert_eq!(
            got,
            Touched {
                eyes: true,
                face: true
            }
        );
        assert!((t.left.gaze[0] - 0.2f32.atan()).abs() < 1e-5);
        assert_eq!(t.shapes[shape::JAW_OPEN], 0.4);
        assert_eq!(s.hint(), None);
    }

    #[cfg(windows)]
    mod vd_shared_memory {
        use super::*;
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
        use windows::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
            MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
        };
        use windows::Win32::System::Threading::{CreateEventW, SetEvent};

        /// A fake streamer: our own test-named mapping and event.
        struct FakeStreamer {
            map: HANDLE,
            addr: MEMORY_MAPPED_VIEW_ADDRESS,
            event: HANDLE,
        }

        impl FakeStreamer {
            fn new(map: &str, event: &str) -> FakeStreamer {
                // SAFETY: test-only section and event, released in Drop.
                unsafe {
                    let m = CreateFileMappingW(
                        INVALID_HANDLE_VALUE,
                        None,
                        PAGE_READWRITE,
                        0,
                        4096,
                        &HSTRING::from(map),
                    )
                    .unwrap();
                    let addr = MapViewOfFile(m, FILE_MAP_ALL_ACCESS, 0, 0, 0);
                    assert!(!addr.Value.is_null());
                    let e = CreateEventW(None, false, false, &HSTRING::from(event)).unwrap();
                    FakeStreamer {
                        map: m,
                        addr,
                        event: e,
                    }
                }
            }

            fn write(&self, b: &[u8]) {
                // SAFETY: 4096-byte view, b is 360 bytes.
                unsafe {
                    std::ptr::copy_nonoverlapping(b.as_ptr(), self.addr.Value as *mut u8, b.len());
                    SetEvent(self.event).unwrap();
                }
            }
        }

        impl Drop for FakeStreamer {
            fn drop(&mut self) {
                // SAFETY: ours.
                unsafe {
                    let _ = UnmapViewOfFile(self.addr);
                    let _ = CloseHandle(self.map);
                    let _ = CloseHandle(self.event);
                }
            }
        }

        fn block(jaw: f32, yaw: f32) -> Vec<u8> {
            let mut b = vec![0u8; vd::LEN];
            b[vd::FLAGS] = vd::FACE_VALID;
            b[vd::EYE_SHAPES_VALID] = 1;
            b[vd::LEFT_VALID] = 1;
            b[vd::RIGHT_VALID] = 1;
            let at = vd::WEIGHTS + 4 * 24; // JawDrop
            b[at..at + 4].copy_from_slice(&jaw.to_le_bytes());
            for o in [vd::LEFT_ORIENTATION, vd::RIGHT_ORIENTATION] {
                let q = [0.0, (yaw / 2.0).sin(), 0.0, (yaw / 2.0).cos()];
                for (i, v) in q.iter().enumerate() {
                    b[o + 4 * i..o + 4 + 4 * i].copy_from_slice(&v.to_le_bytes());
                }
            }
            b
        }

        #[test]
        fn reads_the_block_and_lets_go_when_it_stops() {
            let tag = format!("RSFaceTracking.Test.{}", std::process::id());
            let (map, event) = (format!("{tag}.BodyState"), format!("{tag}.BodyStateEvent"));
            let mut v = VirtualDesktop::with_names(&map, &event);
            let mut t = Tracking::default();
            // Not running yet.
            assert!(!v.poll(&mut t, 0.0).any());
            assert!(v.hint().unwrap().contains("Start Virtual Desktop"));
            assert_eq!(v.problem(), None);

            let fake = FakeStreamer::new(&map, &event);
            fake.write(&vec![0u8; vd::LEN]); // running, nothing valid
            assert!(!v.poll(&mut t, 1.0).any(), "retry waits 2 s");
            assert!(!v.poll(&mut t, 2.0).any());
            assert!(v.hint().unwrap().contains("Forward tracking data"));

            fake.write(&block(0.5, 0.2));
            assert_eq!(
                v.poll(&mut t, 2.1),
                Touched {
                    eyes: true,
                    face: true
                }
            );
            assert_eq!(t.shapes[shape::JAW_OPEN], 0.5);
            assert!((t.left.gaze[0] + 0.2).abs() < 1e-5);
            assert_eq!(v.hint(), None);
            // Same bytes, no event: nothing new.
            assert!(!v.poll(&mut t, 2.15).any());
            // Changed bytes count even without the event.
            // SAFETY: test view, in bounds.
            unsafe {
                let b = block(0.6, 0.2);
                std::ptr::copy_nonoverlapping(b.as_ptr(), fake.addr.Value as *mut u8, b.len());
            }
            assert!(v.poll(&mut t, 2.2).face);
            assert_eq!(t.shapes[shape::JAW_OPEN], 0.6);
            // Frozen past the stale limit: the handle is dropped.
            assert!(!v.poll(&mut t, 3.5).any());
            assert!(v.view.is_none(), "let go of a frozen block");
            // It reopens and picks up again once writes resume.
            fake.write(&block(0.7, 0.0));
            assert!(!v.poll(&mut t, 4.0).any(), "still waiting to retry");
            assert!(v.poll(&mut t, 5.6).any());
            assert_eq!(t.shapes[shape::JAW_OPEN], 0.7);
            drop(fake);
        }
    }
}
