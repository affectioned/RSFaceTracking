//! RSFaceTracking: eye and face tracking for VRChat. A small, private
//! replacement for VRCFaceTracking, in the RS family.
//!
//! - no flags: bridge trackers to VRChat, with a desktop window; with
//!   SteamVR running, the same page is also a tab in the SteamVR dashboard.
//!   Closing the window quits; so does SteamVR quitting, if it ran. A second
//!   launch shows the running copy's window.
//! - `--screenshot <dir>`: render the dashboard tabs to 1920 × 1080 PNGs.
//! - `--after-update <pid>`: started by the updater; waits for the old
//!   copy (`pid`) to exit first.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod brokeneye_io;
mod control;
mod desktop;
mod engine;
mod etvr_io;
mod face;
mod gpu;
mod memmap;
mod more;
mod phone_io;
mod pico_io;
mod porttaken;
mod psvr2_io;
mod quest_io;
mod settings;
mod sranipal_io;
mod steady;
mod steamvr_icons;
mod sysfonts;
mod theme;
mod ui;
mod update;
mod varjo_io;
mod vivestreaming_io;
mod vr;

use anyhow::{Context, Result};
use settings::Settings;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Restarted by the updater: let the old copy exit first. It holds the
    // single-instance lock, the log file and the tracker ports.
    let after_update = update::after_update_pid(&args);
    if let Some(pid) = after_update {
        update::wait_for_previous(pid);
    }
    init_logging();
    let r = match args.first().map(String::as_str) {
        Some("--screenshot") => screenshots(Path::new(
            args.get(1).map(String::as_str).unwrap_or("screenshots"),
        )),
        Some("--version") => {
            println!("{}", update::version_line());
            Ok(())
        }
        _ => run(after_update.is_some()),
    };
    if let Err(e) = r {
        tracing::error!("{e:#}");
        std::process::exit(1);
    }
}

fn run(after_update: bool) -> Result<()> {
    // After an update the old copy may still be letting go of the lock
    // (it waited up to 15 s already): keep trying a little longer.
    let mut tries = if after_update { 40 } else { 1 };
    let _one = loop {
        match single_instance() {
            Some(h) => break h,
            None if tries > 1 => {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            None => {
                // Not a second bridge: ask the running copy to show itself.
                let shown = !after_update && control::show_running_window();
                tracing::info!("already running; asked it to show its window: {shown}");
                return Ok(());
            }
        }
    };
    // The exe an update replaced (it couldn't be deleted while running).
    update::cleanup_after_update();
    let path = Settings::path();
    let mut s = Settings::load(&path);
    let before = s.clone();
    // Older update preferences pick up the new defaults once.
    if s.updates.migrate(update::is_prerelease_build()) {
        tracing::info!(
            "update preferences brought up to revision {}",
            settings::UPDATES_REVISION
        );
    }
    // A new version's first start: said once ("Updated to ...").
    let updated = s
        .updates
        .take_updated(update::CURRENT, update::is_dev_build());
    if s != before {
        if let Err(e) = s.save(&path) {
            tracing::warn!("saving settings: {e:#}");
        }
    }
    tracing::info!(
        "{} starting{}; settings {}",
        update::version_line(),
        if after_update { " after an update" } else { "" },
        path.display()
    );
    if let Some(v) = &updated {
        tracing::info!("first start of {v}");
    }
    // A second launch finds us through this event (Linux: socket), made
    // once we hold the single-instance lock.
    let ctl = Arc::new(control::Control::new());
    #[cfg(windows)]
    let sig = control::ShowSignal::create(control::SHOW_EVENT);
    #[cfg(not(windows))]
    let sig = control::ShowSignal::create(&control::socket_path());
    match sig {
        Some(sig) => sig.forward_to(ctl.clone()),
        None => tracing::warn!("no show-window signal; a second launch can't reach this copy"),
    }
    // One shared state; the update check has its own thread, and the
    // bridge too.
    let app = Arc::new(Mutex::new(app::App::new(
        path,
        s,
        updated,
        update::Updater::new(update::Mode::of_this_build()),
        true,
    )));
    // Updates are looked at a few times a second, whichever view is open.
    {
        let app = app.clone();
        let ctl = ctl.clone();
        std::thread::Builder::new()
            .name("housekeeping".into())
            .spawn(move || {
                while !ctl.should_quit() {
                    app::lock(&app).tick();
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            })
            .context("spawning the housekeeping thread")?;
    }
    // One GPU device for the window and the dashboard.
    let gpu = match gpu::Gpu::new() {
        Ok(g) => Some(Arc::new(g)),
        Err(e) => {
            tracing::warn!("no GPU: {e:#}");
            None
        }
    };
    // SteamVR: the dashboard tab while it's up, looked for until it is.
    let vr_thread = {
        let app = app.clone();
        let ctl = ctl.clone();
        let gpu = gpu.clone();
        std::thread::Builder::new()
            .name("steamvr".into())
            .spawn(move || vr::supervise(&app, &ctl, gpu.as_ref()))
            .context("spawning the SteamVR thread")?
    };
    // The window, on this thread, until the app is done.
    let r = desktop::run(app.clone(), ctl.clone(), gpu, true);
    ctl.quit.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = vr_thread.join();
    app::lock(&app).shutdown();
    tracing::info!("clean exit");
    r
}

/// Is a copy already holding the single-instance lock? (Looks only; the
/// lock itself is taken in `run`.)
#[cfg(windows)]
fn another_copy_running() -> bool {
    use windows::core::w;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    // SAFETY: opens (and drops) a handle to a named mutex, if it exists.
    unsafe {
        match OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            w!("Local\\RSFaceTracking.single-instance"),
        ) {
            Ok(h) => {
                let _ = windows::Win32::Foundation::CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

#[cfg(not(windows))]
fn another_copy_running() -> bool {
    // Taking the lock and letting it go at once tells whether it's held.
    open_lock().is_some_and(|f| f.try_lock().is_err())
}

/// `%APPDATA%\RSFaceTracking\rsfacetracking.log` (Linux:
/// `~/.config/RSFaceTracking/`; fresh each run) and stderr. `RUST_LOG`
/// overrides the level.
fn init_logging() {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};
    let dir = Settings::dir();
    let _ = std::fs::create_dir_all(&dir);
    // A second launch (it only asks the running copy to show its window)
    // appends instead of wiping the running copy's log.
    let path = dir.join("rsfacetracking.log");
    let file = if another_copy_running() {
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .ok()
    } else {
        std::fs::File::create(&path).ok()
    };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"));
    let reg = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr));
    match file {
        Some(f) => reg
            .with(
                fmt::layer()
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(f)),
            )
            .init(),
        None => reg.init(),
    }
}

/// Two copies would fight over the ports: only the first one runs.
#[cfg(windows)]
fn single_instance() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    // SAFETY: a named mutex, held (never closed) for the process lifetime.
    unsafe {
        let h = CreateMutexW(None, true, w!("Local\\RSFaceTracking.single-instance")).ok()?;
        let exists =
            GetLastError().err().map(|e| e.code()) == Some(ERROR_ALREADY_EXISTS.to_hresult());
        (!exists).then_some(h)
    }
}

/// The lock file: `rsfacetracking.lock` in the runtime folder.
#[cfg(not(windows))]
fn open_lock() -> Option<std::fs::File> {
    let dir = control::runtime_dir();
    let _ = std::fs::create_dir_all(&dir);
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("rsfacetracking.lock"))
        .map_err(|e| tracing::warn!("single-instance lock: {e}"))
        .ok()
}

/// Linux: an exclusive `flock` on the lock file, held for the process
/// lifetime and dropped by the kernel when we exit, however we exit.
#[cfg(not(windows))]
fn single_instance() -> Option<std::fs::File> {
    let file = open_lock()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(std::fs::TryLockError::WouldBlock) => None,
        // A filesystem without locks: better to run than to refuse.
        Err(e) => {
            tracing::warn!("single-instance lock unavailable: {e}");
            Some(file)
        }
    }
}

/// The dashboard tabs as 1920 × 1080 PNGs with demo values.
fn screenshots(dir: &Path) -> Result<()> {
    use rsf_core::bridge::Source;
    std::fs::create_dir_all(dir)?;
    let g = gpu::Gpu::new()?;
    let mut st = engine::Status {
        source: Some(Source::Frame),
        eye_source: Some(Source::Frame),
        sending: vec![Source::Frame],
        frame: Some("Steam Frame".into()),
        vrchat: true,
        avatar: Some("Demo avatar".into()),
        mode: Some("face-tracking parameters"),
        driven: 42,
        ..Default::default()
    };
    st.tracking.left.gaze = [0.35, 0.15];
    st.tracking.right.gaze = [0.3, 0.12];
    st.tracking.left.openness = 0.9;
    st.tracking.right.openness = 0.85;
    st.tracking.left.pupil_mm = 4.2;
    st.tracking.right.pupil_mm = 4.4;
    // A smiling, slightly open face for the preview.
    for (name, v) in [
        ("JawOpen", 0.35),
        ("MouthCornerPullRight", 0.7),
        ("MouthCornerPullLeft", 0.65),
        ("CheekSquintRight", 0.4),
        ("CheekSquintLeft", 0.35),
        ("BrowInnerUpRight", 0.3),
        ("BrowInnerUpLeft", 0.3),
        ("MouthLowerDownRight", 0.2),
        ("MouthLowerDownLeft", 0.2),
    ] {
        if let Some(i) = rsf_core::tracking::SHAPE_NAMES
            .iter()
            .position(|n| *n == name)
        {
            st.tracking.shapes[i] = v;
        }
    }
    let mut s = Settings::default();
    // About as a GitHub build: up to date, with a test build found and
    // downloading, installed in the background (Restart now), and a new
    // version's first start ("Updated to").
    let up_to_date = update::State {
        mode: update::Mode::Github,
        status: update::Status::UpToDate,
        install: update::Install::Idle,
    };
    let found = update::State {
        status: update::Status::Available(update::Release {
            tag: "v0.1.0-beta.2".into(),
            url: format!("{}/tag/v0.1.0-beta.2", update::RELEASES_URL),
            prerelease: true,
            notes: "## What's new\n- Smoother eyes on the Steam Frame".into(),
            exe_url: Some(String::new()),
            sha_url: Some(String::new()),
        }),
        install: update::Install::Downloading {
            done: 2_400_000,
            total: Some(6_100_000),
        },
        ..up_to_date.clone()
    };
    let installed = update::State {
        install: update::Install::Ready("v0.1.0-beta.2".into()),
        ..found.clone()
    };
    let new_version = Some("0.1.0-beta.2");
    for (tab, name, scroll, update, updated) in [
        (ui::Tab::Status, "dashboard-status", None, &up_to_date, None),
        (
            ui::Tab::Sources,
            "dashboard-sources",
            None,
            &up_to_date,
            None,
        ),
        (
            ui::Tab::Sources,
            "dashboard-sources-more",
            Some(420.0),
            &up_to_date,
            None,
        ),
        (
            ui::Tab::Sources,
            "dashboard-sources-phone",
            Some(1180.0),
            &up_to_date,
            None,
        ),
        (
            ui::Tab::Settings,
            "dashboard-settings",
            None,
            &up_to_date,
            None,
        ),
        (ui::Tab::About, "dashboard-about", None, &up_to_date, None),
        (ui::Tab::About, "dashboard-about-update", None, &found, None),
        (
            ui::Tab::About,
            "dashboard-about-installed",
            None,
            &installed,
            None,
        ),
        (
            ui::Tab::Status,
            "dashboard-status-updated",
            None,
            &up_to_date,
            new_version,
        ),
        (
            ui::Tab::About,
            "dashboard-about-updated",
            None,
            &up_to_date,
            new_version,
        ),
    ] {
        let mut panel = gpu::Panel::new(&g, [1920, 1080], 1.8, false)?;
        let mut page = ui::Page::on(tab);
        page.scroll = scroll;
        for _ in 0..2 {
            panel.render(&g, egui::RawInput::default(), |ctx| {
                page.show(
                    ctx,
                    &mut s,
                    &ui::View {
                        status: &st,
                        update,
                        updated,
                    },
                );
            });
        }
        let rgba = panel.read_rgba(&g);
        let path = dir.join(format!("{name}.png"));
        let f =
            std::fs::File::create(&path).with_context(|| format!("creating {}", path.display()))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), panel.size[0], panel.size[1]);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&rgba)?;
        println!("{}", path.display());
    }
    Ok(())
}
