//! SteamVR: our dashboard tab (drawn only while it's open), auto-launch
//! with SteamVR, and quitting with it. Runs on its own thread next to the
//! desktop window; both draw and edit the same [`App`]. The bridge and the
//! update check have threads of their own.

use crate::app::{lock, App};
use crate::control::{Control, Ending, Wake};
use crate::gpu::{Gpu, Panel};
use crate::settings::Settings;
use crate::ui::Page;
use anyhow::{Context, Result};
use rsf_openvr::OpenVr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{info, warn};

pub const APP_KEY: &str = "rsfacetracking.overlay";
pub const DASH_KEY: &str = "rsfacetracking.dashboard";
/// VRCFaceTracking's SteamVR app key.
pub const VRCFT_KEY: &str = "benaclejames.vrcft";

const DASH_PX: [u32; 2] = [1600, 900];
const DASH_PPP: f32 = 1.5;
const ICON: &[u8] = include_bytes!("../assets/icon.png");

fn register(vr: &OpenVr, dir: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return warn!("can't find our own exe; no auto-launch");
    };
    let doc = serde_json::json!({
        "source": "builtin",
        "applications": [{
            "app_key": APP_KEY,
            "launch_type": "binary",
            "binary_path_windows": exe.to_string_lossy(),
            "arguments": "",
            "is_dashboard_overlay": true,
            "image_path": dir.join("icon.png").to_string_lossy(),
            "strings": { "en_us": {
                "name": "RSFaceTracking",
                "description": "Eye and face tracking for VRChat"
            } }
        }]
    });
    let path = dir.join("rsfacetracking.vrmanifest");
    if let Err(e) = std::fs::write(
        &path,
        serde_json::to_string_pretty(&doc).unwrap_or_default(),
    ) {
        return warn!("writing {}: {e}", path.display());
    }
    match vr.register_app(&path, APP_KEY) {
        Ok(r) => info!(
            "registered with SteamVR (auto-launch {})",
            if r.auto_launch { "on" } else { "off" }
        ),
        Err(e) => warn!("SteamVR registration failed: {e}"),
    }
}

/// The SteamVR server's process: its presence is "SteamVR is running".
const SERVER_EXE: &str = "vrserver.exe";

/// OpenVR may be initialised only while SteamVR's server is running.
pub fn should_try_openvr<'a>(processes: impl IntoIterator<Item = &'a str>) -> bool {
    processes
        .into_iter()
        .any(|p| p.eq_ignore_ascii_case(SERVER_EXE))
}

/// Names (exe file names) of the running processes.
#[cfg(windows)]
fn running_process_names() -> Vec<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: a process snapshot we close; the entry is sized as required.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().take_while(|c| **c != 0).copied();
            out.push(String::from_utf16_lossy(&n.collect::<Vec<_>>()));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[cfg(not(windows))]
fn running_process_names() -> Vec<String> {
    Vec::new()
}

/// Look for SteamVR until it's there, serve the dashboard until it quits,
/// then take the app along (it was connected: see
/// [`crate::control::quits_on`]). Without SteamVR the app bridges on, and
/// this keeps looking ("SteamVR starts later"). Ends early when the
/// process is leaving.
pub fn supervise(app: &Mutex<App>, ctl: &Control, gpu: Option<&Arc<Gpu>>) {
    let mut told = false;
    while !ctl.should_quit() {
        // Initialising OpenVR can itself start SteamVR: only ever do it
        // when SteamVR is already up (a cheap process check, every few
        // seconds). We never start it.
        let result = if should_try_openvr(running_process_names().iter().map(String::as_str)) {
            match gpu {
                Some(g) => run(app, ctl, g),
                None => Err(anyhow::anyhow!("no GPU")),
            }
        } else {
            Err(anyhow::anyhow!("SteamVR isn't running"))
        };
        match result {
            Ok(()) => {
                if ctl.quits_on(Ending::SteamVrQuit) {
                    ctl.wake(Wake::Quit);
                }
                return;
            }
            Err(e) => {
                if !told {
                    info!("no SteamVR yet ({e:#}); bridging without the dashboard");
                    told = true;
                }
                for _ in 0..30 {
                    if ctl.should_quit() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
}

/// Run until SteamVR quits, or the process leaves (the user closed the
/// window, or pressed Restart now on an installed update).
fn run(app: &Mutex<App>, ctl: &Control, gpu: &Gpu) -> Result<()> {
    let vr = OpenVr::init().context("starting OpenVR")?;
    let system = vr.system().context("IVRSystem")?;
    let overlay = vr.overlay().context("IVROverlay")?;
    let dir = Settings::dir().join("steamvr");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("icon.png"), ICON)?;
    register(&vr, &dir);
    if vr.app_autolaunch(VRCFT_KEY) == Some(true) {
        warn!("VRCFaceTracking also starts with SteamVR; it takes the same ports");
    }

    let mut panel = Panel::new(gpu, DASH_PX, DASH_PPP, true)?;
    let (dash, thumb) = overlay
        .create_dashboard(DASH_KEY, "RSFaceTracking")
        .context("creating the dashboard tab")?;
    let pts = panel.points();
    overlay.set_width(dash, 2.4)?;
    overlay.set_mouse_input(dash, pts.x, pts.y)?;
    // SteamVR sometimes refuses the icon right after registering
    // (RequestFailed): a "?" in the dashboard. Retry for a while.
    let icon_path = dir.join("icon.png");
    let mut icon_tries = 0u32;
    let mut icon_ok = false;
    let mut icon_at = Instant::now();

    ctl.steamvr_connected();
    let mut page = Page::default();
    let t0 = Instant::now();
    let mut dashboard_open = overlay.is_dashboard_visible();
    let mut pending: Vec<egui::Event> = Vec::new();
    // Laser wobble must not turn clicks into drags.
    let mut steady = crate::steady::Steady::default();
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    loop {
        if !icon_ok && icon_tries < 30 && icon_at <= Instant::now() {
            icon_tries += 1;
            match overlay.set_from_file(thumb, &icon_path) {
                Ok(()) => icon_ok = true,
                Err(e) if icon_tries == 1 || icon_tries == 30 => warn!("dashboard icon: {e}"),
                Err(_) => {}
            }
            icon_at = Instant::now() + Duration::from_secs(2);
        }
        let ev = system.poll_events();
        if ev.quit {
            info!("SteamVR is closing");
            break;
        }
        if let Some(open) = ev.dashboard {
            dashboard_open = open;
        }
        for e in overlay.mouse_events(dash, pts.y) {
            use rsf_openvr::MouseKind as K;
            let pos = egui::pos2(e.x, e.y);
            match e.kind {
                K::Move => pending.extend(steady.on_move(pos)),
                K::Down | K::Up => pending.extend(steady.on_button(pos, e.kind == K::Down)),
                K::Leave => pending.push(steady.on_leave()),
                K::Scroll(dx, dy) => pending.push(egui::Event::Scroll(egui::vec2(dx, dy) * 40.0)),
                K::Enter => {}
            }
        }
        let shown = dashboard_open && overlay.is_active_dashboard(dash);
        // Live eyes: redraw at ~30 Hz while shown, at once on input.
        if shown && (!pending.is_empty() || last_draw.elapsed() > Duration::from_millis(33)) {
            last_draw = Instant::now();
            let raw = egui::RawInput {
                time: Some(t0.elapsed().as_secs_f64()),
                events: std::mem::take(&mut pending),
                ..Default::default()
            };
            panel.render(gpu, raw, |ctx| lock(app).frame(&mut page, ctx));
            // "Restart now" (the new copy is started): the whole app leaves.
            if lock(app).exit_requested {
                ctl.wake(Wake::Quit);
            }
            // SAFETY: the resource and queue belong to `panel`, alive here.
            unsafe {
                if let Err(e) = overlay.set_texture_d3d12(dash, panel.raw.0, panel.raw.1) {
                    warn!("dashboard texture: {e}");
                }
            }
        } else if !shown {
            pending.clear();
        }
        if ctl.should_quit() {
            break;
        }
        std::thread::sleep(Duration::from_millis(if shown { 11 } else { 50 }));
    }
    let _ = overlay.destroy(dash);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openvr_is_only_tried_while_steamvr_is_running() {
        assert!(!should_try_openvr([]));
        assert!(!should_try_openvr([
            "explorer.exe",
            "vrmonitor.exe",
            "steam.exe"
        ]));
        assert!(should_try_openvr(["explorer.exe", "vrserver.exe"]));
        assert!(should_try_openvr(["VRServer.EXE"]), "case doesn't matter");
        assert!(!should_try_openvr(["vrserver.exe.bak", "myvrserver.exe"]));
    }

    #[cfg(windows)]
    #[test]
    fn the_process_list_has_our_own_test_process() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().into_owned();
        assert!(running_process_names()
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&name)));
    }
}
