//! PlayStation VR2 through PSVR2 Toolkit: finds and loads the user's own
//! `psvr2_toolkit_capi.dll` and polls its gaze state; falls back to the
//! toolkit's legacy IPC server (TCP 127.0.0.1:3364) when the C API isn't
//! there. Conversion and layouts: [`rsf_core::psvr2`].
//!
//! Licence note: PSVR2 Toolkit is MIT, but its README says its eye data
//! "must not be used in commercial environments and/or for commercial
//! purposes". Fine for the free RSFaceTracking; a paid Steam release has
//! to revisit this source.
//!
//! The DLL is never unloaded: it owns shared-memory handles and IPC
//! objects, and unloading code another thread might still be in is the
//! classic way to crash. `psvr2_toolkit_deinit` releases our slot.

// Wired into engine.rs by the integrator.
#![allow(dead_code)]

use rsf_core::psvr2::{ipc, GazeStatus, Psvr2 as Convert, MAGIC};
use rsf_core::tracking::{Touched, Tracking};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The file PSVR2 Toolkit's driver writes into the temp folder
/// (`GetTempPathA`), holding the directory of its C API DLL.
pub const PATH_FILE: &str = "psvr2tk_capi_path.txt";
pub const DLL_NAME: &str = "psvr2_toolkit_capi.dll";

/// How often a missing toolkit is looked for again.
const RETRY_S: f64 = 2.0;
/// No new sample for this long: tell the user why.
const QUIET_S: f64 = 1.0;
/// Legacy IPC: request period (the VRCFaceTracking module's 8 ms).
const IPC_REQUEST_S: f64 = 0.008;
/// Legacy IPC: no reply for this long drops the connection.
const IPC_TIMEOUT_S: f64 = 3.0;

/// Where the toolkit says its C API is: the first line of
/// `<temp>\psvr2tk_capi_path.txt` + `psvr2_toolkit_capi.dll`.
pub fn find_capi(temp_dir: &Path) -> Result<PathBuf, String> {
    let file = temp_dir.join(PATH_FILE);
    let bytes = std::fs::read(&file).map_err(|_| {
        "PS VR2: PSVR2 Toolkit isn't installed (or SteamVR hasn't run it yet)".to_string()
    })?;
    // Written with a narrow ofstream (ANSI); paths are ASCII in practice.
    let text = String::from_utf8_lossy(&bytes);
    let line = text
        .trim_start_matches('\u{feff}')
        .lines()
        .next()
        .unwrap_or("")
        .trim();
    if line.is_empty() {
        return Err(format!("PS VR2: {} is empty", file.display()));
    }
    let dll = Path::new(line).join(DLL_NAME);
    if !dll.is_file() {
        return Err(format!(
            "PS VR2: PSVR2 Toolkit's {DLL_NAME} isn't at {} (reinstall the toolkit?)",
            dll.display()
        ));
    }
    Ok(dll)
}

/// PS VR2 eye tracking source.
pub struct Psvr2 {
    temp_dir: PathBuf,
    ipc_addr: SocketAddr,
    capi: Option<Capi>,
    ipc: Option<Ipc>,
    convert: Convert,
    status: Box<GazeStatus>,
    problem: Option<String>,
    retry_at: f64,
    last_sample: f64,
}

impl Psvr2 {
    /// Looks in the user's temp folder (where the toolkit's driver
    /// writes its path file) and on the toolkit's IPC port.
    pub fn new() -> Psvr2 {
        Psvr2::with(
            std::env::temp_dir(),
            SocketAddr::from((Ipv4Addr::LOCALHOST, ipc::PORT)),
        )
    }

    /// Same, with the temp folder and IPC address given (tests).
    pub fn with(temp_dir: PathBuf, ipc_addr: SocketAddr) -> Psvr2 {
        Psvr2 {
            temp_dir,
            ipc_addr,
            capi: None,
            ipc: None,
            convert: Convert::default(),
            status: Box::default(),
            problem: None,
            retry_at: f64::NEG_INFINITY,
            last_sample: 0.0,
        }
    }

    /// Why there's no data, if there isn't: not installed, driver not
    /// running, no eye data, load / init failures.
    pub fn problem(&self) -> Option<String> {
        self.problem.clone()
    }

    /// Never blocks: the C API is asked with a zero timeout, the IPC
    /// socket is non-blocking.
    pub fn poll(&mut self, t: &mut Tracking, now: f64) -> Touched {
        if self.capi.is_none() && self.ipc.is_none() {
            if now < self.retry_at {
                return Touched::default();
            }
            self.retry_at = now + RETRY_S;
            self.connect(now);
        }
        if let Some(c) = &mut self.capi {
            let s = &mut *self.status;
            if c.gaze_status(s) && s.magic == MAGIC {
                self.last_sample = now;
                self.problem = None;
                return self.convert.apply_status(t, s);
            }
            if now - self.last_sample > QUIET_S {
                self.problem = Some(if c.driver_active() {
                    "PS VR2: no eye data (is eye tracking on in PSVR2 Toolkit?)".into()
                } else {
                    "PS VR2: the PS VR2 driver isn't running (start SteamVR with the headset)"
                        .into()
                });
            }
            return Touched::default();
        }
        let mut touched = Touched::default();
        if let Some(i) = &mut self.ipc {
            match i.poll(&mut self.convert, t, now) {
                Ok(got) => {
                    if got.any() {
                        self.last_sample = now;
                        self.problem = None;
                    }
                    touched = got;
                }
                Err(e) => {
                    tracing::info!("PS VR2 IPC: {e}");
                    self.problem = Some(format!("PS VR2: {e}"));
                    self.ipc = None;
                    self.retry_at = now + RETRY_S;
                }
            }
        }
        touched
    }

    fn connect(&mut self, now: f64) {
        let capi_err = match find_capi(&self.temp_dir) {
            Ok(path) => match Capi::load(&path) {
                Ok(c) => {
                    tracing::info!("PS VR2: PSVR2 Toolkit C API loaded from {}", path.display());
                    self.capi = Some(c);
                    self.last_sample = now;
                    self.problem = None;
                    return;
                }
                Err(e) => e,
            },
            Err(e) => e,
        };
        // Older toolkits: the legacy IPC server.
        match Ipc::connect(self.ipc_addr, now) {
            Ok(i) => {
                tracing::info!("PS VR2: connected to PSVR2 Toolkit's IPC server");
                self.ipc = Some(i);
                self.last_sample = now;
                self.problem = None;
            }
            Err(_) => {
                if self.problem.as_deref() != Some(capi_err.as_str()) {
                    tracing::info!("{capi_err}");
                }
                self.problem = Some(capi_err);
            }
        }
    }
}

impl Default for Psvr2 {
    fn default() -> Psvr2 {
        Psvr2::new()
    }
}

/// The legacy TCP client (protocol: [`rsf_core::psvr2::ipc`]).
struct Ipc {
    sock: TcpStream,
    reader: ipc::Reader,
    version: u16,
    ready: bool,
    last_request: f64,
    last_reply: f64,
}

impl Ipc {
    fn connect(addr: SocketAddr, now: f64) -> std::io::Result<Ipc> {
        // Localhost: refused at once when nothing listens.
        let mut sock = TcpStream::connect_timeout(&addr, Duration::from_millis(100))?;
        let _ = sock.set_nodelay(true);
        sock.write_all(&ipc::handshake(ipc::VERSION, std::process::id()))?;
        sock.set_nonblocking(true)?;
        Ok(Ipc {
            sock,
            reader: ipc::Reader::default(),
            version: ipc::VERSION,
            ready: false,
            last_request: f64::NEG_INFINITY,
            last_reply: now,
        })
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        // Tiny messages on a local socket: a full send buffer means the
        // server is stuck; drop the request rather than block.
        match self.sock.write(bytes) {
            Ok(n) if n == bytes.len() => Ok(()),
            Ok(_) => Err("IPC server isn't reading".into()),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(format!("IPC connection lost ({e})")),
        }
    }

    fn poll(
        &mut self,
        convert: &mut Convert,
        t: &mut Tracking,
        now: f64,
    ) -> Result<Touched, String> {
        let mut buf = [0u8; 1024];
        loop {
            match self.sock.read(&mut buf) {
                Ok(0) => return Err("PSVR2 Toolkit's IPC server closed the connection".into()),
                Ok(n) => self.reader.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("IPC connection lost ({e})")),
            }
        }
        let mut touched = Touched::default();
        while let Some(m) = self.reader.next_msg()? {
            self.last_reply = now;
            match m {
                ipc::Msg::Handshake { result, version } => match result {
                    ipc::HANDSHAKE_OK => self.ready = true,
                    // Server older than us: speak its version.
                    ipc::HANDSHAKE_OUTDATED if (1..self.version).contains(&version) => {
                        self.version = version;
                        self.send(&ipc::handshake(version, std::process::id()))?;
                    }
                    _ => return Err("PSVR2 Toolkit's IPC server refused the handshake".into()),
                },
                ipc::Msg::Gaze(eyes) => touched |= convert.apply(t, eyes),
                ipc::Msg::Pong | ipc::Msg::Other(_) => {}
            }
        }
        if self.ready && now - self.last_request >= IPC_REQUEST_S {
            self.last_request = now;
            self.send(&ipc::gaze_request())?;
        }
        if now - self.last_reply > IPC_TIMEOUT_S {
            return Err("PSVR2 Toolkit's IPC server stopped answering".into());
        }
        Ok(touched)
    }
}

type InitFn = unsafe extern "C" fn() -> i32;
type DeinitFn = unsafe extern "C" fn();
/// C++ `bool` returns: read as a byte, never as Rust `bool`.
type DriverActiveFn = unsafe extern "C" fn() -> u8;
type GazeStatusFn = unsafe extern "C" fn(*mut GazeStatus, u32) -> u8;

/// The loaded C API (`psvr2tk_capi.h`).
struct Capi {
    deinit: DeinitFn,
    driver_active: DriverActiveFn,
    gaze_status: GazeStatusFn,
}

impl Capi {
    #[cfg(windows)]
    fn load(path: &Path) -> Result<Capi, String> {
        let lib =
            dll::Library::load(path).map_err(|e| format!("PS VR2: can't load {DLL_NAME}: {e}"))?;
        let missing =
            |name: &str| format!("PS VR2: {DLL_NAME} has no {name} (unsupported toolkit version)");
        // SAFETY: the types are the exported signatures from
        // psvr2tk_capi.h (extern "C", x64's single calling convention).
        let (init, deinit, driver_active, gaze_status) = unsafe {
            (
                lib.get::<InitFn>(c"psvr2_toolkit_init")
                    .ok_or_else(|| missing("psvr2_toolkit_init"))?,
                lib.get::<DeinitFn>(c"psvr2_toolkit_deinit")
                    .ok_or_else(|| missing("psvr2_toolkit_deinit"))?,
                lib.get::<DriverActiveFn>(c"psvr2_toolkit_get_driver_active")
                    .ok_or_else(|| missing("psvr2_toolkit_get_driver_active"))?,
                lib.get::<GazeStatusFn>(c"psvr2_toolkit_gaze_status")
                    .ok_or_else(|| missing("psvr2_toolkit_gaze_status"))?,
            )
        };
        // SAFETY: no arguments; opens the toolkit's shared memory and
        // claims a client slot. Returns < 0 on failure.
        let r = unsafe { init() };
        if r < 0 {
            return Err(match r {
                -2 => {
                    "PS VR2: PSVR2 Toolkit has no free client slot (close other eye-tracking apps)"
                        .into()
                }
                -1 => "PS VR2: the PS VR2 driver isn't running (start SteamVR with the headset)"
                    .into(),
                r => format!("PS VR2: PSVR2 Toolkit init failed ({r})"),
            });
        }
        // Kept loaded for the life of the process (see the module docs).
        lib.leak();
        Ok(Capi {
            deinit,
            driver_active,
            gaze_status,
        })
    }

    #[cfg(not(windows))]
    fn load(_: &Path) -> Result<Capi, String> {
        Err("PS VR2: Windows only".into())
    }

    /// A new sample since the last call? `s` is filled either way.
    fn gaze_status(&self, s: &mut GazeStatus) -> bool {
        // SAFETY: `s` is a valid, exclusively borrowed 328-byte
        // hmd2_gaze_status_t (layout asserted in rsf_core::psvr2); a zero
        // timeout returns at once (only the toolkit's own mutex is taken).
        unsafe { (self.gaze_status)(s, 0) != 0 }
    }

    fn driver_active(&self) -> bool {
        // SAFETY: no arguments; only checks the driver's mutex.
        unsafe { (self.driver_active)() != 0 }
    }
}

impl Drop for Capi {
    fn drop(&mut self) {
        // SAFETY: init succeeded; releases our client slot.
        unsafe { (self.deinit)() }
    }
}

/// Runtime DLL loading.
#[cfg(windows)]
pub(crate) mod dll {
    use std::ffi::CStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
    };

    pub struct Library(HMODULE);

    impl Library {
        /// Loads `path` with its own folder searched first for its
        /// dependencies (what the toolkit's own loader does).
        pub fn load(path: &Path) -> Result<Library, String> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            // SAFETY: `wide` is NUL-terminated and outlives the call.
            unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }
                .map(Library)
                .map_err(|e| e.message().to_string())
        }

        /// An export, as `F`.
        ///
        /// # Safety
        /// `F` must be an `unsafe extern "C" fn` type matching the export.
        pub unsafe fn get<F: Copy>(&self, name: &CStr) -> Option<F> {
            assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<usize>());
            let p = GetProcAddress(self.0, PCSTR(name.as_ptr() as *const u8))?;
            Some(std::mem::transmute_copy(&p))
        }

        /// Keep it loaded for good.
        pub fn leak(self) {
            std::mem::forget(self);
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: only reached before any export was used (load
            // failures); a library in use is leaked instead.
            unsafe {
                let _ = FreeLibrary(self.0);
            }
        }
    }
}

// The vendor DLLs these load are Windows-only; so are the tests.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rsft-psvr2-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_path_file_points_at_the_dll() {
        let tmp = temp("find");
        assert!(find_capi(&tmp).unwrap_err().contains("isn't installed"));
        let bin = tmp.join("driver dir");
        std::fs::create_dir_all(&bin).unwrap();
        // The toolkit writes no newline; tolerate CRLF and a BOM anyway.
        std::fs::write(
            tmp.join(PATH_FILE),
            format!("\u{feff}{}\r\njunk", bin.display()),
        )
        .unwrap();
        assert!(find_capi(&tmp).unwrap_err().contains("isn't at"));
        std::fs::write(bin.join(DLL_NAME), b"x").unwrap();
        assert_eq!(find_capi(&tmp).unwrap(), bin.join(DLL_NAME));
        std::fs::write(tmp.join(PATH_FILE), "  \n").unwrap();
        assert!(find_capi(&tmp).unwrap_err().contains("empty"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// An address nothing listens on.
    fn dead_addr() -> SocketAddr {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.local_addr().unwrap()
    }

    #[test]
    fn a_broken_dll_is_a_problem_not_a_crash() {
        let tmp = temp("broken");
        std::fs::write(tmp.join(PATH_FILE), tmp.display().to_string()).unwrap();
        std::fs::write(tmp.join(DLL_NAME), b"MZ not really a DLL").unwrap();
        let mut p = Psvr2::with(tmp.clone(), dead_addr());
        let mut t = Tracking::default();
        assert!(!p.poll(&mut t, 0.0).any());
        let e = p.problem().unwrap();
        assert!(e.contains("can't load"), "{e}");
        assert_eq!(t, Tracking::default());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn nothing_installed_says_so() {
        let tmp = temp("none");
        let mut p = Psvr2::with(tmp.clone(), dead_addr());
        let mut t = Tracking::default();
        assert!(!p.poll(&mut t, 0.0).any());
        assert!(p.problem().unwrap().contains("isn't installed"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn eye_v2(dir: [f32; 3], pupil: f32, blink: bool) -> Vec<u8> {
        let mut b = vec![1u8];
        b.extend([0.0f32; 3].iter().flat_map(|f| f.to_le_bytes()));
        b.push(1);
        b.extend(dir.iter().flat_map(|f| f.to_le_bytes()));
        b.push(1);
        b.extend(pupil.to_le_bytes());
        b.extend([1, blink as u8, 1]);
        b.extend((if blink { 0.0f32 } else { 1.0 }).to_le_bytes());
        b
    }

    /// A fake v2 legacy server: answers a v3 handshake with "outdated,
    /// speak 2", then gaze requests with a fixed reply.
    #[test]
    fn legacy_ipc_falls_back_to_the_servers_version() {
        let tmp = temp("ipc");
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = l.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut seen = Vec::new();
            let mut header = [0u8; 8];
            let mut requests = 0;
            while requests < 3 {
                if s.read_exact(&mut header).is_err() {
                    break;
                }
                let kind = u16::from_le_bytes([header[0], header[1]]);
                let len = i32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
                let mut data = vec![0u8; len];
                if s.read_exact(&mut data).is_err() {
                    break;
                }
                match kind {
                    ipc::CMD_HANDSHAKE => {
                        let v = u16::from_le_bytes([data[0], data[1]]);
                        seen.push(v);
                        let r = if v > 2 {
                            ipc::HANDSHAKE_OUTDATED
                        } else {
                            ipc::HANDSHAKE_OK
                        };
                        let _ =
                            s.write_all(&ipc::message(ipc::CMD_HANDSHAKE_RESULT, &[r, 0, 2, 0]));
                    }
                    ipc::CMD_GAZE_REQUEST => {
                        requests += 1;
                        let mut d = eye_v2([0.2, 0.1, 0.97], 3.0, false);
                        d.extend(eye_v2([-0.2, 0.1, 0.97], 3.5, false));
                        let _ = s.write_all(&ipc::message(ipc::CMD_GAZE_RESULT, &d));
                    }
                    _ => {}
                }
            }
            seen
        });
        let mut p = Psvr2::with(tmp.clone(), addr);
        let mut t = Tracking::default();
        let mut got = Touched::default();
        let mut now = 0.0;
        for _ in 0..400 {
            got |= p.poll(&mut t, now);
            if t.right.pupil_mm == 3.5 {
                break;
            }
            now += 0.01;
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(got.eyes, "{:?}", p.problem());
        assert_eq!(t.left.gaze, [-0.2, 0.1], "x flipped");
        assert_eq!(t.right.gaze, [0.2, 0.1]);
        assert_eq!((t.left.pupil_mm, t.right.pupil_mm), (3.0, 3.5));
        assert!(t.left.openness > 0.0, "open values flow through the filter");
        assert_eq!(p.problem(), None);
        drop(p);
        assert_eq!(
            server.join().unwrap(),
            vec![3, 2],
            "retried with the server's version"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
