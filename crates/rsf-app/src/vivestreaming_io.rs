//! HTC Focus 3 / XR Elite / Focus Vision through Vive Streaming (VIVE Hub
//! or VIVE Business Streaming): loads the user's installed
//! `VS_PC_SDK.dll` and receives its eye / lip strings.
//!
//! The flow (callbacks set before `VS_Init`, face tracking started once
//! the server reports streaming, up to 5 tries of 3 s each, stop and
//! release on teardown) follows HTC's ViveStreamingFaceTrackingModule
//! (© 2024 HTC Corporation, HTC's permissive licence; full notice and
//! link in `rsf_core::vivestreaming`). HTC's DLLs are never shipped: the
//! user's own copy is loaded. The parsing and mapping are in
//! `rsf_core::vivestreaming`.

// Wired into engine.rs by the integrator.
#![allow(dead_code)]

use crate::sranipal_io::find;
use rsf_core::tracking::{Touched, Tracking};
use rsf_core::vivestreaming::{self as vs, Status};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DLL_NAME: &str = "VS_PC_SDK.dll";

/// `VS_StartFaceTracking` attempts while connected with no data (HTC's
/// module: 5).
const START_TRIES: u32 = 5;
/// How long to wait for data after a start (HTC's module: 3 s).
const START_WAIT: Duration = Duration::from_secs(3);
const PERIOD: Duration = Duration::from_millis(50);

/// What the SDK's callbacks report. The callbacks carry no context
/// pointer, so this is process-wide; one source at a time uses the SDK
/// (see [`IN_USE`]).
struct Feed {
    eye: String,
    eye_seq: u64,
    lip: String,
    lip_seq: u64,
    state: String,
    hmd: String,
}

static FEED: Mutex<Feed> = Mutex::new(Feed {
    eye: String::new(),
    eye_seq: 0,
    lip: String::new(),
    lip_seq: 0,
    state: String::new(),
    hmd: String::new(),
});

/// The SDK is process-global: a new source waits for the old worker.
static IN_USE: AtomicBool = AtomicBool::new(false);

fn feed() -> std::sync::MutexGuard<'static, Feed> {
    FEED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Route one status callback.
fn on_status(code: &str, value: String) {
    let mut f = feed();
    match Status::from_code(code) {
        Status::Eye if !value.is_empty() => {
            f.eye = value;
            f.eye_seq += 1;
        }
        Status::Lip if !value.is_empty() => {
            f.lip = value;
            f.lip_seq += 1;
        }
        Status::ServerState => {
            if f.state != value {
                tracing::info!("Vive Streaming: server state {value}");
            }
            f.state = value;
        }
        Status::Hmd if !value.is_empty() => {
            if f.hmd != value {
                tracing::info!("Vive Streaming: headset {value}");
            }
            f.hmd = value;
        }
        Status::ServerVersion => tracing::info!("Vive Streaming server {value}"),
        _ => {}
    }
}

#[derive(Default)]
struct Shared {
    problem: Option<String>,
}

fn lock(s: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|p| p.into_inner())
}

/// The Vive Streaming source.
pub struct ViveStreaming {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    eye_seen: u64,
    lip_seen: u64,
    pub last_data: Option<f64>,
}

impl ViveStreaming {
    /// `dll`: an optional user-set `VS_PC_SDK.dll`, or a folder holding
    /// one; otherwise it's searched for (see [`find_dll`]).
    pub fn new(dll: Option<PathBuf>) -> ViveStreaming {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (shared.clone(), stop.clone());
        let spawned = std::thread::Builder::new()
            .name("vivestreaming".into())
            .spawn(move || worker(dll, s, st));
        if let Err(e) = spawned {
            lock(&shared).problem = Some(format!("Vive Streaming: couldn't start its thread: {e}"));
        }
        let (eye_seen, lip_seen) = {
            let f = feed();
            (f.eye_seq, f.lip_seq)
        };
        ViveStreaming {
            shared,
            stop,
            eye_seen,
            lip_seen,
            last_data: None,
        }
    }

    /// Apply the strings that arrived since the last call. Never blocks
    /// on the SDK.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        let (eye, lip) = {
            let f = feed();
            let eye = (f.eye_seq != self.eye_seen).then(|| f.eye.clone());
            let lip = (f.lip_seq != self.lip_seen).then(|| f.lip.clone());
            self.eye_seen = f.eye_seq;
            self.lip_seen = f.lip_seq;
            (eye, lip)
        };
        let mut touched = Touched::default();
        if let Some(s) = eye {
            touched |= vs::apply_eye(t, &vs::parse(&s));
        }
        if let Some(s) = lip {
            touched |= vs::apply_lip(t, &vs::parse(&s));
        }
        if touched.any() {
            self.last_data = Some(now);
        }
        touched
    }

    /// Something the user should fix: DLL not found, `VS_Init` failing
    /// (with its code), the server's driver / SteamVR missing, or face
    /// tracking never starting.
    pub fn problem(&self) -> Option<String> {
        lock(&self.shared).problem.clone()
    }
}

impl Drop for ViveStreaming {
    fn drop(&mut self) {
        // The worker stops face tracking and releases the SDK. Not joined.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Find the user's `VS_PC_SDK.dll`. Order: the user-set path; the VIVE
/// Hub / VIVE Business Streaming install folders (from their uninstall
/// entries, then the default Program Files folders); HTC's VRCFaceTracking
/// module (`CustomLibs`, normal and MSIX installs) and a Steam
/// VRCFaceTracking install.
pub fn find_dll(user: Option<&Path>) -> Result<PathBuf, String> {
    let mut vive = find::installed(&["VIVE Hub", "VIVE Business Streaming", "VIVE Streaming"]);
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(var) {
            let pf = PathBuf::from(pf);
            for sub in [
                r"VIVE Hub",
                r"VIVE Business Streaming",
                r"HTC\VIVE Hub",
                r"HTC\VIVE Business Streaming",
            ] {
                let d = pf.join(sub);
                if d.is_dir() {
                    vive.push(d);
                }
            }
        }
    }
    find_dll_in(user, &vive, &find::vrcft_dirs())
}

fn find_dll_in(user: Option<&Path>, vive: &[PathBuf], apps: &[PathBuf]) -> Result<PathBuf, String> {
    if let Some(u) = user {
        return find::user(u, DLL_NAME).ok_or_else(|| format!("no {DLL_NAME} in {}", u.display()));
    }
    for (dirs, depth) in [(vive, 4), (apps, 5)] {
        if let Some(p) = dirs
            .iter()
            .flat_map(|d| find::search(d, DLL_NAME, depth))
            .next()
        {
            return Ok(p);
        }
    }
    Err(format!(
        "{DLL_NAME} not found: install VIVE Hub (or VIVE Business Streaming) and HTC's Vive Streaming module for VRCFaceTracking, or choose the folder that has it"
    ))
}

/// The SDK calls the worker makes (a trait so the start / retry logic is
/// tested without the DLL).
trait Api {
    fn start(&mut self) -> bool;
    fn stop(&mut self) -> bool;
}

/// Starts and stops face tracking as the server comes and goes.
struct Starter {
    started_at: Option<Instant>,
    tries: u32,
    seen: u64,
    data_at: Option<Instant>,
}

impl Starter {
    fn new() -> Starter {
        Starter {
            started_at: None,
            tries: 0,
            seen: 0,
            data_at: None,
        }
    }

    fn gave_up(&self) -> bool {
        self.tries >= START_TRIES && self.started_at.is_none()
    }

    /// `state`: the server state; `data_seq`: eye + lip counters.
    fn tick(&mut self, api: &mut dyn Api, state: &str, data_seq: u64, now: Instant) {
        if data_seq != self.seen {
            self.seen = data_seq;
            self.data_at = Some(now);
            self.tries = 0;
        }
        let receiving = self.data_at.is_some_and(|t| now - t < START_WAIT);
        if state != "0" {
            // Not streaming (headset gone, SteamVR off...): stop, and
            // start afresh when it's back.
            if self.started_at.take().is_some() {
                api.stop();
                tracing::info!("Vive Streaming: face tracking stopped");
            }
            self.tries = 0;
            return;
        }
        match self.started_at {
            Some(at) if !receiving && now - at >= START_WAIT => {
                tracing::info!("Vive Streaming: no face data after {START_WAIT:?}");
                self.started_at = None;
            }
            None if !receiving && self.tries < START_TRIES => {
                self.tries += 1;
                tracing::info!(
                    "Vive Streaming: starting face tracking ({}/{START_TRIES})",
                    self.tries
                );
                api.start();
                self.started_at = Some(now);
            }
            _ => {}
        }
    }
}

fn worker(dll: Option<PathBuf>, shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    let fail = |msg: String| {
        tracing::info!("Vive Streaming: {msg}");
        lock(&shared).problem = Some(format!("Vive Streaming: {msg}"));
    };
    let path = match find_dll(dll.as_deref()) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    // One user of the process-wide SDK at a time.
    while IN_USE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            IN_USE.store(false, Ordering::Release);
        }
    }
    let _free = Free;
    tracing::info!("Vive Streaming: using {}", path.display());
    let mut api = match imp::Dll::load(&path) {
        Ok(a) => a,
        Err(e) => return fail(e),
    };
    {
        let mut f = feed();
        f.state.clear();
    }
    if let Err(code) = api.init() {
        return fail(format!("VS_Init failed ({code})"));
    }
    let mut starter = Starter::new();
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let (state, seq) = {
            let f = feed();
            (f.state.clone(), f.eye_seq + f.lip_seq)
        };
        starter.tick(&mut api, &state, seq, now);
        let problem = vs::server_state_problem(&state)
            .map(str::to_owned)
            .or_else(|| {
                starter.gave_up().then(|| {
                    "face tracking didn't start: in VIVE Hub, turn on \"Stream avatar data to VRChat via OSC\" (eye and facial tracking)".to_owned()
                })
            })
            .map(|p| {
                if p.starts_with("Vive Streaming") {
                    p
                } else {
                    format!("Vive Streaming: {p}")
                }
            });
        {
            let mut s = lock(&shared);
            if s.problem != problem {
                s.problem = problem;
            }
        }
        std::thread::sleep(PERIOD);
    }
    if starter.started_at.is_some() {
        api.stop();
    }
    api.release();
    // The DLL stays loaded: its threads may outlive VS_Release.
}

#[cfg(windows)]
mod imp {
    use super::{find, on_status, Api};
    use std::path::Path;

    type WStr = *const u16;
    type StatusCb = extern "C" fn(WStr, WStr);
    type TextCb = extern "C" fn(WStr);
    type IntFn = unsafe extern "C" fn() -> i32;
    // HTC's C# binding marshals this as `bool`; reading only AL works for
    // both a C++ bool and a Win32 BOOL.
    type BoolFn = unsafe extern "C" fn() -> u8;
    type SetCallbacksFn = unsafe extern "C" fn(StatusCb, TextCb, TextCb);

    /// A NUL-terminated UTF-16 string from the SDK (at most 64 K units).
    ///
    /// # Safety
    /// `p` is null or points at a NUL-terminated UTF-16 string that stays
    /// valid for the call.
    unsafe fn wide(p: WStr) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0;
        while n < 65536 && *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }

    extern "C" fn status_cb(code: WStr, value: WStr) {
        // SAFETY: the SDK passes two wide strings valid for the call.
        let (c, v) = unsafe { (wide(code), wide(value)) };
        // Never unwind into the SDK.
        let _ = std::panic::catch_unwind(|| on_status(&c, v));
    }

    extern "C" fn setting_cb(_: WStr) {}

    extern "C" fn log_cb(msg: WStr) {
        // SAFETY: as above.
        let m = unsafe { wide(msg) };
        let _ = std::panic::catch_unwind(|| tracing::debug!("VS_PC_SDK: {m}"));
    }

    pub struct Dll {
        init: IntFn,
        release: IntFn,
        start: BoolFn,
        stop: BoolFn,
    }

    impl Dll {
        pub fn load(path: &Path) -> Result<Dll, String> {
            let m = find::load(path)?;
            // SAFETY: the transmutes give the exports the signatures HTC's
            // module declares (cdecl; x64 has one calling convention).
            // Each symbol was checked to exist. The callbacks are plain
            // functions that live for the whole program.
            unsafe {
                let need = |name: &str| {
                    find::symbol(m, name).ok_or_else(|| format!("{} has no {name}", path.display()))
                };
                let set: SetCallbacksFn = std::mem::transmute::<find::Proc, SetCallbacksFn>(need(
                    "VS_SetCallbackFunction",
                )?);
                let dll = Dll {
                    init: std::mem::transmute::<find::Proc, IntFn>(need("VS_Init")?),
                    release: std::mem::transmute::<find::Proc, IntFn>(need("VS_Release")?),
                    start: std::mem::transmute::<find::Proc, BoolFn>(need("VS_StartFaceTracking")?),
                    stop: std::mem::transmute::<find::Proc, BoolFn>(need("VS_StopFaceTracking")?),
                };
                if let Some(v) = find::symbol(m, "VS_Version") {
                    let v = std::mem::transmute::<find::Proc, IntFn>(v)();
                    tracing::info!("VS_PC_SDK version {v}");
                }
                // Before VS_Init, so its failure is logged (as HTC does).
                set(status_cb, setting_cb, log_cb);
                Ok(dll)
            }
        }

        pub fn init(&mut self) -> Result<(), i32> {
            // SAFETY: `int VS_Init()`.
            match unsafe { (self.init)() } {
                0 => Ok(()),
                e => Err(e),
            }
        }

        pub fn release(&mut self) {
            // SAFETY: `int VS_Release()`.
            unsafe { (self.release)() };
        }
    }

    impl Api for Dll {
        fn start(&mut self) -> bool {
            // SAFETY: `bool VS_StartFaceTracking()`.
            unsafe { (self.start)() & 1 != 0 }
        }

        fn stop(&mut self) -> bool {
            // SAFETY: `bool VS_StopFaceTracking()`.
            unsafe { (self.stop)() & 1 != 0 }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Api;
    use std::path::Path;

    pub struct Dll;

    impl Dll {
        pub fn load(_: &Path) -> Result<Dll, String> {
            Err("Vive Streaming needs Windows".into())
        }
        pub fn init(&mut self) -> Result<(), i32> {
            Err(-1)
        }
        pub fn release(&mut self) {}
    }

    impl Api for Dll {
        fn start(&mut self) -> bool {
            false
        }
        fn stop(&mut self) -> bool {
            false
        }
    }
}

// The vendor DLLs these load are Windows-only; so are the tests.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::sranipal_io::tests::TempDir;

    #[derive(Default)]
    struct Fake {
        starts: u32,
        stops: u32,
    }

    impl Api for Fake {
        fn start(&mut self) -> bool {
            self.starts += 1;
            true
        }
        fn stop(&mut self) -> bool {
            self.stops += 1;
            true
        }
    }

    #[test]
    fn starts_when_streaming_and_retries_at_most_five_times() {
        let mut api = Fake::default();
        let mut s = Starter::new();
        let t0 = Instant::now();
        s.tick(&mut api, "2", 0, t0);
        assert_eq!(api.starts, 0, "standby: wait for the headset");
        for i in 0..40 {
            s.tick(&mut api, "0", 0, t0 + Duration::from_secs(i));
        }
        assert_eq!(api.starts, START_TRIES);
        assert!(s.gave_up());
        // The headset leaves and comes back: a fresh set of tries.
        s.tick(&mut api, "2", 0, t0 + Duration::from_secs(50));
        s.tick(&mut api, "0", 0, t0 + Duration::from_secs(51));
        assert_eq!(api.starts, START_TRIES + 1);
    }

    #[test]
    fn data_keeps_it_running_and_disconnect_stops_it() {
        let mut api = Fake::default();
        let mut s = Starter::new();
        let t0 = Instant::now();
        s.tick(&mut api, "0", 0, t0);
        for i in 1..20u64 {
            s.tick(&mut api, "0", i, t0 + Duration::from_secs(i));
        }
        assert_eq!(api.starts, 1, "data flowing: no restarts");
        s.tick(&mut api, "2", 20, t0 + Duration::from_secs(21));
        assert_eq!(api.stops, 1);
    }

    #[test]
    fn callbacks_feed_poll() {
        let (eye_seen, lip_seen) = {
            let f = feed();
            (f.eye_seq, f.lip_seq)
        };
        let mut src = ViveStreaming {
            shared: Default::default(),
            stop: Arc::new(AtomicBool::new(true)),
            eye_seen,
            lip_seen,
            last_data: None,
        };
        let mut eye = vec!["0"; 37];
        eye[9] = "0.5";
        eye[18] = "0.25";
        on_status("5001", eye.join(","));
        on_status("5002", String::new()); // empty: ignored
        on_status("2105", "0".into());
        let mut t = Tracking::default();
        let touched = src.poll(&mut t, 2.0);
        assert!(touched.eyes);
        assert_eq!(t.left.gaze[0], 0.5);
        assert_eq!(t.left.openness, 0.25);
        assert!(!src.poll(&mut t, 2.1).any());
        let mut lips = vec!["0"; 37];
        lips[3] = "0.4";
        on_status("2499", lips.join(","));
        assert!(src.poll(&mut t, 2.2).face);
        assert_eq!(t.shapes[rsf_core::tracking::shape::JAW_OPEN], 0.4);
        assert_eq!(feed().state, "0");
    }

    #[test]
    fn dll_search_order() {
        let d = TempDir::new("vs");
        let hub = d.file(r"hub\x\VS_PC_SDK.dll");
        let module = d.file(r"CustomLibs\guid\Libs\vs_pc_sdk.dll");
        let mine = d.file(r"mine\VS_PC_SDK.dll");
        let (vive, apps) = (vec![d.0.join("hub")], vec![d.0.join("CustomLibs")]);
        assert_eq!(find_dll_in(Some(&d.0.join("mine")), &vive, &apps), Ok(mine));
        assert_eq!(find_dll_in(None, &vive, &apps), Ok(hub));
        assert_eq!(find_dll_in(None, &[], &apps), Ok(module));
        assert!(find_dll_in(None, &[], &[])
            .unwrap_err()
            .contains("not found"));
        assert!(find_dll_in(Some(&d.0.join("nope")), &vive, &apps).is_err());
    }
}
