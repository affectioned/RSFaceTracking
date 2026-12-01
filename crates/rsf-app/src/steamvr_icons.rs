//! SteamVR's own device icons for the Sources cards.
//!
//! RSFaceTracking ships none of Valve's or the hardware makers' artwork:
//! the PNGs are read from the user's SteamVR install (found through
//! OpenVR's `openvrpaths.vrpath`) the first time a card is drawn, the
//! same files SteamVR shows for each headset. No SteamVR, or no such file:
//! the card keeps its drawn icon.

use std::path::{Path, PathBuf};

/// A headset a card can borrow SteamVR's icon for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    SteamFrame,
    Quest,
    Pico,
    ViveFocus,
    /// Bigscreen's own SteamVR driver, when it's registered.
    Beyond,
}

impl Device {
    fn key(self) -> &'static str {
        match self {
            Device::SteamFrame => "steamframe",
            Device::Quest => "quest",
            Device::Pico => "pico",
            Device::ViveFocus => "vivefocus",
            Device::Beyond => "beyond",
        }
    }

    /// (built-in driver folder, icon file) for the devices SteamVR ships.
    fn builtin(self) -> Option<(&'static str, &'static str)> {
        match self {
            Device::SteamFrame => Some(("vrlink", "headset_steamframe_ready")),
            Device::Quest => Some(("oculus", "quest_headset_ready")),
            Device::Pico => Some(("vrlink", "headset_pico4_ready")),
            Device::ViveFocus => Some(("vrlink", "headset_vivefocusvision_ready")),
            Device::Beyond => None,
        }
    }
}

/// Icons are a few KB; anything bigger isn't one.
const MAX_BYTES: u64 = 512 * 1024;
const MAX_SIDE: u32 = 512;

/// The PNG for `device` below the given SteamVR folders, `_2x` first.
fn locate(device: Device, runtime: &[PathBuf], external: &[PathBuf]) -> Option<PathBuf> {
    let pick = |icons: &Path, stem: &str| -> Option<PathBuf> {
        [format!("{stem}_2x.png"), format!("{stem}.png")]
            .into_iter()
            .map(|f| icons.join(f))
            .find(|p| p.is_file())
    };
    if let Some((driver, stem)) = device.builtin() {
        return runtime.iter().find_map(|rt| {
            pick(
                &rt.join("drivers")
                    .join(driver)
                    .join("resources")
                    .join("icons"),
                stem,
            )
        });
    }
    // Bigscreen: an external driver folder (or a SteamVR drivers folder)
    // named for it, with a headset "ready" icon in resources/icons.
    let named = |p: &Path| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            let n = n.to_ascii_lowercase();
            n.contains("bigscreen") || n.contains("beyond")
        })
    };
    let mut roots: Vec<PathBuf> = external.iter().filter(|p| named(p)).cloned().collect();
    for rt in runtime {
        if let Ok(rd) = std::fs::read_dir(rt.join("drivers")) {
            roots.extend(rd.flatten().map(|e| e.path()).filter(|p| named(p)));
        }
    }
    for root in roots {
        let icons = root.join("resources").join("icons");
        let Ok(rd) = std::fs::read_dir(&icons) else {
            continue;
        };
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with("ready_2x.png") || n.ends_with("ready.png"))
            .filter(|n| n.contains("headset") || n.contains("beyond") || n.contains("hmd"))
            .collect();
        // Shortest first: the plain `headset_…_ready` over `_low` variants;
        // `_2x` wins within a name.
        names.sort_by_key(|n| (n.replace("_2x", "").len(), !n.contains("_2x")));
        if let Some(n) = names.first() {
            return Some(icons.join(n));
        }
    }
    None
}

/// Decode a PNG (capped) to straight RGBA8.
fn decode(path: &Path) -> Option<egui::ColorImage> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    decode_png(&bytes)
}

fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(bytes);
    dec.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = dec.read_info().ok()?;
    let (w, h) = (r.info().width, r.info().height);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgba.len() == (w * h * 4) as usize)
        .then(|| egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
}

/// The icon's texture, loaded once per context (`None` is remembered too,
/// so a missing SteamVR costs one lookup).
pub fn texture(ctx: &egui::Context, device: Device) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("steamvr_icon", device.key()));
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return cached;
    }
    let (runtime, external) = rsf_openvr::steamvr_dirs();
    let tex = locate(device, &runtime, &external)
        .and_then(|p| decode(&p))
        .map(|img| {
            ctx.load_texture(
                format!("steamvr/{}", device.key()),
                img,
                egui::TextureOptions::LINEAR,
            )
        });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png() -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 2, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 255, 4, 5, 6, 128])
            .unwrap();
        out
    }

    #[test]
    fn decodes_rgba_png() {
        let img = decode_png(&tiny_png()).unwrap();
        assert_eq!(img.size, [2, 1]);
        assert!(decode_png(b"not a png").is_none());
    }

    #[test]
    fn missing_steamvr_finds_nothing() {
        let none: [PathBuf; 0] = [];
        for d in [
            Device::SteamFrame,
            Device::Quest,
            Device::Pico,
            Device::ViveFocus,
            Device::Beyond,
        ] {
            assert!(locate(d, &none, &none).is_none());
        }
        let bogus = [std::env::temp_dir().join("rsf-no-such-steamvr")];
        assert!(locate(Device::Quest, &bogus, &bogus).is_none());
    }

    #[test]
    fn prefers_2x_and_finds_bigscreen() {
        let root = std::env::temp_dir().join(format!("rsf-icons-{}", std::process::id()));
        let icons = root
            .join("drivers")
            .join("oculus")
            .join("resources")
            .join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("quest_headset_ready.png"), tiny_png()).unwrap();
        std::fs::write(icons.join("quest_headset_ready_2x.png"), tiny_png()).unwrap();
        let rt = [root.clone()];
        let p = locate(Device::Quest, &rt, &[]).unwrap();
        assert!(p.ends_with("quest_headset_ready_2x.png"));

        let bb = root.join("ext").join("bigscreen_beyond");
        let bi = bb.join("resources").join("icons");
        std::fs::create_dir_all(&bi).unwrap();
        std::fs::write(bi.join("headset_ready_low.png"), tiny_png()).unwrap();
        std::fs::write(bi.join("headset_ready.png"), tiny_png()).unwrap();
        let p = locate(Device::Beyond, &rt, &[bb]).unwrap();
        assert!(p.ends_with("headset_ready.png"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
