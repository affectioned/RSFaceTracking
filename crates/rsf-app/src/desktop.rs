//! The desktop window: the same [`Page`] as the SteamVR dashboard tab,
//! drawn into a normal window (winit + egui-winit + wgpu), for using the
//! app without VR. It runs on the main thread (winit wants that); the
//! SteamVR loop has a thread of its own, and both go through the shared
//! [`App`].
//!
//! Closing the window quits the app. Live values redraw at ~30 Hz while the
//! window is visible; minimized or covered, it sleeps until something
//! happens.

use crate::app::{lock, App};
use crate::control::{Control, Ending, Wake};
use crate::gpu::{Gpu, Painter};
use crate::ui::Page;
use anyhow::{Context, Result};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{info, warn};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{Event, StartCause, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use winit::window::{Icon, Window, WindowBuilder};

const ICON: &[u8] = include_bytes!("../assets/icon.png");

/// The window's first size (logical px), cut down to fit small screens.
const WANT: (f64, f64) = (1120.0, 720.0);
const MIN: (f64, f64) = (860.0, 540.0);
/// Window frame around the content, and the gap kept to the screen edges.
const CHROME: (f64, f64) = (16.0, 40.0);
const EDGE_GAP: f64 = 16.0;
/// Live values redraw at this pace while the window is visible.
const FRAME: Duration = Duration::from_millis(33);
/// Otherwise (another tab, or no tracker sending) the window only needs to
/// catch status changes now and then; input still redraws at once.
const IDLE_FRAME: Duration = Duration::from_millis(250);

/// Inner size (at most `want`) and outer position that put the window,
/// title bar included, inside the work area `(x, y, w, h)`, centred.
pub fn fit_in(want: (f64, f64), work: (f64, f64, f64, f64)) -> ((f64, f64), (f64, f64)) {
    let (x, y, w, h) = work;
    let iw = want.0.min(w - CHROME.0 - 2.0 * EDGE_GAP).max(400.0);
    let ih = want.1.min(h - CHROME.1 - 2.0 * EDGE_GAP).max(300.0);
    let px = x + ((w - iw - CHROME.0) / 2.0).max(0.0);
    let py = y + ((h - ih - CHROME.1) / 2.0).max(0.0);
    ((iw, ih), (px, py))
}

/// The primary monitor's work area (screen minus taskbar), logical px.
fn work_area<T>(target: &EventLoopWindowTarget<T>) -> Option<(f64, f64, f64, f64)> {
    let m = target
        .primary_monitor()
        .or_else(|| target.available_monitors().next())?;
    let scale = m.scale_factor();
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };
        let mut r = RECT::default();
        // SAFETY: SPI_GETWORKAREA writes one RECT into the pointer, which
        // points at a live RECT on our stack.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut r as *mut RECT as *mut std::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        if ok.is_ok() && r.right > r.left && r.bottom > r.top {
            // Physical px (winit makes the process per-monitor DPI aware).
            return Some((
                r.left as f64 / scale,
                r.top as f64 / scale,
                (r.right - r.left) as f64 / scale,
                (r.bottom - r.top) as f64 / scale,
            ));
        }
    }
    let p = m.position().to_logical::<f64>(scale);
    let s = m.size().to_logical::<f64>(scale);
    // No work-area API: assume a ~6 % taskbar along the bottom.
    Some((p.x, p.y, s.width, s.height * 0.94))
}

fn window_icon() -> Option<Icon> {
    let mut r = png::Decoder::new(ICON).read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Icon::from_rgba(buf, info.width, info.height).ok()
}

/// A swap-chain format egui can draw into: not sRGB (egui blends in gamma
/// space), the way the dashboard texture is.
fn pick_format(formats: &[wgpu::TextureFormat]) -> wgpu::TextureFormat {
    formats
        .iter()
        .copied()
        .find(|f| *f == wgpu::TextureFormat::Bgra8Unorm)
        .or_else(|| formats.iter().copied().find(|f| !f.is_srgb()))
        .unwrap_or(formats[0])
}

/// An open window and everything it draws with. Dropped on close.
struct Win {
    window: Arc<Window>,
    gpu: Arc<Gpu>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    painter: Painter,
    ctx: egui::Context,
    state: egui_winit::State,
    page: Page,
    occluded: bool,
    next_frame: Instant,
    /// Frames drawn since `frames_since` (debug log: redraw rate).
    frames: u32,
    frames_since: Instant,
}

impl Win {
    fn open<T>(elwt: &EventLoopWindowTarget<T>, gpu: Arc<Gpu>) -> Result<Win> {
        let mut builder = WindowBuilder::new()
            .with_title("RSFaceTracking")
            .with_window_icon(window_icon())
            .with_min_inner_size(LogicalSize::new(MIN.0, MIN.1));
        // Windows: the window icon is only the small one (title bar); the
        // taskbar wants the big one, else it showed a blank app icon
        // (owner). The exe has no icon resource to fall back on.
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowBuilderExtWindows;
            builder = builder.with_taskbar_icon(window_icon());
        }
        match work_area(elwt) {
            Some(work) => {
                let ((w, h), (x, y)) = fit_in(WANT, work);
                builder = builder
                    .with_inner_size(LogicalSize::new(w, h))
                    .with_position(LogicalPosition::new(x, y));
            }
            None => builder = builder.with_inner_size(LogicalSize::new(WANT.0, WANT.1)),
        }
        // Linux: the app id / window class desktops group windows by and
        // find the icon of (a `rsfacetracking.desktop` file, if any).
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use winit::platform::wayland::WindowBuilderExtWayland;
            use winit::platform::x11::WindowBuilderExtX11;
            builder = WindowBuilderExtWayland::with_name(builder, "rsfacetracking", "");
            builder = WindowBuilderExtX11::with_name(builder, "rsfacetracking", "RSFaceTracking");
        }
        let window = Arc::new(builder.build(elwt).context("creating the window")?);
        let surface = gpu.surface(window.clone())?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = pick_format(&caps.formats);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        {
            let _q = gpu.queue_guard();
            surface.configure(&gpu.device, &config);
        }
        let ctx = egui::Context::default();
        crate::theme::install_style(&ctx);
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            &*window,
            Some(window.scale_factor() as f32),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let painter = Painter::new(&gpu, format);
        Ok(Win {
            window,
            gpu,
            surface,
            config,
            painter,
            ctx,
            state,
            page: Page::default(),
            occluded: false,
            next_frame: Instant::now(),
            frames: 0,
            frames_since: Instant::now(),
        })
    }

    fn visible(&self) -> bool {
        let s = self.window.inner_size();
        self.window.is_minimized() != Some(true) && !self.occluded && s.width > 0 && s.height > 0
    }

    fn resize(&mut self) {
        let s = self.window.inner_size();
        if s.width == 0 || s.height == 0 {
            return;
        }
        if (s.width, s.height) != (self.config.width, self.config.height) {
            self.config.width = s.width;
            self.config.height = s.height;
            let _q = self.gpu.queue_guard();
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    fn draw(&mut self, app: &Mutex<App>) {
        self.resize();
        let s = self.window.inner_size();
        if s.width == 0 || s.height == 0 {
            return;
        }
        // The frame first: egui's texture uploads must not be lost.
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                let _q = self.gpu.queue_guard();
                self.surface.configure(&self.gpu.device, &self.config);
                return;
            }
            Err(e) => {
                warn!("window frame: {e}");
                return;
            }
        };
        let raw = self.state.take_egui_input(&self.window);
        let page = &mut self.page;
        let mut out = self.ctx.run(raw, |ctx| lock(app).frame(page, ctx));
        self.state
            .handle_platform_output(&self.window, std::mem::take(&mut out.platform_output));
        let view = frame.texture.create_view(&Default::default());
        let wants = self.painter.paint(
            &self.gpu,
            &self.ctx,
            out,
            &view,
            [self.config.width, self.config.height],
        );
        self.window.pre_present_notify();
        {
            // SteamVR may be using the queue for the dashboard right now.
            let _q = self.gpu.queue_guard();
            frame.present();
        }
        self.frames += 1;
        if self.frames_since.elapsed() >= Duration::from_secs(5) {
            tracing::debug!(
                "window: {} frames in 5 s (egui wants {:?})",
                self.frames,
                wants
            );
            self.frames = 0;
            self.frames_since = Instant::now();
        }
        // Live eyes and face only matter on Status while a tracker sends:
        // ~30 fps there, a few redraws a second elsewhere (it cost ~14 % of
        // a core redrawing every tab at 30 fps).
        let live = self.page.tab == crate::ui::Tab::Status && {
            let status = lock(app).status.clone();
            let sending = status.lock().map(|st| st.source.is_some()).unwrap_or(false);
            sending
        };
        self.next_frame = Instant::now() + if live { FRAME } else { IDLE_FRAME };
        if wants == Some(Duration::ZERO) {
            self.window.request_redraw(); // egui is still settling
        }
    }
}

/// Run the window's event loop until the app is done: the window closed,
/// SteamVR quit (after it ran), or "Restart now". Returns when it's time to
/// stop the bridge. `open_now`: show the window at start.
pub fn run(
    app: Arc<Mutex<App>>,
    ctl: Arc<Control>,
    gpu: Option<Arc<Gpu>>,
    open_now: bool,
) -> Result<()> {
    // SteamOS's gamescope session (a Steam Frame running SteamVR itself, a
    // Steam Deck in game mode) turns every window into its own dashboard
    // tab, so the window showed up as a second RSFaceTracking tab next to
    // the real one (owner, Steam Frame). The dashboard tab is the UI there.
    if cfg!(not(windows)) && in_gamescope(|k| std::env::var(k).ok()) {
        info!("gamescope session: no desktop window, the SteamVR dashboard tab is the UI");
        return run_windowless(&ctl);
    }
    let event_loop = match EventLoopBuilder::<Wake>::with_user_event().build() {
        Ok(l) => l,
        // Linux without X11 or Wayland (a service, ssh): the bridge and the
        // dashboard tab don't need a window.
        Err(e) if cfg!(not(windows)) => {
            warn!("no window system ({e}); running without a window");
            return run_windowless(&ctl);
        }
        Err(e) => return Err(e).context("creating the event loop"),
    };
    let proxy = Mutex::new(event_loop.create_proxy());
    ctl.set_waker(move |w| {
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(w);
        }
    });
    let mut win: Option<Win> = None;
    event_loop
        .run(move |event, elwt| {
            match event {
                Event::NewEvents(StartCause::Init) if open_now => open(&mut win, elwt, &gpu),
                Event::UserEvent(Wake::Show) => match &win {
                    Some(w) => {
                        w.window.set_minimized(false);
                        w.window.focus_window();
                        // Wayland won't let a window raise itself: flag it
                        // (the desktop highlights it) as well.
                        #[cfg(not(windows))]
                        w.window.request_user_attention(Some(
                            winit::window::UserAttentionType::Informational,
                        ));
                        w.window.request_redraw();
                    }
                    None => open(&mut win, elwt, &gpu),
                },
                Event::UserEvent(Wake::Quit) => elwt.exit(),
                Event::WindowEvent { event, window_id } => {
                    let Some(w) = win.as_mut().filter(|w| w.window.id() == window_id) else {
                        return;
                    };
                    let r = w.state.on_window_event(&w.window, &event);
                    // egui-winit asks for a repaint on RedrawRequested itself:
                    // honouring that redrew nonstop (~180 fps, ~20 % of a core).
                    if r.repaint && !matches!(event, WindowEvent::RedrawRequested) {
                        w.window.request_redraw();
                    }
                    match event {
                        WindowEvent::CloseRequested => {
                            if ctl.quits_on(Ending::WindowClosed) {
                                info!("window closed");
                                elwt.exit();
                            }
                        }
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                            w.resize();
                            w.window.request_redraw();
                        }
                        WindowEvent::Occluded(o) => {
                            w.occluded = o;
                            if !o {
                                w.window.request_redraw();
                            }
                        }
                        WindowEvent::RedrawRequested => {
                            w.draw(&app);
                            if lock(&app).exit_requested {
                                elwt.exit();
                            }
                        }
                        _ => {}
                    }
                }
                Event::AboutToWait => match &win {
                    Some(w) if w.visible() => {
                        if Instant::now() >= w.next_frame {
                            w.window.request_redraw();
                        }
                        elwt.set_control_flow(ControlFlow::WaitUntil(w.next_frame));
                    }
                    // Minimized or covered: nothing to show, nothing to do.
                    _ => elwt.set_control_flow(ControlFlow::Wait),
                },
                _ => {}
            }
        })
        .context("running the event loop")
}

/// Running inside SteamOS's gamescope session (XDG_CURRENT_DESKTOP or
/// GAMESCOPE_WAYLAND_DISPLAY say so).
fn in_gamescope(env: impl Fn(&str) -> Option<String>) -> bool {
    env("XDG_CURRENT_DESKTOP").is_some_and(|d| d.eq_ignore_ascii_case("gamescope"))
        || env("GAMESCOPE_WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

#[cfg(test)]
mod gamescope_tests {
    #[test]
    fn spots_the_gamescope_session() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        // What a Steam Frame's SteamVR gave RSFaceTracking (2026-12-01).
        assert!(super::in_gamescope(env(&[
            ("XDG_CURRENT_DESKTOP", "gamescope"),
            ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0")
        ])));
        assert!(super::in_gamescope(env(&[(
            "GAMESCOPE_WAYLAND_DISPLAY",
            "gamescope-0"
        )])));
        assert!(!super::in_gamescope(env(&[("XDG_CURRENT_DESKTOP", "KDE")])));
        assert!(!super::in_gamescope(env(&[])));
    }
}

/// No window system: wait, without a window, until told to quit (SteamVR
/// quit, or "Restart now"). The bridge and the dashboard tab run as usual.
#[cfg(not(windows))]
fn run_windowless(ctl: &Control) -> Result<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    ctl.set_waker(move |w| {
        let _ = tx.send(w);
    });
    while let Ok(w) = rx.recv() {
        if w == Wake::Quit {
            break;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn run_windowless(_ctl: &Control) -> Result<()> {
    Ok(())
}

fn open<T>(win: &mut Option<Win>, elwt: &EventLoopWindowTarget<T>, gpu: &Option<Arc<Gpu>>) {
    let Some(gpu) = gpu else {
        return warn!("no window: no GPU");
    };
    match Win::open(elwt, gpu.clone()) {
        Ok(w) => {
            info!("window open");
            *win = Some(w);
        }
        Err(e) => warn!("no window: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_fits_the_work_area_and_is_centred() {
        // A roomy screen: the wanted size, centred (frame counted in).
        let ((w, h), (x, y)) = fit_in(WANT, (0.0, 0.0, 2560.0, 1400.0));
        assert_eq!((w, h), WANT);
        assert_eq!(
            (x, y),
            ((2560.0 - w - CHROME.0) / 2.0, (1400.0 - h - CHROME.1) / 2.0)
        );
        // A small one: cut down, title bar and gaps inside the area.
        let ((w, h), (x, y)) = fit_in(WANT, (0.0, 0.0, 1366.0, 728.0));
        assert!(w + CHROME.0 + 2.0 * EDGE_GAP <= 1366.0);
        assert!(h + CHROME.1 + 2.0 * EDGE_GAP <= 728.0);
        assert!(x >= 0.0 && y >= 0.0);
        // A second monitor's offset work area (taskbar on top).
        let (_, (x, y)) = fit_in(WANT, (-1920.0, 40.0, 1920.0, 1040.0));
        assert!(x >= -1920.0 && y >= 40.0);
    }

    #[cfg(not(windows))]
    #[test]
    fn without_a_window_system_the_app_waits_for_quit() {
        let ctl = Arc::new(Control::new());
        let c = ctl.clone();
        let t = std::thread::spawn(move || run_windowless(&c));
        // Until it has listened (set its waker), a wake goes nowhere: repeat.
        while !t.is_finished() {
            ctl.wake(Wake::Show); // nothing to show: ignored
            ctl.wake(Wake::Quit);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(t.join().unwrap().is_ok());
    }

    #[test]
    fn the_minimum_size_fits_the_page() {
        assert!(MIN.0 <= WANT.0 && MIN.1 <= WANT.1);
    }

    #[test]
    fn the_app_icon_decodes_for_the_window() {
        assert!(window_icon().is_some());
    }

    #[test]
    fn swap_chain_format_prefers_plain_bgra() {
        use wgpu::TextureFormat as F;
        assert_eq!(
            pick_format(&[F::Bgra8UnormSrgb, F::Bgra8Unorm]),
            F::Bgra8Unorm
        );
        assert_eq!(
            pick_format(&[F::Bgra8UnormSrgb, F::Rgba8Unorm]),
            F::Rgba8Unorm
        );
        assert_eq!(pick_format(&[F::Bgra8UnormSrgb]), F::Bgra8UnormSrgb);
    }

    /// The window's path without a window: the shared App drawn by the
    /// same painter at a desktop size and scale. Skipped without a GPU.
    /// `RSF_DESKTOP_PNG=file.png` keeps the picture.
    #[test]
    fn desktop_page_renders_headless() {
        use crate::gpu::Panel;
        use crate::settings::Settings;
        use crate::update::{Mode, Updater};
        let Ok(gpu) = Gpu::new() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let a = App::new(
            std::env::temp_dir().join("rsf-desktop-render/settings.toml"),
            Settings::default(),
            None,
            Updater::new(Mode::Dev),
            false,
        );
        a.status.lock().unwrap().avatar = Some("Desktop avatar".into());
        let app = Mutex::new(a);
        let mut panel = Panel::new(&gpu, [1120, 720], 1.0, false).unwrap();
        let mut page = Page::default();
        for _ in 0..2 {
            panel.render(&gpu, egui::RawInput::default(), |ctx| {
                lock(&app).frame(&mut page, ctx)
            });
        }
        let rgba = panel.read_rgba(&gpu);
        // Something was drawn: the dark root colour and brighter content.
        let first = &rgba[..4];
        assert!(rgba.chunks(4).any(|p| p != first), "a blank frame");
        assert!(first[0] < 60 && first[1] < 60, "the dark theme: {first:?}");
        if let Some(p) = std::env::var_os("RSF_DESKTOP_PNG") {
            let f = std::fs::File::create(p).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(f), 1120, 720);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
    }
}
