//! HTC SRanipal (Vive Pro Eye, Vive Facial Tracker, Focus 3 / XR Elite
//! add-ons through the SRanipal runtime): loads the user's own installed
//! `SRanipal.dll` and polls it on a background thread.
//!
//! RSFaceTracking never ships HTC's binaries and doesn't talk to the
//! SRanipal runtime itself (its protocol is undocumented, and HTC's SDK
//! terms forbid reverse engineering it): the SDK DLL the user already has,
//! from the SRanipal runtime or VRCFaceTracking's SRanipal module, does
//! the talking. The conversion is in `rsf_core::sranipal`.
//!
//! Also holds the DLL discovery helpers the Vive Streaming source shares
//! ([`find`]).

// Wired into engine.rs by the integrator.
#![allow(dead_code)]

use rsf_core::sranipal::{
    self as sr, EyeDataV2, ANIPAL_TYPE_EYE_V2, ANIPAL_TYPE_LIP_V2, BLEND_SHAPES, WORK,
};
use rsf_core::tracking::{Touched, Tracking};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `Initial` attempts per tracker before giving up (VRCFaceTracking
/// retries error 1051 forever). Reset once data flows.
const INIT_TRIES: u32 = 10;
/// Wait between `Initial` attempts.
const INIT_RETRY: Duration = Duration::from_secs(3);
/// Consecutive failed reads before the tracker is released and re-inited.
const READ_FAILS_BEFORE_REINIT: u32 = 50;
/// Poll interval (VRCFaceTracking's 10 ms).
const PERIOD: Duration = Duration::from_millis(10);

pub const DLL_NAME: &str = "SRanipal.dll";

/// What the worker last read; `poll` takes what's new.
#[derive(Default)]
struct Latest {
    eye: Option<(EyeDataV2, bool)>,
    eye_seq: u64,
    lip: Option<[f32; BLEND_SHAPES]>,
    lip_seq: u64,
    problem: Option<String>,
}

type Shared = Arc<Mutex<Latest>>;

fn lock(s: &Shared) -> std::sync::MutexGuard<'_, Latest> {
    s.lock().unwrap_or_else(|p| p.into_inner())
}

/// The SRanipal source. Construction is instant; discovery, loading and
/// `Initial` (which can block, and may show a UAC prompt for the
/// runtime) run on the worker thread.
pub struct SRanipal {
    shared: Shared,
    stop: Arc<AtomicBool>,
    eye_seen: u64,
    lip_seen: u64,
    pub last_data: Option<f64>,
}

impl SRanipal {
    /// `dll`: an optional user-set `SRanipal.dll`, or a folder holding
    /// one; otherwise it's searched for (see [`find::sranipal`]).
    pub fn new(dll: Option<PathBuf>) -> SRanipal {
        let shared = Shared::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (shared.clone(), stop.clone());
        let spawned = std::thread::Builder::new()
            .name("sranipal".into())
            .spawn(move || worker(dll, s, st));
        if let Err(e) = spawned {
            lock(&shared).problem = Some(format!("SRanipal: couldn't start its thread: {e}"));
        }
        SRanipal {
            shared,
            stop,
            eye_seen: 0,
            lip_seen: 0,
            last_data: None,
        }
    }

    /// Apply whatever arrived since the last call. Never blocks on the
    /// SDK (only on a short mutex).
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        let (eye, lip) = {
            let l = lock(&self.shared);
            let eye = (l.eye_seq != self.eye_seen).then_some(l.eye).flatten();
            let lip = (l.lip_seq != self.lip_seen).then_some(l.lip).flatten();
            self.eye_seen = l.eye_seq;
            self.lip_seen = l.lip_seq;
            (eye, lip)
        };
        let mut touched = Touched::default();
        if let Some((d, pro_eye)) = eye {
            touched |= sr::apply_eye(t, &d, pro_eye);
        }
        if let Some(w) = lip {
            touched |= sr::apply_lip_weights(t, &w);
        }
        if touched.any() {
            self.last_data = Some(now);
        }
        touched
    }

    /// Something the user should fix: not installed, DLL not found, or
    /// `Initial` failing (with its code).
    pub fn problem(&self) -> Option<String> {
        lock(&self.shared).problem.clone()
    }
}

impl Drop for SRanipal {
    fn drop(&mut self) {
        // The worker releases the trackers on its next tick. Not joined:
        // an SDK call may be blocking.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The SDK calls the worker makes (a trait so the retry logic is tested
/// without the DLL).
trait Api {
    fn initial(&mut self, kind: i32) -> i32;
    fn release(&mut self, kind: i32) -> i32;
    fn eye(&mut self, d: &mut EyeDataV2) -> i32;
    fn lip(&mut self, w: &mut [f32; BLEND_SHAPES]) -> i32;
    fn pro_eye(&mut self) -> bool;
}

struct Tracker {
    kind: i32,
    what: &'static str,
    working: bool,
    tries: u32,
    next_try: Option<Instant>,
    last_err: Option<i32>,
    read_fails: u32,
}

impl Tracker {
    fn new(kind: i32, what: &'static str) -> Tracker {
        Tracker {
            kind,
            what,
            working: false,
            tries: 0,
            next_try: None,
            last_err: None,
            read_fails: 0,
        }
    }

    fn gave_up(&self) -> bool {
        !self.working && self.tries >= INIT_TRIES
    }

    /// `Initial` if it's due. Returns true when it just started working.
    fn try_init(&mut self, api: &mut dyn Api, now: Instant) -> bool {
        if self.working || self.gave_up() || self.next_try.is_some_and(|t| now < t) {
            return false;
        }
        self.tries += 1;
        let r = api.initial(self.kind);
        if r == WORK {
            tracing::info!("SRanipal {} tracking started", self.what);
            self.working = true;
            self.last_err = None;
            self.read_fails = 0;
            true
        } else {
            tracing::info!(
                "SRanipal {}: Initial = {r} ({}), try {}/{INIT_TRIES}",
                self.what,
                sr::error_name(r),
                self.tries
            );
            self.last_err = Some(r);
            self.next_try = Some(now + INIT_RETRY);
            false
        }
    }

    /// A read came back with `r`. Returns true when it brought data.
    fn read_result(&mut self, api: &mut dyn Api, r: i32, now: Instant) -> bool {
        if r == WORK {
            self.read_fails = 0;
            return true;
        }
        self.read_fails += 1;
        if self.read_fails >= READ_FAILS_BEFORE_REINIT {
            tracing::info!(
                "SRanipal {}: reads failing ({r}, {}): restarting it",
                self.what,
                sr::error_name(r)
            );
            api.release(self.kind);
            self.working = false;
            self.last_err = Some(r);
            self.next_try = Some(now + INIT_RETRY);
        }
        false
    }

    fn describe(&self) -> String {
        match self.last_err {
            Some(c) => format!("{} ({c})", sr::error_name(c)),
            None => "not started".into(),
        }
    }
}

/// Both trackers and the last frames, independent of the DLL.
struct Session {
    eye: Tracker,
    lip: Tracker,
    pro_eye: Option<bool>,
    last_eye: Option<EyeDataV2>,
    last_lip: Option<[f32; BLEND_SHAPES]>,
}

impl Session {
    fn new() -> Session {
        Session {
            eye: Tracker::new(ANIPAL_TYPE_EYE_V2, "eye"),
            lip: Tracker::new(ANIPAL_TYPE_LIP_V2, "face"),
            pro_eye: None,
            last_eye: None,
            last_lip: None,
        }
    }

    fn tick(&mut self, api: &mut dyn Api, now: Instant, shared: &Shared) {
        if self.eye.try_init(api, now) {
            self.pro_eye = Some(api.pro_eye());
        }
        self.lip.try_init(api, now);

        if self.eye.working {
            let mut d = EyeDataV2::default();
            let r = api.eye(&mut d);
            // Only new frames (the SDK hands back the last one until the
            // next arrives), so a stalled runtime goes quiet.
            if self.eye.read_result(api, r, now) && self.last_eye != Some(d) {
                self.last_eye = Some(d);
                self.eye.tries = 0;
                let mut l = lock(shared);
                l.eye = Some((d, self.pro_eye.unwrap_or(true)));
                l.eye_seq += 1;
            }
        }
        if self.lip.working {
            let mut w = [0.0; BLEND_SHAPES];
            let r = api.lip(&mut w);
            if self.lip.read_result(api, r, now) && self.last_lip != Some(w) {
                self.last_lip = Some(w);
                self.lip.tries = 0;
                let mut l = lock(shared);
                l.lip = Some(w);
                l.lip_seq += 1;
            }
        }
        let problem = self.problem();
        let mut l = lock(shared);
        if l.problem != problem {
            l.problem = problem;
        }
    }

    /// Nothing to say while either tracker works (a Pro Eye has no lip
    /// tracker; a facial tracker alone has no eyes).
    fn problem(&self) -> Option<String> {
        if self.eye.working || self.lip.working {
            return None;
        }
        if self.eye.last_err.is_none() && self.lip.last_err.is_none() {
            return None; // still starting
        }
        let state = if self.eye.gave_up() && self.lip.gave_up() {
            "gave up"
        } else {
            "retrying"
        };
        Some(format!(
            "SRanipal: couldn't start tracking ({state}): eye {}, face {}. Is the SRanipal runtime running and the headset connected?",
            self.eye.describe(),
            self.lip.describe()
        ))
    }

    fn release(&mut self, api: &mut dyn Api) {
        for t in [&mut self.eye, &mut self.lip] {
            if t.working {
                api.release(t.kind);
                t.working = false;
            }
        }
    }
}

fn worker(dll: Option<PathBuf>, shared: Shared, stop: Arc<AtomicBool>) {
    let path = match find::sranipal(dll.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            tracing::info!("SRanipal: {e}");
            lock(&shared).problem = Some(format!("SRanipal: {e}"));
            return;
        }
    };
    tracing::info!("SRanipal: using {}", path.display());
    let mut api = match imp::Dll::load(&path) {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("SRanipal: {e}");
            lock(&shared).problem = Some(format!("SRanipal: {e}"));
            return;
        }
    };
    let mut session = Session::new();
    while !stop.load(Ordering::Relaxed) {
        let start = Instant::now();
        session.tick(&mut api, start, &shared);
        if session.eye.gave_up() && session.lip.gave_up() {
            tracing::warn!("SRanipal: gave up starting the trackers");
            break;
        }
        if let Some(rest) = PERIOD.checked_sub(start.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    session.release(&mut api);
    // The DLL stays loaded: the SDK's own threads may outlive Release.
}

#[cfg(windows)]
mod imp {
    use super::{find, Api};
    use rsf_core::sranipal::{
        EyeDataV2, LipDataV2, BLEND_SHAPES, LIP_IMAGE_HEIGHT, LIP_IMAGE_WIDTH,
    };
    use std::ffi::c_void;
    use std::path::Path;

    type InitialFn = unsafe extern "C" fn(i32, *mut c_void) -> i32;
    type ReleaseFn = unsafe extern "C" fn(i32) -> i32;
    type GetEyeFn = unsafe extern "C" fn(*mut EyeDataV2) -> i32;
    type GetLipFn = unsafe extern "C" fn(*mut LipDataV2) -> i32;
    // C++ `bool`: one byte in AL.
    type IsProEyeFn = unsafe extern "C" fn() -> u8;

    pub struct Dll {
        initial: InitialFn,
        release: ReleaseFn,
        eye: GetEyeFn,
        lip: GetLipFn,
        is_pro_eye: Option<IsProEyeFn>,
        /// The caller-allocated lip camera buffer the SDK writes into.
        image: Vec<u8>,
    }

    impl Dll {
        pub fn load(path: &Path) -> Result<Dll, String> {
            let m = find::load(path)?;
            // SAFETY: the transmutes turn exported function addresses into
            // the C signatures of SRanipal's public SDK headers (x64 has
            // one calling convention). Each symbol was checked to exist.
            unsafe {
                let need = |name: &str| {
                    find::symbol(m, name).ok_or_else(|| format!("{} has no {name}", path.display()))
                };
                Ok(Dll {
                    initial: std::mem::transmute::<find::Proc, InitialFn>(need("Initial")?),
                    release: std::mem::transmute::<find::Proc, ReleaseFn>(need("Release")?),
                    eye: std::mem::transmute::<find::Proc, GetEyeFn>(need("GetEyeData_v2")?),
                    lip: std::mem::transmute::<find::Proc, GetLipFn>(need("GetLipData_v2")?),
                    is_pro_eye: find::symbol(m, "IsViveProEye")
                        .map(|f| std::mem::transmute::<find::Proc, IsProEyeFn>(f)),
                    image: vec![0u8; LIP_IMAGE_WIDTH * LIP_IMAGE_HEIGHT],
                })
            }
        }
    }

    impl Api for Dll {
        fn initial(&mut self, kind: i32) -> i32 {
            // SAFETY: `Initial(int, void* config)`; NULL config is what
            // the SDK's own samples pass.
            unsafe { (self.initial)(kind, std::ptr::null_mut()) }
        }

        fn release(&mut self, kind: i32) -> i32 {
            // SAFETY: `Release(int)`.
            unsafe { (self.release)(kind) }
        }

        fn eye(&mut self, d: &mut EyeDataV2) -> i32 {
            // SAFETY: `d` is a live, exclusively borrowed EyeData_v2 whose
            // layout is pinned by rsf_core's compile-time asserts.
            unsafe { (self.eye)(d) }
        }

        fn lip(&mut self, w: &mut [f32; BLEND_SHAPES]) -> i32 {
            let mut d = LipDataV2 {
                image: self.image.as_mut_ptr(),
                ..LipDataV2::default()
            };
            // SAFETY: `d` is a pinned LipData_v2; its image pointer points
            // at our 800 × 400 buffer, which outlives the call.
            let r = unsafe { (self.lip)(&mut d) };
            *w = d.blend_shape_weight;
            r
        }

        fn pro_eye(&mut self) -> bool {
            // SAFETY: `bool IsViveProEye()`; only the low byte is read.
            self.is_pro_eye.is_none_or(|f| unsafe { f() } & 1 != 0)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Api;
    use rsf_core::sranipal::{EyeDataV2, BLEND_SHAPES};
    use std::path::Path;

    pub struct Dll;

    impl Dll {
        pub fn load(_: &Path) -> Result<Dll, String> {
            Err("SRanipal needs Windows".into())
        }
    }

    impl Api for Dll {
        fn initial(&mut self, _: i32) -> i32 {
            -1
        }
        fn release(&mut self, _: i32) -> i32 {
            0
        }
        fn eye(&mut self, _: &mut EyeDataV2) -> i32 {
            -1
        }
        fn lip(&mut self, _: &mut [f32; BLEND_SHAPES]) -> i32 {
            -1
        }
        fn pro_eye(&mut self) -> bool {
            false
        }
    }
}

/// Finding the user's installed HTC DLLs (SRanipal and Vive Streaming).
pub(crate) mod find {
    use super::*;

    /// At most this many directories are read per search root.
    const MAX_DIRS: usize = 4000;

    /// VRCFaceTracking's MSIX (Microsoft Store / installer) data folder.
    const VRCFT_MSIX: &str = r"Packages\96ba052f-0948-44d8-86c4-a0212e4ae047_d7rcq4vxghz0r\LocalCache\Roaming\VRCFaceTracking";

    /// Every file called `name` (case-insensitive) under `root`, at most
    /// `depth` directories down, sorted.
    pub fn search(root: &Path, name: &str, depth: usize) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        let mut seen = 0;
        while let Some((dir, d)) = stack.pop() {
            seen += 1;
            if seen > MAX_DIRS {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() {
                    if d < depth {
                        stack.push((e.path(), d + 1));
                    }
                } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                    out.push(e.path());
                }
            }
        }
        out.sort();
        out
    }

    /// A user-set path: the file itself, or a folder to search.
    pub fn user(path: &Path, name: &str) -> Option<PathBuf> {
        if path.is_file() {
            return Some(path.to_path_buf());
        }
        search(path, name, 4).into_iter().next()
    }

    /// Of several `SRanipal.dll` copies, the one for this runtime:
    /// VRCFaceTracking's module ships a 1.3.2.0 client in `Old` and a
    /// 1.3.6.8 one in `New`, for runtimes before / from 1.3.6. Unknown
    /// runtime version: `New`.
    pub fn pick_sranipal(found: &[PathBuf], runtime: Option<[u16; 4]>) -> Option<PathBuf> {
        let want_new = runtime.is_none_or(|v| (v[0], v[1], v[2]) >= (1, 3, 6));
        let parent = |p: &PathBuf| {
            p.parent()
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        };
        let want = if want_new { "new" } else { "old" };
        found
            .iter()
            .find(|p| parent(p) == want)
            .or_else(|| {
                found
                    .iter()
                    .find(|p| !matches!(parent(p).as_str(), "new" | "old"))
            })
            .or(found.first())
            .cloned()
    }

    /// Where to look, in order (the first group with a copy wins).
    #[derive(Debug, Default)]
    pub struct Places {
        /// The SRanipal runtime's folder (from the registry).
        pub runtime_dir: Option<PathBuf>,
        pub runtime_version: Option<[u16; 4]>,
        /// Other runtime install folders (standalone, VIVE Console).
        pub known: Vec<PathBuf>,
        /// Apps that bring their own copy (VRCFaceTracking's module).
        pub apps: Vec<PathBuf>,
    }

    /// Why no DLL was found.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Missing {
        NotInstalled,
        DllNotFound,
        UserPathEmpty(PathBuf),
    }

    impl std::fmt::Display for Missing {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Missing::NotInstalled => write!(f, "the SRanipal runtime isn't installed"),
                Missing::DllNotFound => write!(
                    f,
                    "{DLL_NAME} not found: install VRCFaceTracking's SRanipal module, or choose the folder that has it"
                ),
                Missing::UserPathEmpty(p) => write!(f, "no {DLL_NAME} in {}", p.display()),
            }
        }
    }

    pub fn sranipal_in(user_path: Option<&Path>, places: &Places) -> Result<PathBuf, Missing> {
        if let Some(u) = user_path {
            return user(u, DLL_NAME).ok_or_else(|| Missing::UserPathEmpty(u.to_path_buf()));
        }
        let groups: [(Vec<&PathBuf>, usize); 3] = [
            (places.runtime_dir.iter().collect(), 2),
            (places.known.iter().collect(), 2),
            (places.apps.iter().collect(), 5),
        ];
        for (dirs, depth) in groups {
            let found: Vec<PathBuf> = dirs
                .into_iter()
                .flat_map(|d| search(d, DLL_NAME, depth))
                .collect();
            if let Some(p) = pick_sranipal(&found, places.runtime_version) {
                return Ok(p);
            }
        }
        let installed = places.runtime_dir.is_some()
            || places
                .known
                .iter()
                .any(|d| d.join("sr_runtime.exe").is_file());
        Err(if installed {
            Missing::DllNotFound
        } else {
            Missing::NotInstalled
        })
    }

    /// Find the user's `SRanipal.dll`. Order: the user-set path; the
    /// SRanipal runtime's folder (`HKLM\SOFTWARE\VIVE\SRWorks\SRanipal`
    /// `ModuleFileName`); the standalone and VIVE Console runtime
    /// folders; VRCFaceTracking's SRanipal module (`CustomLibs`, normal
    /// and MSIX installs) and a Steam VRCFaceTracking install.
    pub fn sranipal(user_path: Option<&Path>) -> Result<PathBuf, Missing> {
        let exe = sranipal_runtime_exe();
        let mut known = Vec::new();
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            known.push(PathBuf::from(pf).join(r"VIVE\SRanipal"));
        }
        for lib in steam_libraries() {
            known.push(lib.join(r"steamapps\common\VIVEDriver\App\SRanipal"));
        }
        let runtime_version = exe
            .clone()
            .or_else(|| {
                known
                    .iter()
                    .map(|d| d.join("sr_runtime.exe"))
                    .find(|p| p.is_file())
            })
            .and_then(|p| file_version(&p));
        let places = Places {
            runtime_dir: exe.as_deref().and_then(Path::parent).map(Path::to_path_buf),
            runtime_version,
            known,
            apps: vrcft_dirs(),
        };
        tracing::debug!("SRanipal search: {places:?}");
        sranipal_in(user_path, &places)
    }

    /// Folders where VRCFaceTracking keeps modules (and its own Steam
    /// install), which is where HTC's DLLs usually already are.
    pub fn vrcft_dirs() -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Some(a) = std::env::var_os("APPDATA") {
            out.push(PathBuf::from(a).join(r"VRCFaceTracking\CustomLibs"));
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            out.push(PathBuf::from(l).join(VRCFT_MSIX).join("CustomLibs"));
        }
        for lib in steam_libraries() {
            out.push(lib.join(r"steamapps\common\VRCFaceTracking"));
        }
        out.retain(|d| d.is_dir());
        out
    }

    /// `"path"` entries of Steam's `libraryfolders.vdf`.
    pub fn parse_library_folders(vdf: &str) -> Vec<PathBuf> {
        vdf.lines()
            .filter_map(|l| {
                let mut parts = l.split('"').filter(|p| !p.trim().is_empty());
                let key = parts.next()?;
                let val = parts.next()?;
                key.eq_ignore_ascii_case("path")
                    .then(|| PathBuf::from(val.replace(r"\\", r"\")))
            })
            .collect()
    }

    /// Steam library roots (Steam's own folder first).
    pub fn steam_libraries() -> Vec<PathBuf> {
        let Some(steam) = reg::string(reg::Root::CurrentUser, r"Software\Valve\Steam", "SteamPath")
        else {
            return Vec::new();
        };
        let steam = PathBuf::from(steam.replace('/', r"\"));
        let mut out = vec![steam.clone()];
        if let Ok(vdf) = std::fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")) {
            for p in parse_library_folders(&vdf) {
                if !out
                    .iter()
                    .any(|o| o.as_os_str().eq_ignore_ascii_case(p.as_os_str()))
                {
                    out.push(p);
                }
            }
        }
        out
    }

    /// `sr_runtime.exe` from the SRanipal registry key, if it exists.
    pub fn sranipal_runtime_exe() -> Option<PathBuf> {
        [
            reg::Root::LocalMachine64,
            reg::Root::LocalMachine32,
            reg::Root::CurrentUser,
        ]
        .into_iter()
        .find_map(|root| reg::string(root, r"SOFTWARE\VIVE\SRWorks\SRanipal", "ModuleFileName"))
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    }

    /// Install folders of programs whose uninstall entry's display name
    /// contains one of `names` (case-insensitive).
    pub fn installed(names: &[&str]) -> Vec<PathBuf> {
        reg::uninstall_entries()
            .into_iter()
            .filter(|(name, _)| {
                let n = name.to_ascii_lowercase();
                names.iter().any(|w| n.contains(&w.to_ascii_lowercase()))
            })
            .map(|(_, at)| PathBuf::from(at))
            .filter(|p| p.is_dir())
            .collect()
    }

    #[cfg(windows)]
    pub type Proc = unsafe extern "system" fn() -> isize;

    /// Load a DLL, resolving its own dependencies from its folder (no
    /// process-wide `SetDllDirectory`).
    #[cfg(windows)]
    pub fn load(path: &Path) -> Result<windows::Win32::Foundation::HMODULE, String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::System::LibraryLoader::{
            LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated absolute path that lives
        // across the call. Loading runs the DLL's initialisers: this is
        // the user's own installed HTC DLL, the documented way to use it.
        unsafe {
            LoadLibraryExW(
                PCWSTR(wide.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        }
        .map_err(|e| format!("loading {}: {e}", path.display()))
    }

    /// An export's address.
    #[cfg(windows)]
    pub fn symbol(m: windows::Win32::Foundation::HMODULE, name: &str) -> Option<Proc> {
        let c = std::ffi::CString::new(name).ok()?;
        // SAFETY: `m` is a loaded module and `c` a NUL-terminated name.
        unsafe {
            windows::Win32::System::LibraryLoader::GetProcAddress(
                m,
                windows::core::PCSTR(c.as_ptr().cast()),
            )
        }
    }

    /// A file's version resource (`FileVersion`), as 4 numbers.
    #[cfg(windows)]
    pub fn file_version(path: &Path) -> Option<[u16; 4]> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is NUL-terminated; the buffer is sized as the API
        // reports; VerQueryValueW returns a pointer into that buffer,
        // checked for size before reading the fixed-info struct.
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
            if size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            GetFileVersionInfoW(PCWSTR(wide.as_ptr()), 0, size, buf.as_mut_ptr().cast()).ok()?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            if !VerQueryValueW(buf.as_ptr().cast(), w!("\\"), &mut p, &mut len).as_bool()
                || p.is_null()
                || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
            {
                return None;
            }
            let fi = std::ptr::read_unaligned(p as *const VS_FIXEDFILEINFO);
            let (ms, ls) = (fi.dwFileVersionMS, fi.dwFileVersionLS);
            Some([(ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16])
        }
    }

    #[cfg(not(windows))]
    pub fn file_version(_: &Path) -> Option<[u16; 4]> {
        None
    }

    pub mod reg {
        #[derive(Clone, Copy, Debug)]
        pub enum Root {
            LocalMachine64,
            LocalMachine32,
            CurrentUser,
        }

        /// A `REG_SZ` (or expandable) value.
        #[cfg(windows)]
        pub fn string(root: Root, subkey: &str, value: &str) -> Option<String> {
            use windows::core::PCWSTR;
            use windows::Win32::System::Registry::{
                RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ,
                RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY,
            };
            let (hkey, view) = match root {
                Root::LocalMachine64 => (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6464KEY),
                Root::LocalMachine32 => (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6432KEY),
                Root::CurrentUser => (HKEY_CURRENT_USER, Default::default()),
            };
            let sub: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
            let val: Vec<u16> = value.encode_utf16().chain([0]).collect();
            let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | view;
            let mut bytes = 0u32;
            // SAFETY: NUL-terminated names; the first call asks for the
            // size, the second writes at most `bytes` into `buf`.
            unsafe {
                RegGetValueW(
                    hkey,
                    PCWSTR(sub.as_ptr()),
                    PCWSTR(val.as_ptr()),
                    flags,
                    None,
                    None,
                    Some(&mut bytes),
                )
                .ok()?;
                let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
                bytes = (buf.len() * 2) as u32;
                RegGetValueW(
                    hkey,
                    PCWSTR(sub.as_ptr()),
                    PCWSTR(val.as_ptr()),
                    flags,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
                .ok()?;
                let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some(String::from_utf16_lossy(&buf[..n])).filter(|s| !s.is_empty())
            }
        }

        /// (DisplayName, InstallLocation) of every uninstall entry, both
        /// registry views and the current user.
        #[cfg(windows)]
        pub fn uninstall_entries() -> Vec<(String, String)> {
            use windows::core::{PCWSTR, PWSTR};
            use windows::Win32::System::Registry::{
                RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
                HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
            };
            const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
            let mut out = Vec::new();
            for (hkey, view, root) in [
                (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, Root::LocalMachine64),
                (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, Root::LocalMachine32),
                (HKEY_CURRENT_USER, Default::default(), Root::CurrentUser),
            ] {
                let sub: Vec<u16> = UNINSTALL.encode_utf16().chain([0]).collect();
                let mut key = HKEY::default();
                let mut names = Vec::new();
                // SAFETY: the key is opened read-only, enumerated with a
                // buffer whose length is passed in, and closed.
                unsafe {
                    if RegOpenKeyExW(hkey, PCWSTR(sub.as_ptr()), 0, KEY_READ | view, &mut key)
                        .is_err()
                    {
                        continue;
                    }
                    for i in 0..4096u32 {
                        let mut buf = [0u16; 256];
                        let mut len = buf.len() as u32;
                        if RegEnumKeyExW(
                            key,
                            i,
                            PWSTR(buf.as_mut_ptr()),
                            &mut len,
                            None,
                            PWSTR::null(),
                            None,
                            None,
                        )
                        .is_err()
                        {
                            break;
                        }
                        names.push(String::from_utf16_lossy(&buf[..len as usize]));
                    }
                    let _ = RegCloseKey(key);
                }
                for n in names {
                    let path = format!(r"{UNINSTALL}\{n}");
                    if let (Some(name), Some(at)) = (
                        string(root, &path, "DisplayName"),
                        string(root, &path, "InstallLocation"),
                    ) {
                        out.push((name, at));
                    }
                }
            }
            out
        }

        #[cfg(not(windows))]
        pub fn string(_: Root, _: &str, _: &str) -> Option<String> {
            None
        }

        #[cfg(not(windows))]
        pub fn uninstall_entries() -> Vec<(String, String)> {
            Vec::new()
        }
    }
}

// The vendor DLLs these load are Windows-only; so are the tests.
#[cfg(all(test, windows))]
pub(crate) mod tests {
    use super::find::*;
    use super::*;
    use rsf_core::sranipal::LIP_NOT_SUPPORT;

    /// A fresh, empty temp folder (removed on drop).
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> TempDir {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "rsft-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }

        pub fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"not a real dll").unwrap();
            p
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn search_is_case_insensitive_and_depth_bounded() {
        let d = TempDir::new("search");
        let a = d.file(r"a\sranipal.DLL");
        d.file(r"a\b\c\d\SRanipal.dll");
        assert_eq!(search(&d.0, DLL_NAME, 1), vec![a.clone()]);
        assert_eq!(search(&d.0, DLL_NAME, 4).len(), 2);
        assert!(search(&d.0.join("missing"), DLL_NAME, 4).is_empty());
    }

    #[test]
    fn vrcfts_new_and_old_clients_follow_the_runtime_version() {
        let d = TempDir::new("pick");
        let new = d.file(r"CustomLibs\guid\ModuleLibs\New\SRanipal.dll");
        let old = d.file(r"CustomLibs\guid\ModuleLibs\Old\SRanipal.dll");
        let places = |v| Places {
            runtime_version: v,
            apps: vec![d.0.join("CustomLibs")],
            ..Places::default()
        };
        assert_eq!(
            sranipal_in(None, &places(Some([1, 3, 6, 8]))),
            Ok(new.clone())
        );
        assert_eq!(sranipal_in(None, &places(Some([1, 3, 2, 0]))), Ok(old));
        assert_eq!(sranipal_in(None, &places(None)), Ok(new));
    }

    #[test]
    fn search_order_user_then_runtime_then_known_then_apps() {
        let d = TempDir::new("order");
        let rt = d.file(r"runtime\SRanipal.dll");
        let known = d.file(r"vive\SRanipal.dll");
        let app = d.file(r"vrcft\x\SRanipal.dll");
        let user = d.file(r"mine\deep\SRanipal.dll");
        let mut p = Places {
            runtime_dir: Some(d.0.join("runtime")),
            known: vec![d.0.join("vive")],
            apps: vec![d.0.join("vrcft")],
            ..Places::default()
        };
        assert_eq!(sranipal_in(Some(&d.0.join("mine")), &p), Ok(user.clone()));
        assert_eq!(sranipal_in(Some(&user), &p), Ok(user));
        assert_eq!(
            sranipal_in(Some(&d.0.join("vive\\nothing")), &p),
            Err(Missing::UserPathEmpty(d.0.join("vive\\nothing")))
        );
        assert_eq!(sranipal_in(None, &p), Ok(rt));
        p.runtime_dir = None;
        assert_eq!(sranipal_in(None, &p), Ok(known));
        p.known.clear();
        assert_eq!(sranipal_in(None, &p), Ok(app));
    }

    #[test]
    fn missing_says_whether_the_runtime_is_installed() {
        let d = TempDir::new("missing");
        let mut p = Places {
            known: vec![d.0.join("vive")],
            ..Places::default()
        };
        assert_eq!(sranipal_in(None, &p), Err(Missing::NotInstalled));
        d.file(r"vive\sr_runtime.exe");
        assert_eq!(sranipal_in(None, &p), Err(Missing::DllNotFound));
        p.known.clear();
        p.runtime_dir = Some(d.0.join("vive"));
        assert_eq!(sranipal_in(None, &p), Err(Missing::DllNotFound));
    }

    #[test]
    fn steam_library_folders_are_read() {
        let vdf = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}"#;
        assert_eq!(
            parse_library_folders(vdf),
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary")
            ]
        );
    }

    /// A scripted SDK.
    #[derive(Default)]
    struct Fake {
        init: std::collections::HashMap<i32, Vec<i32>>,
        inits: Vec<i32>,
        releases: Vec<i32>,
        eye_result: i32,
        frame: i32,
        pro_eye: bool,
    }

    impl Api for Fake {
        fn initial(&mut self, kind: i32) -> i32 {
            self.inits.push(kind);
            let q = self.init.entry(kind).or_default();
            if q.len() > 1 {
                q.remove(0)
            } else {
                q.first().copied().unwrap_or(WORK)
            }
        }
        fn release(&mut self, kind: i32) -> i32 {
            self.releases.push(kind);
            WORK
        }
        fn eye(&mut self, d: &mut EyeDataV2) -> i32 {
            d.frame_sequence = self.frame;
            self.eye_result
        }
        fn lip(&mut self, w: &mut [f32; BLEND_SHAPES]) -> i32 {
            w[0] = 0.5;
            WORK
        }
        fn pro_eye(&mut self) -> bool {
            self.pro_eye
        }
    }

    #[test]
    fn init_retries_are_capped_even_for_1051() {
        let mut api = Fake::default();
        api.init.insert(ANIPAL_TYPE_EYE_V2, vec![LIP_NOT_SUPPORT]);
        api.init.insert(ANIPAL_TYPE_LIP_V2, vec![LIP_NOT_SUPPORT]);
        let shared = Shared::default();
        let mut s = Session::new();
        let t0 = Instant::now();
        // Far more ticks than tries, spaced past the retry interval.
        for i in 0..100u32 {
            s.tick(&mut api, t0 + INIT_RETRY * i, &shared);
        }
        let eye_tries = api
            .inits
            .iter()
            .filter(|k| **k == ANIPAL_TYPE_EYE_V2)
            .count();
        assert_eq!(eye_tries, INIT_TRIES as usize);
        assert!(s.eye.gave_up() && s.lip.gave_up());
        let p = lock(&shared).problem.clone().unwrap();
        assert!(p.contains("gave up") && p.contains("1051"), "{p}");
        // Retries wait for the interval.
        let mut api = Fake::default();
        api.init.insert(ANIPAL_TYPE_EYE_V2, vec![1023]);
        let mut s = Session::new();
        s.tick(&mut api, t0, &shared);
        s.tick(&mut api, t0 + Duration::from_millis(10), &shared);
        assert_eq!(
            api.inits
                .iter()
                .filter(|k| **k == ANIPAL_TYPE_EYE_V2)
                .count(),
            1
        );
    }

    #[test]
    fn frames_flow_only_when_new_and_reach_poll() {
        let mut api = Fake {
            pro_eye: true,
            frame: 1,
            ..Fake::default()
        };
        // Lip fails (a Pro Eye has no facial tracker): no problem shown.
        api.init.insert(ANIPAL_TYPE_LIP_V2, vec![1023]);
        let shared = Shared::default();
        let mut s = Session::new();
        let t0 = Instant::now();
        s.tick(&mut api, t0, &shared);
        assert_eq!(lock(&shared).eye_seq, 1);
        s.tick(&mut api, t0, &shared);
        assert_eq!(lock(&shared).eye_seq, 1, "same frame not republished");
        api.frame = 2;
        s.tick(&mut api, t0, &shared);
        assert_eq!(lock(&shared).eye_seq, 2);
        assert!(lock(&shared).problem.is_none());

        let mut src = SRanipal {
            shared: shared.clone(),
            stop: Arc::new(AtomicBool::new(true)),
            eye_seen: 0,
            lip_seen: 0,
            last_data: None,
        };
        let mut t = Tracking::default();
        assert!(src.poll(&mut t, 1.0).eyes);
        assert!(!src.poll(&mut t, 1.1).any(), "nothing new");
        assert_eq!(src.last_data, Some(1.0));
    }

    #[test]
    fn failing_reads_restart_the_tracker() {
        let mut api = Fake::default();
        let shared = Shared::default();
        let mut s = Session::new();
        let t0 = Instant::now();
        s.tick(&mut api, t0, &shared);
        assert!(s.eye.working);
        api.eye_result = 1036;
        for _ in 0..READ_FAILS_BEFORE_REINIT {
            s.tick(&mut api, t0, &shared);
        }
        assert!(!s.eye.working);
        assert_eq!(api.releases, vec![ANIPAL_TYPE_EYE_V2]);
        api.eye_result = WORK;
        s.tick(&mut api, t0 + INIT_RETRY, &shared);
        assert!(s.eye.working, "re-inited after the interval");
        s.release(&mut api);
        assert!(api.releases.contains(&ANIPAL_TYPE_LIP_V2));
    }

    #[test]
    fn a_missing_dll_is_reported() {
        let d = TempDir::new("nodll");
        let s = SRanipal::new(Some(d.0.clone()));
        let t0 = Instant::now();
        while s.problem().is_none() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(s.problem().unwrap().contains("no SRanipal.dll"));
    }

    #[test]
    fn a_dll_that_isnt_one_fails_to_load_cleanly() {
        let d = TempDir::new("baddll");
        let f = d.file("SRanipal.dll");
        let s = SRanipal::new(Some(f));
        let t0 = Instant::now();
        while s.problem().is_none() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            s.problem().unwrap().contains("loading"),
            "{:?}",
            s.problem()
        );
    }
}
