//! Bigscreen Beyond 2e: Bigscreen's eye-tracking client keeps the
//! session-local shared memory `VRCFTMemmapData` up to date (with its
//! "VRCFT" output on). Opened read-only; never created by us, so the
//! client never ends up writing into a block we made.

use rsf_core::beyond::Freshness;
#[cfg(windows)]
use rsf_core::beyond::MIN_LEN;

/// Largest block we read (the 2026 layout is 72 bytes).
#[cfg(windows)]
const MAX_LEN: usize = 128;

#[derive(Default)]
pub struct Beyond {
    #[cfg(windows)]
    view: Option<imp::View>,
    fresh: Freshness,
    retry_at: f64,
}

impl Beyond {
    /// A consistent snapshot of the block while it's being written, else
    /// None (also while closed: it reopens every 2 s).
    pub fn read(&mut self, now: f64) -> Option<Vec<u8>> {
        #[cfg(windows)]
        {
            if self.view.is_none() {
                if now < self.retry_at {
                    return None;
                }
                self.retry_at = now + 2.0;
                self.view = imp::View::open();
                if let Some(v) = &self.view {
                    tracing::info!("Bigscreen Beyond eye tracking found ({} bytes)", v.len);
                }
            }
            let v = self.view.as_ref()?;
            // No lock exists: read twice, take it when both agree.
            let (a, b) = (v.copy(), v.copy());
            if a != b {
                return None;
            }
            if !self.fresh.update(&a, now) {
                // Stopped changing: the client quit or its output is off.
                tracing::info!("Bigscreen Beyond eye tracking stopped");
                self.view = None;
                self.fresh = Freshness::default();
                self.retry_at = now + 2.0;
                return None;
            }
            Some(a)
        }
        #[cfg(not(windows))]
        {
            let _ = (now, &mut self.fresh, self.retry_at);
            None
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{MAX_LEN, MIN_LEN};
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
        MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
    };

    pub struct View {
        handle: HANDLE,
        addr: MEMORY_MAPPED_VIEW_ADDRESS,
        pub len: usize,
    }

    impl View {
        pub fn open() -> Option<View> {
            // SAFETY: read-only mapping of a named section; the view is
            // unmapped and the handle closed in Drop. Reads stay within
            // the region size VirtualQuery reports.
            unsafe {
                let handle =
                    OpenFileMappingW(FILE_MAP_READ.0, false, w!("VRCFTMemmapData")).ok()?;
                let addr = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
                if addr.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return None;
                }
                let mut info = MEMORY_BASIC_INFORMATION::default();
                let got = VirtualQuery(
                    Some(addr.Value),
                    &mut info,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                let len = if got == 0 {
                    0
                } else {
                    info.RegionSize.min(MAX_LEN)
                };
                if len < MIN_LEN {
                    let _ = UnmapViewOfFile(addr);
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(View { handle, addr, len })
            }
        }

        pub fn copy(&self) -> Vec<u8> {
            let mut out = vec![0u8; self.len];
            // SAFETY: `len` is within the mapped region (VirtualQuery).
            unsafe {
                std::ptr::copy_nonoverlapping(
                    self.addr.Value as *const u8,
                    out.as_mut_ptr(),
                    self.len,
                )
            };
            out
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            // SAFETY: both came from `open`.
            unsafe {
                let _ = UnmapViewOfFile(self.addr);
                let _ = CloseHandle(self.handle);
            }
        }
    }
}
