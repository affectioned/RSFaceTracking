//! SteamVR: our dashboard tab (drawn only while it's open), auto-launch
//! with SteamVR, and quitting with it. The bridge runs on its own thread
//! either way, and so does the update check (this loop only reads what
//! it found).

use crate::engine::Shared;
use crate::gpu::{Gpu, Panel};
use crate::settings::Settings;
use crate::ui::{Action, Page, View};
use crate::update::{self, Updater};
use anyhow::{Context, Result};
use rsf_openvr::OpenVr;
use std::path::Path;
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

/// Run until SteamVR quits, or the user presses Restart now on an
/// installed update (the new copy is already started then; an update
/// installed in the background never restarts by itself). `restart` is
/// called with new settings when the user changes what the bridge uses
/// (it restarts on them). `updated`: this is a new version's first start.
pub fn run(
    settings_path: &Path,
    mut s: Settings,
    status: &Shared,
    updater: &mut Updater,
    updated: Option<&str>,
    mut restart: impl FnMut(&Settings),
) -> Result<()> {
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

    let gpu = Gpu::new()?;
    let mut panel = Panel::new(&gpu, DASH_PX, DASH_PPP, true)?;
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

    let mut page = Page::default();
    let t0 = Instant::now();
    let mut dashboard_open = overlay.is_dashboard_visible();
    let mut pending: Vec<egui::Event> = Vec::new();
    // Laser wobble must not turn clicks into drags.
    let mut steady = crate::steady::Steady::default();
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    let mut updater_at = Instant::now() - Duration::from_secs(1);
    let mut restart_for_update = false;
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
        // A few mutex reads: what the update thread found, if anything
        // (and, with automatic installs, the request to install it).
        if updater_at.elapsed() >= Duration::from_millis(250) {
            updater_at = Instant::now();
            updater.tick(&s.updates);
        }
        let shown = dashboard_open && overlay.is_active_dashboard(dash);
        // Live eyes: redraw at ~30 Hz while shown, at once on input.
        if shown && (!pending.is_empty() || last_draw.elapsed() > Duration::from_millis(33)) {
            last_draw = Instant::now();
            let st = status.lock().map(|g| g.clone()).unwrap_or_default();
            let raw = egui::RawInput {
                time: Some(t0.elapsed().as_secs_f64()),
                events: std::mem::take(&mut pending),
                ..Default::default()
            };
            let before = s.clone();
            let mut acts = Vec::new();
            panel.render(&gpu, raw, |ctx| {
                acts = page.show(
                    ctx,
                    &mut s,
                    &View {
                        status: &st,
                        update: &updater.state,
                        updated,
                    },
                )
            });
            // SAFETY: the resource and queue belong to `panel`, alive here.
            unsafe {
                if let Err(e) = overlay.set_texture_d3d12(dash, panel.raw.0, panel.raw.1) {
                    warn!("dashboard texture: {e}");
                }
            }
            if s != before {
                if let Err(e) = s.save(settings_path) {
                    warn!("saving settings: {e:#}");
                }
                // Update preferences alone leave the bridge running.
                if s.bridge_differs(&before) {
                    restart(&s);
                }
            }
            for act in acts {
                match act {
                    Action::CheckUpdates => updater.check_now(),
                    Action::InstallUpdate => updater.install(&s.updates),
                    // The new copy waits for this one to exit (see main).
                    Action::RestartForUpdate => match update::spawn_updated() {
                        Ok(()) => restart_for_update = true,
                        Err(e) => warn!("restarting on the new version: {e:#}"),
                    },
                    Action::OpenReleasePage(url) => {
                        if !update::open_release_page(&url) {
                            warn!("not a release page: {url}");
                        }
                    }
                    Action::ReportProblem => update::open_issues(),
                    Action::OpenLogs => update::open_logs_folder(),
                }
            }
        } else if !shown {
            pending.clear();
        }
        if restart_for_update {
            info!("restarting on the new version");
            break;
        }
        std::thread::sleep(Duration::from_millis(if shown { 11 } else { 50 }));
    }
    let _ = overlay.destroy(dash);
    Ok(())
}
