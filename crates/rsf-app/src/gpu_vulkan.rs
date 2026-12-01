//! wgpu on Vulkan for the desktop window *and* SteamVR on Linux.
//!
//! SteamVR copies the dashboard image on *our* device and queue, so the
//! `VkInstance` / `VkDevice` must have the extensions it asks for
//! (`IVRCompositor::GetVulkan{Instance,Device}ExtensionsRequired`:
//! external memory / semaphores). wgpu 0.19 can't be told to enable extra
//! ones, so the instance, device and queue are made here with ash, the way
//! wgpu-hal's own `open` does, then handed to wgpu (`*_from_hal`).
//!
//! One device serves the winit window (a surface) and the dashboard
//! panel. It is made before either exists and before SteamVR need be
//! running, so SteamVR's exact extension list isn't known yet:
//!
//! - the instance carries wgpu's surface extensions (`VK_KHR_surface` and
//!   the X11 / Wayland ones the driver offers), so any window can present;
//! - on top of those, the external-memory / external-semaphore extensions
//!   SteamVR on Linux has asked for so far are enabled whenever the
//!   driver offers them ([`STEAMVR_INSTANCE`], [`STEAMVR_DEVICE`]);
//!   `RSF_VK_INSTANCE_EXTENSIONS` / `RSF_VK_DEVICE_EXTENSIONS` (space
//!   separated) add more;
//! - the GPU is the discrete one (else integrated); `RSF_GPU` (a part of
//!   the GPU's name) overrides it;
//! - the queue family is the first graphics one, normally family 0, which
//!   is also the only one wgpu asks about presenting to a window;
//! - when SteamVR connects, [`check_steamvr`] compares what it asks for
//!   with what was enabled and says exactly what is missing. That costs
//!   the dashboard tab only; the window never depends on it.
//!
//! Needs real hardware to prove; nothing here runs without a Vulkan
//! driver (and, for the dashboard, SteamVR).

use anyhow::{anyhow, bail, Context, Result};
use ash::vk;
use rsf_openvr::{OpenVr, VulkanImage};
use std::ffi::{c_void, CStr, CString};
use wgpu_hal::api::Vulkan;

/// Instance extensions enabled when offered, on top of wgpu's own.
const STEAMVR_INSTANCE: &[&str] = &[
    "VK_KHR_external_memory_capabilities",
    "VK_KHR_external_semaphore_capabilities",
    "VK_KHR_external_fence_capabilities",
    "VK_KHR_get_physical_device_properties2",
];

/// Device extensions enabled when offered: `(name, needs)`. One is only
/// added when the extension it needs is enabled too.
const STEAMVR_DEVICE: &[(&str, Option<&str>)] = &[
    ("VK_KHR_external_memory", None),
    ("VK_KHR_external_memory_fd", Some("VK_KHR_external_memory")),
    (
        "VK_EXT_external_memory_dma_buf",
        Some("VK_KHR_external_memory_fd"),
    ),
    ("VK_KHR_external_semaphore", None),
    (
        "VK_KHR_external_semaphore_fd",
        Some("VK_KHR_external_semaphore"),
    ),
    ("VK_KHR_get_memory_requirements2", None),
    (
        "VK_KHR_dedicated_allocation",
        Some("VK_KHR_get_memory_requirements2"),
    ),
    // Asked for by the Steam Frame's SteamVR (2026-12-01); without them
    // it refused the dashboard tab.
    ("VK_KHR_timeline_semaphore", None),
    ("VK_KHR_image_format_list", None),
];

/// Leak a name so it can live as the `&'static CStr` wgpu-hal wants (a few
/// short strings, once per run).
fn leak(name: &str) -> Option<&'static CStr> {
    CString::new(name)
        .ok()
        .map(|c| &*Box::leak(c.into_boxed_c_str()))
}

/// `extra` entries not already in `have`, as static names; the ones
/// `available` doesn't offer come back separately.
fn merge_extensions(
    have: &mut Vec<&'static CStr>,
    extra: &[String],
    available: impl Fn(&CStr) -> bool,
) -> Vec<String> {
    let mut missing = Vec::new();
    for e in extra {
        let Some(c) = leak(e) else { continue };
        if have.contains(&c) {
            continue;
        }
        if available(c) {
            have.push(c);
        } else {
            missing.push(e.clone());
        }
    }
    missing
}

/// The device extensions to add: [`STEAMVR_DEVICE`] plus the user's
/// `extra`, those `available` and not in `have` yet, each only when the
/// one it needs is enabled too (in `have`, or added before it).
fn wanted_device_extensions(
    have: &[&'static CStr],
    extra: &[String],
    available: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let enabled = |out: &[String], n: &str| {
        out.iter().any(|o| o == n) || have.iter().any(|h| h.to_str() == Ok(n))
    };
    for (name, needs) in STEAMVR_DEVICE {
        let ok = available(name) && needs.is_none_or(|n| enabled(&out, n));
        if ok && !enabled(&out, name) {
            out.push((*name).to_owned());
        }
    }
    for e in extra {
        if available(e) && !enabled(&out, e) {
            out.push(e.clone());
        }
    }
    out
}

/// The names in an environment variable (space separated).
fn env_list(var: &str) -> Vec<String> {
    std::env::var(var)
        .map(|v| v.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Which GPU: `(name, type)` per candidate. `want` (a part of the name,
/// any case) wins; else discrete, then integrated, then anything.
fn pick_gpu(gpus: &[(String, vk::PhysicalDeviceType)], want: Option<&str>) -> Option<usize> {
    let want = want.map(str::trim).filter(|w| !w.is_empty());
    if let Some(w) = want {
        let w = w.to_lowercase();
        if let Some(i) = gpus.iter().position(|(n, _)| n.to_lowercase().contains(&w)) {
            return Some(i);
        }
        tracing::warn!("RSF_GPU={w}: no GPU by that name; choosing one");
    }
    let rank = |t: vk::PhysicalDeviceType| match t {
        vk::PhysicalDeviceType::DISCRETE_GPU => 0,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        _ => 3,
    };
    (0..gpus.len()).min_by_key(|i| (rank(gpus[*i].1), *i))
}

/// What the device was made with, for [`check_steamvr`] and the log.
pub struct VkInfo {
    pub name: String,
    pub instance: u64,
    pub physical_device: u64,
    pub instance_exts: Vec<String>,
    pub device_exts: Vec<String>,
}

pub struct Opened {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: VkInfo,
}

/// A wgpu device that can present to a window and be read by SteamVR.
pub fn open() -> Result<Opened> {
    use ash::vk::Handle;
    let flags = wgpu::InstanceFlags::empty().with_env();

    // ── Instance
    // SAFETY: loads the system's Vulkan loader.
    let entry = unsafe { ash::Entry::load() }.context("no Vulkan loader (libvulkan.so.1)")?;
    let api_version = entry
        .try_enumerate_instance_version()
        .ok()
        .flatten()
        .unwrap_or(vk::API_VERSION_1_0);
    let mut inst_exts = wgpu_hal::vulkan::Instance::desired_extensions(&entry, api_version, flags)
        .map_err(|e| anyhow!("Vulkan instance extensions: {e}"))?;
    let offered: Vec<vk::ExtensionProperties> = entry
        .enumerate_instance_extension_properties(None)
        .context("listing Vulkan instance extensions")?;
    let mut want: Vec<String> = STEAMVR_INSTANCE.iter().map(|s| (*s).to_owned()).collect();
    want.extend(env_list("RSF_VK_INSTANCE_EXTENSIONS"));
    let missing = merge_extensions(&mut inst_exts, &want, |n| {
        offered
            .iter()
            .any(|o| unsafe { CStr::from_ptr(o.extension_name.as_ptr()) } == n)
    });
    if !missing.is_empty() {
        tracing::info!("the Vulkan driver doesn't offer instance extensions {missing:?}");
    }
    let app_name = CString::new("RSFaceTracking")?;
    let engine = c"wgpu-hal";
    let app_info = vk::ApplicationInfo::builder()
        .application_name(&app_name)
        .application_version(1)
        .engine_name(engine)
        .engine_version(2)
        // As wgpu-hal does: 1.0 unless the loader knows 1.1+.
        .api_version(if api_version < vk::API_VERSION_1_1 {
            vk::API_VERSION_1_0
        } else {
            vk::API_VERSION_1_3
        });
    let names: Vec<*const std::os::raw::c_char> = inst_exts.iter().map(|e| e.as_ptr()).collect();
    let info = vk::InstanceCreateInfo::builder()
        .application_info(&app_info)
        .enabled_extension_names(&names);
    let instance_exts: Vec<String> = inst_exts
        .iter()
        .map(|e| e.to_string_lossy().into_owned())
        .collect();
    // SAFETY: valid create info; the names are 'static.
    let raw_instance = unsafe { entry.create_instance(&info, None) }.context("vkCreateInstance")?;
    let instance_handle = raw_instance.handle().as_raw();
    // SAFETY: the instance was made from `entry` with exactly `inst_exts`
    // (a superset of desired_extensions) and `flags`; `Some` guard makes
    // wgpu-hal destroy it.
    let hal_instance = unsafe {
        wgpu_hal::vulkan::Instance::from_raw(
            entry,
            raw_instance.clone(),
            api_version,
            0,
            None,
            inst_exts,
            flags,
            false,
            Some(Box::new(())),
        )
    }
    .map_err(|e| anyhow!("wrapping the Vulkan instance: {e}"))?;

    // ── Physical device
    // SAFETY: plain enumeration on a live instance.
    let phds =
        unsafe { raw_instance.enumerate_physical_devices() }.context("listing Vulkan devices")?;
    let gpus: Vec<(String, vk::PhysicalDeviceType)> = phds
        .iter()
        .map(|p| {
            // SAFETY: handles from enumerate_physical_devices.
            let pr = unsafe { raw_instance.get_physical_device_properties(*p) };
            let name = unsafe { CStr::from_ptr(pr.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            (name, pr.device_type)
        })
        .collect();
    tracing::info!("Vulkan GPUs: {gpus:?}");
    let phd = pick_gpu(&gpus, std::env::var("RSF_GPU").ok().as_deref())
        .map(|i| phds[i])
        .ok_or_else(|| anyhow!("no Vulkan GPU"))?;
    let exposed = hal_instance
        .expose_adapter(phd)
        .ok_or_else(|| anyhow!("wgpu can't use this Vulkan GPU"))?;
    tracing::info!(
        "Vulkan GPU: {} ({:?})",
        exposed.info.name,
        exposed.info.device_type
    );

    // ── Device
    let features = wgpu::Features::empty();
    let mut dev_exts = exposed.adapter.required_device_extensions(features);
    let caps = exposed.adapter.physical_device_capabilities();
    let extra = wanted_device_extensions(&dev_exts, &env_list("RSF_VK_DEVICE_EXTENSIONS"), |n| {
        leak(n).is_some_and(|c| caps.supports_extension(c))
    });
    merge_extensions(&mut dev_exts, &extra, |_| true);
    let mut phd_features = exposed
        .adapter
        .physical_device_features(&dev_exts, features);
    // The first graphics queue family: family 0 on desktop drivers, and
    // the only one wgpu asks about presenting (`surface_capabilities`).
    // SAFETY: valid physical device.
    let family = unsafe { raw_instance.get_physical_device_queue_family_properties(phd) }
        .iter()
        .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        .ok_or_else(|| anyhow!("no graphics queue on this GPU"))? as u32;
    let queue_info = vk::DeviceQueueCreateInfo::builder()
        .queue_family_index(family)
        .queue_priorities(&[1.0])
        .build();
    let infos = [queue_info];
    let dev_names: Vec<*const std::os::raw::c_char> = dev_exts.iter().map(|e| e.as_ptr()).collect();
    let pre = vk::DeviceCreateInfo::builder()
        .queue_create_infos(&infos)
        .enabled_extension_names(&dev_names);
    let create = phd_features.add_to_device_create_builder(pre).build();
    // SAFETY: valid create info; extension names are 'static.
    let raw_device =
        unsafe { raw_instance.create_device(phd, &create, None) }.context("vkCreateDevice")?;
    let device_exts: Vec<String> = dev_exts
        .iter()
        .map(|e| e.to_string_lossy().into_owned())
        .collect();
    // SAFETY: the device was made from this adapter with its required
    // extensions (plus ours), `physical_device_features` and `family`.
    let open_device = unsafe {
        exposed
            .adapter
            .device_from_raw(raw_device, true, &dev_exts, features, family, 0)
    }
    .map_err(|e| anyhow!("wrapping the Vulkan device: {e:?}"))?;
    let name = exposed.info.name.clone();

    // ── Into wgpu
    // SAFETY: everything above was created from `hal_instance`.
    let instance = unsafe { wgpu::Instance::from_hal::<Vulkan>(hal_instance) };
    let adapter = unsafe { instance.create_adapter_from_hal::<Vulkan>(exposed) };
    let (device, queue) = unsafe {
        adapter.create_device_from_hal::<Vulkan>(
            open_device,
            &wgpu::DeviceDescriptor {
                label: Some("rsfacetracking"),
                required_features: features,
                required_limits: wgpu::Limits::default(),
            },
            None,
        )
    }
    .context("creating the wgpu device")?;
    Ok(Opened {
        instance,
        adapter,
        device,
        queue,
        info: VkInfo {
            name,
            instance: instance_handle,
            physical_device: phd.as_raw(),
            instance_exts,
            device_exts,
        },
    })
}

/// SteamVR's names that `enabled` lacks.
fn missing_from(wanted: &[String], enabled: &[String]) -> Vec<String> {
    wanted
        .iter()
        .filter(|w| !enabled.contains(w))
        .cloned()
        .collect()
}

/// Can SteamVR read this device's images? Compares what its compositor
/// asks for (instance and device extensions, the GPU the headset is on)
/// with what [`open`] made. An error says what to do about it; the
/// desktop window is unaffected either way.
pub fn check_steamvr(info: &VkInfo, vr: &OpenVr) -> Result<()> {
    let comp = vr.compositor().context("IVRCompositor")?;
    let want_i = comp.vulkan_instance_extensions();
    // SAFETY: the physical device handle is live (our device holds it).
    let want_d =
        unsafe { comp.vulkan_device_extensions(info.physical_device as usize as *mut c_void) };
    tracing::info!("SteamVR wants instance extensions {want_i:?}, device extensions {want_d:?}");
    let (mi, md) = (
        missing_from(&want_i, &info.instance_exts),
        missing_from(&want_d, &info.device_exts),
    );
    if !mi.is_empty() || !md.is_empty() {
        bail!(
            "SteamVR needs Vulkan extensions the GPU device wasn't made with \
             (instance {mi:?}, device {md:?}). Start RSFaceTracking with \
             RSF_VK_INSTANCE_EXTENSIONS=\"{}\" RSF_VK_DEVICE_EXTENSIONS=\"{}\" \
             and tell us about it",
            mi.join(" "),
            md.join(" ")
        );
    }
    let system = vr.system().context("IVRSystem")?;
    // SAFETY: the instance handle is live (wgpu's instance holds it).
    let out = unsafe { system.vulkan_output_device(info.instance as usize as *mut c_void) };
    match out {
        Some(p) if p != info.physical_device => bail!(
            "the headset is on a different GPU than {} (set RSF_GPU to a part of its name)",
            info.name
        ),
        _ => Ok(()),
    }
}

/// The raw Vulkan handles SteamVR wants for `tex` (a texture of `device`).
pub fn image_for_steamvr(
    device: &wgpu::Device,
    tex: &wgpu::Texture,
    size: [u32; 2],
) -> Result<VulkanImage> {
    let mut image = None;
    // SAFETY: only reads the VkImage handle; nothing is destroyed.
    unsafe {
        tex.as_hal::<Vulkan, _>(|t| image = t.map(|t| t.raw_handle()));
    }
    let image = image.ok_or_else(|| anyhow!("the texture isn't a Vulkan image"))?;
    // SAFETY: only reads handles from the hal device.
    let handles = unsafe {
        device.as_hal::<Vulkan, _, _>(|d| {
            d.map(|d| {
                (
                    d.raw_device().handle(),
                    d.raw_physical_device(),
                    d.shared_instance().raw_instance().handle(),
                    d.raw_queue(),
                    d.queue_family_index(),
                )
            })
        })
    }
    .flatten()
    .ok_or_else(|| anyhow!("wgpu isn't on Vulkan"))?;
    use ash::vk::Handle;
    Ok(VulkanImage {
        image: image.as_raw(),
        device: handles.0.as_raw() as *mut c_void,
        physical_device: handles.1.as_raw() as *mut c_void,
        instance: handles.2.as_raw() as *mut c_void,
        queue: handles.3.as_raw() as *mut c_void,
        queue_family_index: handles.4,
        width: size[0],
        height: size[1],
        format: vk::Format::B8G8R8A8_UNORM.as_raw() as u32,
    })
}

#[cfg(test)]
mod frame_requirements {
    /// What a Steam Frame's own SteamVR asked for (2026-12-01 log): all of
    /// it must be in the lists we enable before SteamVR connects.
    #[test]
    fn covers_what_the_steam_frame_asks_for() {
        let device = [
            "VK_KHR_external_memory",
            "VK_KHR_external_semaphore",
            "VK_KHR_timeline_semaphore",
            "VK_KHR_dedicated_allocation",
            "VK_KHR_get_memory_requirements2",
            "VK_KHR_external_memory_fd",
            "VK_KHR_external_semaphore_fd",
            "VK_KHR_image_format_list",
        ];
        for d in device {
            assert!(
                super::STEAMVR_DEVICE.iter().any(|(n, _)| *n == d),
                "device {d}"
            );
        }
        // VK_KHR_surface comes from wgpu itself.
        for i in [
            "VK_KHR_external_memory_capabilities",
            "VK_KHR_get_physical_device_properties2",
            "VK_KHR_external_fence_capabilities",
            "VK_KHR_external_semaphore_capabilities",
        ] {
            assert!(super::STEAMVR_INSTANCE.contains(&i), "instance {i}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_only_new_and_available_extensions() {
        let khr = c"VK_KHR_external_memory";
        let mut have = vec![khr];
        let extra = vec![
            "VK_KHR_external_memory".to_owned(),
            "VK_KHR_external_memory_fd".to_owned(),
            "VK_made_up".to_owned(),
        ];
        let missing = merge_extensions(&mut have, &extra, |n| n.to_bytes().ends_with(b"_fd"));
        assert_eq!(have.len(), 2);
        assert_eq!(have[1].to_str().unwrap(), "VK_KHR_external_memory_fd");
        assert_eq!(missing, vec!["VK_made_up".to_owned()]);
    }

    #[test]
    fn steamvr_extensions_come_with_what_they_need() {
        // A driver with everything: all of them, needs before users.
        let all = wanted_device_extensions(&[], &[], |_| true);
        assert_eq!(all.len(), STEAMVR_DEVICE.len());
        let at = |n: &str| all.iter().position(|e| e == n).unwrap();
        assert!(at("VK_KHR_external_memory") < at("VK_KHR_external_memory_fd"));
        assert!(at("VK_KHR_external_memory_fd") < at("VK_EXT_external_memory_dma_buf"));
        // No external_memory: nothing that needs it comes along.
        let some = wanted_device_extensions(&[], &[], |n| n != "VK_KHR_external_memory");
        assert!(!some.iter().any(|e| e.contains("memory_fd")));
        assert!(!some.iter().any(|e| e.contains("dma_buf")));
        assert!(some.contains(&"VK_KHR_external_semaphore_fd".to_owned()));
        // Already enabled ones aren't repeated; the user's extras are added.
        let have = [c"VK_KHR_external_memory"];
        let with = wanted_device_extensions(&have, &["VK_KHR_foo".to_owned()], |n| {
            n != "VK_KHR_external_semaphore"
        });
        assert!(!with.contains(&"VK_KHR_external_memory".to_owned()));
        assert!(with.contains(&"VK_KHR_external_memory_fd".to_owned()));
        assert!(with.contains(&"VK_KHR_foo".to_owned()));
        assert!(!with.contains(&"VK_KHR_external_semaphore_fd".to_owned()));
    }

    #[test]
    fn the_gpu_is_chosen_by_name_else_by_kind() {
        use vk::PhysicalDeviceType as T;
        let gpus = vec![
            ("llvmpipe (LLVM 17)".to_owned(), T::CPU),
            ("AMD Radeon Graphics".to_owned(), T::INTEGRATED_GPU),
            ("NVIDIA GeForce RTX 4070".to_owned(), T::DISCRETE_GPU),
            ("AMD Radeon RX 7800 XT".to_owned(), T::DISCRETE_GPU),
        ];
        assert_eq!(pick_gpu(&gpus, None), Some(2), "first discrete");
        assert_eq!(pick_gpu(&gpus, Some("rx 7800")), Some(3), "by name");
        assert_eq!(pick_gpu(&gpus, Some("  ")), Some(2), "blank is ignored");
        assert_eq!(pick_gpu(&gpus, Some("nothing")), Some(2), "unknown name");
        assert_eq!(pick_gpu(&gpus[..2], None), Some(1), "integrated over cpu");
        assert_eq!(pick_gpu(&[], None), None);
    }

    #[test]
    fn missing_extensions_are_listed() {
        let have = vec!["a".to_owned(), "b".to_owned()];
        let want = vec!["b".to_owned(), "c".to_owned()];
        assert_eq!(missing_from(&want, &have), vec!["c".to_owned()]);
        assert!(missing_from(&[], &have).is_empty());
    }
}
