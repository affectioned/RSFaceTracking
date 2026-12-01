//! Varjo (Aero, VR-3 / XR-3, XR-4): loads the user's own `VarjoLib.dll`
//! (the Varjo Native SDK's client library; it finds Varjo Base's
//! `VarjoRuntime.dll` through the registry itself), opens a session,
//! starts gaze at 100 Hz and polls `varjo_GetGazeData`. No Varjo binary
//! is bundled. Conversion and layouts: [`rsf_core::varjo`].
//!
//! Where `VarjoLib.dll` is looked for, in order:
//! 1. the path the user set (passed to [`Varjo::new`]);
//! 2. next to `rsfacetracking.exe`, then `%APPDATA%\RSFaceTracking\`;
//! 3. Varjo Base's install folder (`HKLM`/`HKCU\SOFTWARE\Varjo\Runtime`,
//!    `InstallDir`, then `C:\Program Files\Varjo`), two levels deep.
//!
//! `VarjoRuntime.dll` itself can't be used: its session entry point
//! (`varjo_CreateAndInitSession`) is undocumented.
//!
//! The library is never unloaded (Varjo's client may keep threads).

// Wired into engine.rs by the integrator.
#![allow(dead_code)]

use rsf_core::tracking::{Touched, Tracking};
use rsf_core::varjo::{self, EyeMeasurements, Gaze, GazeParameters, Varjo as Convert};
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};

pub const DLL_NAME: &str = "VarjoLib.dll";

/// How often a missing library / Varjo Base is looked for again.
const RETRY_S: f64 = 2.0;
/// No new frame for this long: tell the user why.
const QUIET_S: f64 = 1.0;
/// `varjo_GetGazeData` failing this long: restart the session (the
/// VRCFaceTracking module waits ~1 s after a failure too).
const FAIL_RESET_S: f64 = 1.0;

/// Folders searched for `VarjoLib.dll` after the user's own path.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(d);
    }
    dirs.push(crate::settings::Settings::dir());
    #[cfg(windows)]
    dirs.extend(registry::install_dirs());
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    dirs.push(pf.join("Varjo"));
    dirs.dedup();
    dirs
}

/// The user's path if set (and there), else the first `VarjoLib.dll` in
/// `dirs`, each searched up to two folder levels down.
pub fn find_lib(user: Option<&Path>, dirs: &[PathBuf]) -> Result<PathBuf, String> {
    if let Some(p) = user {
        let p = if p.is_dir() {
            p.join(DLL_NAME)
        } else {
            p.to_path_buf()
        };
        return if p.is_file() {
            Ok(p)
        } else {
            Err(format!("Varjo: {} not found", p.display()))
        };
    }
    for d in dirs {
        if let Some(p) = search(d, 2) {
            return Ok(p);
        }
    }
    Err(format!(
        "Varjo: {DLL_NAME} not found (copy it from the Varjo Native SDK's bin folder into {})",
        crate::settings::Settings::dir().display()
    ))
}

fn search(dir: &Path, depth: u32) -> Option<PathBuf> {
    let p = dir.join(DLL_NAME);
    if p.is_file() {
        return Some(p);
    }
    if depth == 0 {
        return None;
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    subs.sort();
    subs.iter().find_map(|s| search(s, depth - 1))
}

/// Varjo eye tracking source.
pub struct Varjo {
    user_path: Option<PathBuf>,
    api: Option<Api>,
    session: Option<Session>,
    convert: Convert,
    problem: Option<String>,
    retry_at: f64,
    last_frame: Option<i64>,
    last_sample: f64,
    failing_since: Option<f64>,
    /// "AERO", "XR-3", … once a session is up.
    pub headset: Option<String>,
}

impl Varjo {
    /// `lib_path`: a `VarjoLib.dll` (or its folder) the user picked;
    /// `None` searches [`search_dirs`].
    pub fn new(lib_path: Option<PathBuf>) -> Varjo {
        Varjo {
            user_path: lib_path,
            api: None,
            session: None,
            convert: Convert::default(),
            problem: None,
            retry_at: f64::NEG_INFINITY,
            last_frame: None,
            last_sample: 0.0,
            failing_since: None,
            headset: None,
        }
    }

    /// Why there's no data, if there isn't: library missing, Varjo Base
    /// not running / no headset, eye tracking not allowed, init failed.
    pub fn problem(&self) -> Option<String> {
        self.problem.clone()
    }

    /// Never blocks on a missing runtime: `varjo_IsAvailable` is checked
    /// before a session is opened, every 2 s.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        if self.session.is_none() {
            if now < self.retry_at {
                return Touched::default();
            }
            self.retry_at = now + RETRY_S;
            if let Err(e) = self.open() {
                if self.problem.as_deref() != Some(e.as_str()) {
                    tracing::info!("{e}");
                }
                self.problem = Some(e);
                return Touched::default();
            }
            self.last_sample = now;
        }
        let (Some(api), Some(session)) = (&self.api, &self.session) else {
            return Touched::default();
        };
        let mut g = Gaze::default();
        let mut m = EyeMeasurements::default();
        // SAFETY: valid session from varjo_SessionInit; both out-pointers
        // are exclusively borrowed structs with the header's layouts
        // (sizes asserted in rsf_core::varjo).
        let ok = unsafe { (api.get_gaze_data)(session.ptr, &mut g, &mut m) } != 0;
        if !ok {
            // SAFETY: valid session.
            let err = unsafe { (api.get_error)(session.ptr) };
            let since = *self.failing_since.get_or_insert(now);
            if now - since > FAIL_RESET_S {
                self.problem = Some(api.describe(err, "no gaze data"));
                self.close(now);
            }
            return Touched::default();
        }
        self.failing_since = None;
        if self.last_frame == Some(g.frame_number) {
            if now - self.last_sample > QUIET_S {
                self.problem = Some("Varjo: no new eye data (is the headset on?)".into());
            }
            return Touched::default();
        }
        self.last_frame = Some(g.frame_number);
        self.last_sample = now;
        self.problem = None;
        self.convert.apply(t, &g, &m)
    }

    fn open(&mut self) -> Result<(), String> {
        if self.api.is_none() {
            let path = find_lib(self.user_path.as_deref(), &search_dirs())?;
            let api = Api::load(&path)?;
            tracing::info!("Varjo: {} loaded ({})", path.display(), api.version());
            self.api = Some(api);
        }
        let api = self.api.as_ref().expect("loaded above");
        // SAFETY: no arguments; checks for Varjo Base and a headset.
        if unsafe { (api.is_available)() } == 0 {
            return Err("Varjo: Varjo Base isn't running or no Varjo headset is connected".into());
        }
        // SAFETY: no arguments; NULL on failure.
        let s = unsafe { (api.session_init)() };
        if s.is_null() {
            return Err("Varjo: couldn't open a Varjo session".into());
        }
        let session = Session {
            ptr: s,
            shutdown: api.session_shutdown,
        };
        // SAFETY (this block): `s` is a live session, shut down by
        // `Session`'s Drop on every early return.
        unsafe {
            if (api.is_gaze_allowed)(s) == 0 {
                return Err("Varjo: turn on \"Allow eye tracking\" in Varjo Base (System)".into());
            }
            // Pointers into 'static C strings, valid for the call.
            let mut params = [GazeParameters {
                key: varjo::PARAM_OUTPUT_FREQUENCY.as_ptr(),
                value: varjo::PARAM_100HZ.as_ptr(),
            }];
            (api.gaze_init_with_parameters)(s, params.as_mut_ptr(), params.len() as i32);
            let err = (api.get_error)(s);
            if err != 0 {
                return Err(api.describe(err, "eye tracking didn't start"));
            }
            (api.sync_properties)(s);
            self.headset = api.product_name(s);
        }
        tracing::info!(
            "Varjo: eye tracking started ({})",
            self.headset.as_deref().unwrap_or("unknown headset")
        );
        self.session = Some(session);
        self.last_frame = None;
        self.failing_since = None;
        Ok(())
    }

    fn close(&mut self, now: f64) {
        self.session = None; // shuts it down
        self.retry_at = now + RETRY_S;
    }
}

impl Drop for Varjo {
    fn drop(&mut self) {
        self.close(0.0);
    }
}

/// A live `varjo_Session*`, shut down when dropped. Only used from the
/// thread that owns the source, one call at a time.
struct Session {
    ptr: *mut c_void,
    shutdown: SessionShutDownFn,
}

// SAFETY: the session is only touched through `&mut Varjo`, so never from
// two threads at once; nothing in Varjo's API ties a session to the
// thread that created it.
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: `ptr` came from varjo_SessionInit and is never used
        // after this.
        unsafe { (self.shutdown)(self.ptr) };
    }
}

type Sess = *mut c_void;
type IsAvailableFn = unsafe extern "C" fn() -> i32;
type GetVersionStringFn = unsafe extern "C" fn() -> *const c_char;
type SessionInitFn = unsafe extern "C" fn() -> Sess;
type SessionShutDownFn = unsafe extern "C" fn(Sess);
type GetErrorFn = unsafe extern "C" fn(Sess) -> i64;
type GetErrorDescFn = unsafe extern "C" fn(i64) -> *const c_char;
type GazeInitWithParametersFn = unsafe extern "C" fn(Sess, *mut GazeParameters, i32);
type IsGazeAllowedFn = unsafe extern "C" fn(Sess) -> i32;
type GetGazeDataFn = unsafe extern "C" fn(Sess, *mut Gaze, *mut EyeMeasurements) -> i32;
type SyncPropertiesFn = unsafe extern "C" fn(Sess);
type GetPropertyStringSizeFn = unsafe extern "C" fn(Sess, i64) -> u32;
type GetPropertyStringFn = unsafe extern "C" fn(Sess, i64, *mut c_char, u32);

/// The `Varjo.h` functions used (signatures from the published header).
struct Api {
    is_available: IsAvailableFn,
    version_string: Option<GetVersionStringFn>,
    session_init: SessionInitFn,
    session_shutdown: SessionShutDownFn,
    get_error: GetErrorFn,
    get_error_desc: Option<GetErrorDescFn>,
    gaze_init_with_parameters: GazeInitWithParametersFn,
    is_gaze_allowed: IsGazeAllowedFn,
    get_gaze_data: GetGazeDataFn,
    sync_properties: SyncPropertiesFn,
    property_string_size: Option<GetPropertyStringSizeFn>,
    property_string: Option<GetPropertyStringFn>,
}

impl Api {
    #[cfg(windows)]
    fn load(path: &Path) -> Result<Api, String> {
        use crate::psvr2_io::dll::Library;
        let lib = Library::load(path)
            .map_err(|e| format!("Varjo: can't load {}: {e}", path.display()))?;
        let missing = |n: &str| {
            format!("Varjo: {DLL_NAME} has no {n} (too old: needs Varjo SDK 3.x or newer)")
        };
        macro_rules! need {
            ($t:ty, $n:literal) => {
                // SAFETY: `$t` is the export's signature from Varjo.h
                // (extern "C"; x64 has one calling convention).
                unsafe { lib.get::<$t>($n) }.ok_or_else(|| missing($n.to_str().unwrap_or("?")))?
            };
        }
        macro_rules! want {
            ($t:ty, $n:literal) => {
                // SAFETY: as above.
                unsafe { lib.get::<$t>($n) }
            };
        }
        let api = Api {
            is_available: need!(IsAvailableFn, c"varjo_IsAvailable"),
            version_string: want!(GetVersionStringFn, c"varjo_GetVersionString"),
            session_init: need!(SessionInitFn, c"varjo_SessionInit"),
            session_shutdown: need!(SessionShutDownFn, c"varjo_SessionShutDown"),
            get_error: need!(GetErrorFn, c"varjo_GetError"),
            get_error_desc: want!(GetErrorDescFn, c"varjo_GetErrorDesc"),
            gaze_init_with_parameters: need!(
                GazeInitWithParametersFn,
                c"varjo_GazeInitWithParameters"
            ),
            is_gaze_allowed: need!(IsGazeAllowedFn, c"varjo_IsGazeAllowed"),
            get_gaze_data: need!(GetGazeDataFn, c"varjo_GetGazeData"),
            sync_properties: need!(SyncPropertiesFn, c"varjo_SyncProperties"),
            property_string_size: want!(GetPropertyStringSizeFn, c"varjo_GetPropertyStringSize"),
            property_string: want!(GetPropertyStringFn, c"varjo_GetPropertyString"),
        };
        // Kept loaded for the life of the process.
        lib.leak();
        Ok(api)
    }

    #[cfg(not(windows))]
    fn load(_: &Path) -> Result<Api, String> {
        Err("Varjo: Windows only".into())
    }

    fn version(&self) -> String {
        let Some(f) = self.version_string else {
            return "unknown version".into();
        };
        // SAFETY: returns a static NUL-terminated string (or NULL).
        unsafe { c_string(f()) }.unwrap_or_else(|| "unknown version".into())
    }

    fn describe(&self, err: i64, what: &str) -> String {
        let hint = match err {
            varjo::ERROR_NO_HMD_CONNECTED => " (no headset connected)",
            varjo::ERROR_GAZE_NOT_ALLOWED => " (turn on \"Allow eye tracking\" in Varjo Base)",
            varjo::ERROR_GAZE_NOT_CONNECTED => " (eye tracker not connected)",
            _ => "",
        };
        let desc = self
            .get_error_desc
            // SAFETY: returns a static NUL-terminated string (or NULL).
            .and_then(|f| unsafe { c_string(f(err)) })
            .unwrap_or_else(|| format!("error {err}"));
        format!("Varjo: {what}: {desc}{hint}")
    }

    /// # Safety
    /// `s` must be a live session.
    unsafe fn product_name(&self, s: Sess) -> Option<String> {
        let (size, get) = (self.property_string_size?, self.property_string?);
        let n = size(s, varjo::PROPERTY_HMD_PRODUCT_NAME).min(256);
        if n == 0 {
            return None;
        }
        let mut buf = vec![0 as c_char; n as usize + 1];
        get(s, varjo::PROPERTY_HMD_PRODUCT_NAME, buf.as_mut_ptr(), n);
        *buf.last_mut()? = 0;
        c_string(buf.as_ptr()).filter(|n| !n.is_empty())
    }
}

/// # Safety
/// `p` is NULL or a NUL-terminated string valid for the call.
unsafe fn c_string(p: *const c_char) -> Option<String> {
    (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
}

#[cfg(windows)]
mod registry {
    use std::path::PathBuf;
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
    };

    /// `SOFTWARE\Varjo\Runtime` `InstallDir` (the value Varjo's client
    /// reads), machine-wide first.
    pub fn install_dirs() -> Vec<PathBuf> {
        [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
            .into_iter()
            .filter_map(read)
            .collect()
    }

    fn read(root: HKEY) -> Option<PathBuf> {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: `buf` is writable for `len` bytes; RRF_RT_REG_SZ makes
        // the result NUL-terminated within it.
        unsafe {
            RegGetValueW(
                root,
                w!(r"SOFTWARE\Varjo\Runtime"),
                w!("InstallDir"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        }
        .ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        (!s.trim().is_empty()).then(|| PathBuf::from(s.trim()))
    }
}

// The vendor DLLs these load are Windows-only; so are the tests.
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rsft-varjo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_library_is_found_two_levels_down() {
        let tmp = temp("find");
        let empty = tmp.join("empty");
        let base = tmp.join("Varjo");
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(base.join("varjo-openxr").join("bin")).unwrap();
        let dirs = vec![empty.clone(), base.clone()];
        assert!(find_lib(None, &dirs).unwrap_err().contains("not found"));
        let deep = base.join("varjo-openxr").join("bin").join(DLL_NAME);
        std::fs::write(&deep, b"x").unwrap();
        assert_eq!(find_lib(None, &dirs).unwrap(), deep);
        // Three levels down is too deep.
        assert!(find_lib(None, std::slice::from_ref(&tmp)).is_err());
        // A shallower copy wins.
        let top = base.join(DLL_NAME);
        std::fs::write(&top, b"x").unwrap();
        assert_eq!(find_lib(None, &dirs).unwrap(), top);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_users_path_wins_and_is_checked() {
        let tmp = temp("user");
        let other = tmp.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(DLL_NAME), b"x").unwrap();
        let mine = tmp.join("mine");
        std::fs::create_dir_all(&mine).unwrap();
        assert!(
            find_lib(Some(&mine), std::slice::from_ref(&other)).is_err(),
            "no fallback past the user's choice"
        );
        std::fs::write(mine.join(DLL_NAME), b"x").unwrap();
        assert_eq!(
            find_lib(Some(&mine), std::slice::from_ref(&other)).unwrap(),
            mine.join(DLL_NAME)
        );
        assert_eq!(
            find_lib(Some(&mine.join(DLL_NAME)), &[]).unwrap(),
            mine.join(DLL_NAME)
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_broken_library_is_a_problem_not_a_crash() {
        let tmp = temp("broken");
        std::fs::write(tmp.join(DLL_NAME), b"MZ not really a DLL").unwrap();
        let mut v = Varjo::new(Some(tmp.clone()));
        let mut t = Tracking::default();
        assert!(!v.poll(&mut t, 0.0).any());
        let e = v.problem().unwrap();
        assert!(e.contains("can't load"), "{e}");
        // Retried later, not every tick.
        assert!(!v.poll(&mut t, 0.5).any());
        assert_eq!(t, Tracking::default());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_missing_library_says_where_to_put_it() {
        let tmp = temp("missing");
        let mut v = Varjo::new(Some(tmp.join("nope").join(DLL_NAME)));
        v.poll(&mut Tracking::default(), 0.0);
        assert!(v.problem().unwrap().contains("not found"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
