//! The one app both renderers (the desktop window and the SteamVR
//! dashboard tab) draw and edit: settings, the bridge, the updater. Each
//! renderer keeps its own [`Page`] (tab, scroll) and calls
//! [`App::frame`] under the shared lock; a change made in one shows in
//! the other on its next frame.

use crate::engine::{self, Shared};
use crate::settings::Settings;
use crate::ui::{Action, Page, View};
use crate::update::{self, Updater};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tracing::{info, warn};

/// The bridge thread, restartable with new settings.
pub struct Running {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    pub fn start(s: &Settings, status: &Shared) -> Running {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = engine::spawn(s.clone(), status.clone(), stop.clone());
        Running {
            stop,
            thread: Some(thread),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct App {
    pub settings: Settings,
    pub updater: Updater,
    pub status: Shared,
    /// A new version's first start: its version, said once.
    pub updated: Option<String>,
    /// "Restart now" started the new copy: this one should leave.
    pub exit_requested: bool,
    path: PathBuf,
    /// `None` in tests (no sockets).
    bridge: Option<Running>,
    /// How many times the bridge was restarted on new settings.
    pub restarts: u32,
    /// Starts the new copy for "Restart now".
    restarter: fn() -> anyhow::Result<()>,
}

/// Lock the app, whatever happened to another thread.
pub fn lock(app: &Mutex<App>) -> MutexGuard<'_, App> {
    app.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn new(
        path: PathBuf,
        settings: Settings,
        updated: Option<String>,
        updater: Updater,
        run_bridge: bool,
    ) -> App {
        let status: Shared = Arc::new(Mutex::new(engine::Status::default()));
        let bridge = run_bridge.then(|| Running::start(&settings, &status));
        App {
            settings,
            updater,
            status,
            updated,
            exit_requested: false,
            path,
            bridge,
            restarts: 0,
            restarter: update::spawn_updated,
        }
    }

    /// Housekeeping: pick up what the update thread found (and, with
    /// automatic installs, ask it to install). True when anything shown
    /// changed.
    pub fn tick(&mut self) -> bool {
        self.updater.tick(&self.settings.updates)
    }

    /// One egui frame of `page`, with whatever the user did applied.
    pub fn frame(&mut self, page: &mut Page, ctx: &egui::Context) {
        let st = self.status.lock().map(|g| g.clone()).unwrap_or_default();
        let before = self.settings.clone();
        let acts = page.show(
            ctx,
            &mut self.settings,
            &View {
                status: &st,
                update: &self.updater.state,
                updated: self.updated.as_deref(),
            },
        );
        self.apply(before, acts);
    }

    /// Save changed settings, restart the bridge when it uses what
    /// changed, and carry out the page's requests.
    pub fn apply(&mut self, before: Settings, acts: Vec<Action>) {
        if self.settings != before {
            if let Err(e) = self.settings.save(&self.path) {
                warn!("saving settings: {e:#}");
            }
            // Update preferences alone leave the bridge running.
            if self.settings.bridge_differs(&before) {
                self.restart_bridge();
            }
        }
        for act in acts {
            match act {
                Action::CheckUpdates => self.updater.check_now(),
                Action::InstallUpdate => self.updater.install(&self.settings.updates),
                // The new copy waits for this one to exit (see main).
                Action::RestartForUpdate => match (self.restarter)() {
                    Ok(()) => self.exit_requested = true,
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
    }

    fn restart_bridge(&mut self) {
        self.restarts += 1;
        if let Some(b) = &mut self.bridge {
            b.stop();
            *b = Running::start(&self.settings, &self.status);
        }
    }

    /// Leaving: the bridge stops, settings are saved.
    pub fn shutdown(&mut self) {
        if let Some(b) = &mut self.bridge {
            b.stop();
        }
        if let Err(e) = self.settings.save(&self.path) {
            warn!("saving settings: {e:#}");
        }
        info!("app stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rsf-app-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("settings.toml")
    }

    fn app(tag: &str) -> App {
        let mut a = App::new(
            temp_path(tag),
            Settings::default(),
            None,
            Updater::new(update::Mode::Dev),
            false,
        );
        a.restarter = || Ok(());
        a
    }

    #[test]
    fn a_bridge_setting_is_saved_and_restarts_the_bridge() {
        let mut a = app("bridge");
        let before = a.settings.clone();
        a.settings.sources.beyond = !a.settings.sources.beyond;
        a.apply(before, vec![]);
        assert_eq!(a.restarts, 1);
        let saved = Settings::load(&a.path);
        assert_eq!(saved, a.settings, "saved as it was changed");
    }

    #[test]
    fn update_preferences_are_saved_without_a_restart() {
        let mut a = app("prefs");
        let before = a.settings.clone();
        a.settings.updates.check = !a.settings.updates.check;
        a.apply(before, vec![]);
        assert_eq!(a.restarts, 0);
        assert_eq!(Settings::load(&a.path), a.settings);
    }

    #[test]
    fn nothing_changed_nothing_saved() {
        let mut a = app("quiet");
        let before = a.settings.clone();
        a.apply(before, vec![]);
        assert_eq!(a.restarts, 0);
        assert!(!a.path.exists());
    }

    #[test]
    fn restart_now_asks_the_app_to_leave_once_the_new_copy_started() {
        let mut a = app("restart");
        let before = a.settings.clone();
        a.apply(before.clone(), vec![Action::RestartForUpdate]);
        assert!(a.exit_requested);
        // A copy that couldn't start leaves us running.
        let mut b = app("restart-fail");
        b.restarter = || anyhow::bail!("no");
        b.apply(before, vec![Action::RestartForUpdate]);
        assert!(!b.exit_requested);
    }

    /// One app, two renderers: a change through one page shows in the
    /// other's next frame, and a shown status is the same for both.
    #[test]
    fn two_pages_share_settings_and_status() {
        use crate::theme::install_style;
        use crate::ui::Tab;
        let mut a = app("shared");
        a.status.lock().unwrap().avatar = Some("Shared avatar".into());
        let ctx_a = egui::Context::default();
        let ctx_b = egui::Context::default();
        install_style(&ctx_a);
        install_style(&ctx_b);
        let (mut win, mut dash) = (Page::on(Tab::Sources), Page::on(Tab::Settings));
        let raw = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1067.0, 600.0),
            )),
            ..Default::default()
        };
        // The window's page changes a setting...
        let before = a.settings.clone();
        a.settings.sources.beyond = !before.sources.beyond;
        let _ = ctx_a.run(raw(), |c| a.frame(&mut win, c));
        // ...and the dashboard's next frame renders (and keeps) the same state.
        let _ = ctx_b.run(raw(), |c| a.frame(&mut dash, c));
        assert_eq!(a.settings.sources.beyond, !before.sources.beyond);
        assert_ne!(win.tab, dash.tab, "each renderer keeps its own tab");
    }
}
