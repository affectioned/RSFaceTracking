//! SteamVR: our dashboard tab (drawn only while it's open), auto-launch
//! with SteamVR, and quitting with it. The bridge runs on its own thread
//! either way.

use crate::engine::Shared;
use crate::gpu::{Gpu, Panel};
use crate::settings::Settings;
use crate::ui::{Page, View};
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

/// Run until SteamVR quits. `restart` is called with new settings when
/// the user changes them (the bridge restarts on them).
pub fn run(
    settings_path: &Path,
    mut s: Settings,
    status: &Shared,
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
    if let Err(e) = overlay.set_from_file(thumb, &dir.join("icon.png")) {
        warn!("dashboard icon: {e}");
    }

    let mut page = Page::default();
    let t0 = Instant::now();
    let mut dashboard_open = overlay.is_dashboard_visible();
    let mut pending: Vec<egui::Event> = Vec::new();
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    loop {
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
                K::Move => pending.push(egui::Event::PointerMoved(pos)),
                K::Down | K::Up => pending.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: e.kind == K::Down,
                    modifiers: Default::default(),
                }),
                K::Leave => pending.push(egui::Event::PointerGone),
                K::Scroll(dx, dy) => pending.push(egui::Event::Scroll(egui::vec2(dx, dy) * 40.0)),
                K::Enter => {}
            }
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
            let mut changed = false;
            panel.render(&gpu, raw, |ctx| {
                changed = page.show(
                    ctx,
                    &mut s,
                    &View {
                        status: &st,
                        version: env!("CARGO_PKG_VERSION"),
                    },
                )
            });
            // SAFETY: the resource and queue belong to `panel`, alive here.
            unsafe {
                if let Err(e) = overlay.set_texture_d3d12(dash, panel.raw.0, panel.raw.1) {
                    warn!("dashboard texture: {e}");
                }
            }
            if changed {
                if let Err(e) = s.save(settings_path) {
                    warn!("saving settings: {e:#}");
                }
                restart(&s);
            }
        } else if !shown {
            pending.clear();
        }
        std::thread::sleep(Duration::from_millis(if shown { 11 } else { 50 }));
    }
    let _ = overlay.destroy(dash);
    Ok(())
}
