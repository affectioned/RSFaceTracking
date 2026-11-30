//! How the desktop window, the SteamVR dashboard and the process fit
//! together: who asks whom to do what, and the rules for closing.
//!
//! One process, one shared [`crate::app::App`]. The desktop window lives on
//! the main thread (winit's event loop), the SteamVR loop on its own thread;
//! they reach each other through a [`Control`] (flags + a wake-up for the
//! window's event loop). A second launch reaches the running copy through a
//! named event ([`ShowSignal`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Something for the window's event loop to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// Open the window, or bring it to the front (a second launch).
    Show,
    /// Leave: SteamVR quit, or "Restart now" started the new copy.
    Quit,
}

/// What can end the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The window's close button.
    WindowClosed,
    /// SteamVR is quitting.
    SteamVrQuit,
}

/// The window and the dashboard are one app. Closing the window quits it,
/// SteamVR running or not (the dashboard tab goes, the bridge stops,
/// settings are saved). SteamVR quitting takes the app along if it was
/// connected to SteamVR at any point this session (`steamvr_seen`); a
/// desktop-only session, where SteamVR never ran, has nothing to follow
/// and runs until its window is closed.
pub fn quits_on(ending: Ending, steamvr_seen: bool) -> bool {
    match ending {
        Ending::WindowClosed => true,
        Ending::SteamVrQuit => steamvr_seen,
    }
}

type Waker = Box<dyn Fn(Wake) + Send + Sync>;

pub struct Control {
    /// SteamVR was connected at some point this session.
    pub steamvr_seen: AtomicBool,
    /// The process is leaving: the SteamVR thread should wind down.
    pub quit: AtomicBool,
    wake: Mutex<Option<Waker>>,
}

impl Control {
    pub fn new() -> Control {
        Control {
            steamvr_seen: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            wake: Mutex::new(None),
        }
    }

    pub fn set_waker(&self, f: impl Fn(Wake) + Send + Sync + 'static) {
        if let Ok(mut w) = self.wake.lock() {
            *w = Some(Box::new(f));
        }
    }

    /// Tell the window's event loop (no-op before it's up).
    pub fn wake(&self, what: Wake) {
        if let Ok(w) = self.wake.lock() {
            if let Some(f) = w.as_ref() {
                f(what);
            }
        }
    }

    /// The SteamVR dashboard came up.
    pub fn steamvr_connected(&self) {
        self.steamvr_seen.store(true, Ordering::Relaxed);
    }

    pub fn quits_on(&self, ending: Ending) -> bool {
        quits_on(ending, self.steamvr_seen.load(Ordering::Relaxed))
    }

    pub fn should_quit(&self) -> bool {
        self.quit.load(Ordering::Relaxed)
    }
}

/// "Show your window", from a second launch to the running copy: a named
/// auto-reset event the running copy waits on.
#[cfg(windows)]
pub struct ShowSignal(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
pub const SHOW_EVENT: &str = "Local\\RSFaceTracking.show-window";

// SAFETY: an event handle may be waited on from any thread.
#[cfg(windows)]
unsafe impl Send for ShowSignal {}

#[cfg(windows)]
impl ShowSignal {
    /// The running copy's side: create the event (kept for the process).
    pub fn create(name: &str) -> Option<ShowSignal> {
        use windows::core::HSTRING;
        use windows::Win32::System::Threading::CreateEventW;
        // SAFETY: a named auto-reset event, closed on drop.
        unsafe { CreateEventW(None, false, false, &HSTRING::from(name)) }
            .ok()
            .map(ShowSignal)
    }

    /// Wait up to `ms` (`u32::MAX`: for ever); true when signalled.
    pub fn wait(&self, ms: u32) -> bool {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: our own event handle.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }

    /// The second launch's side: signal the running copy. False when
    /// there's no such copy (yet).
    pub fn notify(name: &str) -> bool {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        // SAFETY: open, set and close a named event.
        unsafe {
            let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) else {
                return false;
            };
            let ok = SetEvent(h).is_ok();
            let _ = CloseHandle(h);
            ok
        }
    }

    /// Wake `ctl`'s window every time a second launch signals, on a thread
    /// of its own.
    pub fn forward_to(self, ctl: std::sync::Arc<Control>) {
        let _ = std::thread::Builder::new()
            .name("show-window".into())
            .spawn(move || loop {
                if self.wait(u32::MAX) {
                    ctl.wake(Wake::Show);
                }
            });
    }
}

#[cfg(windows)]
impl Drop for ShowSignal {
    fn drop(&mut self) {
        // SAFETY: our handle.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// A second launch: ask the running copy to show its window (it may still
/// be starting: try for a couple of seconds).
#[cfg(windows)]
pub fn show_running_window() -> bool {
    for _ in 0..40 {
        if ShowSignal::notify(SHOW_EVENT) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

#[cfg(not(windows))]
pub fn show_running_window() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn decision_table_for_what_ends_the_app() {
        use Ending::*;
        // (ending, SteamVR seen this session) -> the app quits
        for (ending, seen, quits) in [
            (WindowClosed, false, true), // desktop only: close = quit
            (WindowClosed, true, true),  // with SteamVR: still quit, no hide
            (SteamVrQuit, true, true),   // followed SteamVR out
            (SteamVrQuit, false, false), // never ran: nothing to follow
        ] {
            assert_eq!(quits_on(ending, seen), quits, "{ending:?} seen={seen}");
        }
    }

    #[test]
    fn control_remembers_that_steamvr_was_connected() {
        let c = Control::new();
        assert!(!c.quits_on(Ending::SteamVrQuit));
        assert!(c.quits_on(Ending::WindowClosed));
        c.steamvr_connected();
        assert!(c.quits_on(Ending::SteamVrQuit));
    }

    #[test]
    fn wake_reaches_the_window_loop() {
        let c = Control::new();
        c.wake(Wake::Show); // nobody listening: nothing happens
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        c.set_waker(move |w| s.lock().unwrap().push(w));
        c.wake(Wake::Show);
        c.wake(Wake::Quit);
        assert_eq!(*seen.lock().unwrap(), vec![Wake::Show, Wake::Quit]);
    }

    #[cfg(windows)]
    #[test]
    fn a_second_launch_signals_the_running_copy() {
        let name = format!("Local\\RSFaceTracking.test-show-{}", std::process::id());
        assert!(!ShowSignal::notify(&name), "nobody running yet");
        let running = ShowSignal::create(&name).expect("event");
        assert!(!running.wait(10), "quiet until signalled");
        assert!(ShowSignal::notify(&name), "second launch finds it");
        assert!(running.wait(1000), "the running copy wakes");
        assert!(!running.wait(10), "auto-reset: one signal, one wake");
        // Two quick launches may coalesce into one wake; never lost.
        assert!(ShowSignal::notify(&name));
        assert!(ShowSignal::notify(&name));
        assert!(running.wait(1000));
    }

    #[cfg(windows)]
    #[test]
    fn forwarded_signal_wakes_the_loop() {
        let name = format!("Local\\RSFaceTracking.test-fwd-{}", std::process::id());
        let ctl = Arc::new(Control::new());
        let seen = Arc::new(Mutex::new(0u32));
        let s = seen.clone();
        ctl.set_waker(move |w| {
            if w == Wake::Show {
                *s.lock().unwrap() += 1;
            }
        });
        ShowSignal::create(&name).unwrap().forward_to(ctl);
        assert!(ShowSignal::notify(&name));
        for _ in 0..100 {
            if *seen.lock().unwrap() > 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("the window was never woken");
    }
}
