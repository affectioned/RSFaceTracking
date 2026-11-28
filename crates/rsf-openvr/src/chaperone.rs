//! Playspace: IVRChaperone (live play area, zero-pose reset) and
//! IVRChaperoneSetup (the working copy that moves the universe).
//!
//! Moving the playspace means rewriting the standing (and seated) zero
//! pose, the transform from the universe origin to raw tracking space,
//! and committing it to the live config. Every app, including SteamVR's
//! own bounds, sees the new origin from the next frame.

use crate::sys::{self, HmdMatrix34_t, HmdQuad_t};
use crate::{OpenVr, OpenVrError};

pub use sys::HmdQuad_t as Quad;

pub struct Chaperone<'a> {
    table: *const sys::IVRChaperoneFnTable,
    _parent: std::marker::PhantomData<&'a OpenVr>,
}

pub struct ChaperoneSetup<'a> {
    table: *const sys::IVRChaperoneSetupFnTable,
    _parent: std::marker::PhantomData<&'a OpenVr>,
}

/// Which config [`ChaperoneSetup::commit`] writes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ConfigFile {
    /// What the compositor and every app use; persisted by SteamVR.
    Live,
    /// Temporary; never written to disk.
    Temp,
}

impl ConfigFile {
    fn raw(self) -> sys::EChaperoneConfigFile {
        match self {
            ConfigFile::Live => sys::EChaperoneConfigFile_Live,
            ConfigFile::Temp => sys::EChaperoneConfigFile_Temp,
        }
    }
}

/// Tracking universe for zero-pose reads and writes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Universe {
    Seated,
    Standing,
}

impl OpenVr {
    pub fn chaperone(&self) -> Result<Chaperone<'_>, OpenVrError> {
        let ptr = self.interface(sys::IVRChaperone_FnTable_Version)?;
        Ok(Chaperone {
            table: ptr as *const _,
            _parent: std::marker::PhantomData,
        })
    }

    pub fn chaperone_setup(&self) -> Result<ChaperoneSetup<'_>, OpenVrError> {
        let ptr = self.interface(sys::IVRChaperoneSetup_FnTable_Version)?;
        Ok(ChaperoneSetup {
            table: ptr as *const _,
            _parent: std::marker::PhantomData,
        })
    }
}

impl Chaperone<'_> {
    fn t(&self) -> &sys::IVRChaperoneFnTable {
        // SAFETY: the runtime's table, valid while OpenVr lives.
        unsafe { &*self.table }
    }

    /// Room setup has been done and the chaperone is usable.
    pub fn calibrated(&self) -> bool {
        // SAFETY: slot 0, no arguments.
        unsafe { (self.t().GetCalibrationState)() == sys::ChaperoneCalibrationState_OK }
    }

    /// Play area width × depth in metres.
    pub fn play_area_size(&self) -> Option<(f32, f32)> {
        let (mut x, mut z) = (0.0, 0.0);
        // SAFETY: slot 1; valid out-pointers.
        unsafe { (self.t().GetPlayAreaSize)(&mut x, &mut z) }.then_some((x, z))
    }

    /// Re-read the live config (after another app changed it).
    pub fn reload(&self) {
        // SAFETY: slot 3, no arguments.
        unsafe { (self.t().ReloadInfo)() }
    }

    /// SteamVR's own recenter: the current head position and heading
    /// become the centre of `u`.
    pub fn recenter(&self, u: Universe) {
        let o = match u {
            Universe::Seated => sys::ETrackingUniverseOrigin_Seated,
            Universe::Standing => sys::ETrackingUniverseOrigin_Standing,
        };
        // SAFETY: slot 8.
        unsafe { (self.t().ResetZeroPose)(o) }
    }

    pub fn bounds_visible(&self) -> bool {
        // SAFETY: slot 6, no arguments.
        unsafe { (self.t().AreBoundsVisible)() }
    }

    /// Keep the chaperone bounds drawn (or let SteamVR decide again).
    pub fn force_bounds_visible(&self, on: bool) {
        // SAFETY: slot 7.
        unsafe { (self.t().ForceBoundsVisible)(on) }
    }
}

impl ChaperoneSetup<'_> {
    fn t(&self) -> &sys::IVRChaperoneSetupFnTable {
        // SAFETY: the runtime's table, valid while OpenVr lives.
        unsafe { &*self.table }
    }

    /// Write the working copy to `file`. False if SteamVR refused.
    pub fn commit(&self, file: ConfigFile) -> bool {
        // SAFETY: slot 0.
        unsafe { (self.t().CommitWorkingCopy)(file.raw()) }
    }

    /// Throw the working copy away (back to live).
    pub fn revert(&self) {
        // SAFETY: slot 1, no arguments.
        unsafe { (self.t().RevertWorkingCopy)() }
    }

    /// Reload the working copy from `file` (picks up changes made by
    /// SteamVR or other apps since).
    pub fn reload_from_disk(&self, file: ConfigFile) {
        // SAFETY: slot 13.
        unsafe { (self.t().ReloadFromDisk)(file.raw()) }
    }

    /// Working zero pose: universe origin → raw tracking.
    pub fn working_zero_pose(&self, u: Universe) -> Option<HmdMatrix34_t> {
        let mut m = HmdMatrix34_t { m: [[0.0; 4]; 3] };
        // SAFETY: slots 6 / 7; valid out-pointer.
        let ok = unsafe {
            match u {
                Universe::Seated => (self.t().GetWorkingSeatedZeroPoseToRawTrackingPose)(&mut m),
                Universe::Standing => {
                    (self.t().GetWorkingStandingZeroPoseToRawTrackingPose)(&mut m)
                }
            }
        };
        ok.then_some(m)
    }

    pub fn set_working_zero_pose(&self, u: Universe, m: &HmdMatrix34_t) {
        // SAFETY: slots 11 / 12; `m` outlives the call.
        unsafe {
            match u {
                Universe::Seated => (self.t().SetWorkingSeatedZeroPoseToRawTrackingPose)(m),
                Universe::Standing => (self.t().SetWorkingStandingZeroPoseToRawTrackingPose)(m),
            }
        }
    }

    /// Collision bounds (wall quads) of the working copy, in standing space.
    pub fn working_bounds(&self) -> Vec<HmdQuad_t> {
        self.bounds(false)
    }

    /// Collision bounds of the live config, in standing space.
    pub fn live_bounds(&self) -> Vec<HmdQuad_t> {
        self.bounds(true)
    }

    fn bounds(&self, live: bool) -> Vec<HmdQuad_t> {
        let f = if live {
            self.t().GetLiveCollisionBoundsInfo
        } else {
            self.t().GetWorkingCollisionBoundsInfo
        };
        let mut n = 0u32;
        // SAFETY: slots 4 / 5. First call with a null buffer asks for
        // the count; the second fills exactly that many quads.
        unsafe {
            f(std::ptr::null_mut(), &mut n);
            if n == 0 {
                return Vec::new();
            }
            let mut v = vec![HmdQuad_t::default(); n as usize];
            if !f(v.as_mut_ptr(), &mut n) {
                return Vec::new();
            }
            v.truncate(n as usize);
            v
        }
    }

    pub fn set_working_bounds(&self, quads: &[HmdQuad_t]) {
        let mut v = quads.to_vec();
        // SAFETY: slot 9; SteamVR copies the buffer during the call.
        unsafe { (self.t().SetWorkingCollisionBoundsInfo)(v.as_mut_ptr(), v.len() as u32) }
    }

    /// Working play area rectangle (4 corners, standing space).
    pub fn working_play_area(&self) -> Option<HmdQuad_t> {
        let mut q = HmdQuad_t::default();
        // SAFETY: slot 3; valid out-pointer.
        unsafe { (self.t().GetWorkingPlayAreaRect)(&mut q) }.then_some(q)
    }

    pub fn show_preview(&self, on: bool) {
        // SAFETY: slots 17 / 18, no arguments.
        unsafe {
            if on {
                (self.t().ShowWorkingSetPreview)()
            } else {
                (self.t().HideWorkingSetPreview)()
            }
        }
    }
}
