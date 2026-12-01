//! wgpu on Direct3D 12 (Windows) or Vulkan (Linux) and an egui panel
//! drawn into a texture SteamVR can read (the same zero-copy path
//! RSOverlay uses).

#[cfg(not(windows))]
#[path = "gpu_vulkan.rs"]
mod vulkan;

use anyhow::{anyhow, Context, Result};
use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard};

/// One wgpu device for the whole process: the desktop window and the
/// SteamVR dashboard share it (a second device costs tens of MB of VRAM).
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// What the Vulkan device was made with (Linux; `None` when wgpu made
    /// it itself, which SteamVR can't use).
    #[cfg(not(windows))]
    vk: Option<vulkan::VkInfo>,
    /// One thread at a time on the queue. SteamVR uses it too, inside
    /// `SetOverlayTexture`, and a Vulkan queue must not be used from two
    /// threads at once: presents and that call take this (submits too).
    queue_lock: Mutex<()>,
}

impl Gpu {
    /// The device for the whole process. Linux: Vulkan, made with the
    /// extensions SteamVR needs and able to present to the window (see
    /// `gpu_vulkan.rs`); wgpu's own device when that fails (the window
    /// still works, the dashboard won't).
    #[cfg(not(windows))]
    pub fn new() -> Result<Gpu> {
        match vulkan::open() {
            Ok(o) => Ok(Gpu {
                instance: o.instance,
                adapter: o.adapter,
                device: o.device,
                queue: o.queue,
                vk: Some(o.info),
                queue_lock: Mutex::new(()),
            }),
            Err(e) => {
                tracing::warn!(
                    "Vulkan setup for SteamVR failed ({e:#}); the dashboard tab won't work, the window should"
                );
                Gpu::plain()
            }
        }
    }

    #[cfg(windows)]
    pub fn new() -> Result<Gpu> {
        Gpu::plain()
    }

    /// Whether SteamVR (connected through `vr`) can use this device.
    /// Windows: always. Linux: its Vulkan extension lists and GPU are
    /// compared with the device's.
    #[cfg(windows)]
    pub fn check_steamvr(&self, _vr: &rsf_openvr::OpenVr) -> Result<()> {
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn check_steamvr(&self, vr: &rsf_openvr::OpenVr) -> Result<()> {
        let info = self
            .vk
            .as_ref()
            .ok_or_else(|| anyhow!("the GPU device wasn't made for SteamVR (see the log above)"))?;
        vulkan::check_steamvr(info, vr)
    }

    /// Hold this around anything that uses the queue outside wgpu's own
    /// calls: presenting, submitting, and handing a texture to SteamVR.
    pub fn queue_guard(&self) -> MutexGuard<'_, ()> {
        self.queue_lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// wgpu's own device (Direct3D 12 on Windows).
    fn plain() -> Result<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: if cfg!(windows) {
                wgpu::Backends::DX12
            } else {
                wgpu::Backends::PRIMARY
            },
            flags: wgpu::InstanceFlags::empty().with_env(),
            dx12_shader_compiler: wgpu::Dx12Compiler::Fxc,
            gles_minor_version: wgpu::Gles3MinorVersion::Automatic,
        });
        // No surface needed to pick: on Direct3D 12 any adapter can present
        // to any window (on Linux this is only the fallback).
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        }))
        .context("no suitable GPU adapter")?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("rsfacetracking"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
            },
            None,
        ))
        .context("requesting a GPU device")?;
        Ok(Gpu {
            instance,
            adapter,
            device,
            queue,
            #[cfg(not(windows))]
            vk: None,
            queue_lock: Mutex::new(()),
        })
    }

    /// A surface drawing into `target` (the desktop window).
    pub fn surface(
        &self,
        target: impl Into<wgpu::SurfaceTarget<'static>>,
    ) -> Result<wgpu::Surface<'static>> {
        let surface = self
            .instance
            .create_surface(target)
            .context("creating the window surface")?;
        if !self.adapter.is_surface_supported(&surface) {
            return Err(anyhow!("the GPU can't draw to this window"));
        }
        Ok(surface)
    }
}

/// Draws egui's output into any render target (the dashboard texture, a
/// screenshot, the desktop window).
pub struct Painter {
    renderer: egui_wgpu::Renderer,
}

impl Painter {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Painter {
        Painter {
            renderer: egui_wgpu::Renderer::new(&gpu.device, format, None, 1),
        }
    }

    /// Draw one finished egui frame into `view` (`size` pixels). Returns
    /// how long egui wants until the next repaint (animations), if it does.
    pub fn paint(
        &mut self,
        gpu: &Gpu,
        ctx: &egui::Context,
        out: egui::FullOutput,
        view: &wgpu::TextureView,
        size: [u32; 2],
    ) -> Option<std::time::Duration> {
        self.paint_with(gpu, ctx, out, view, size, |_| {})
    }

    /// [`Painter::paint`], with `extra` adding commands after the drawing
    /// (the dashboard's Linux image layout sync).
    fn paint_with(
        &mut self,
        gpu: &Gpu,
        ctx: &egui::Context,
        out: egui::FullOutput,
        view: &wgpu::TextureView,
        size: [u32; 2],
        extra: impl FnOnce(&mut wgpu::CommandEncoder),
    ) -> Option<std::time::Duration> {
        let clipped = ctx.tessellate(out.shapes, out.pixels_per_point);
        let desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: out.pixels_per_point,
        };
        for (id, d) in &out.textures_delta.set {
            self.renderer
                .update_texture(&gpu.device, &gpu.queue, *id, d);
        }
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("panel"),
            });
        self.renderer
            .update_buffers(&gpu.device, &gpu.queue, &mut enc, &clipped, &desc);
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("panel"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.renderer.render(&mut pass, &clipped, &desc);
        }
        for id in &out.textures_delta.free {
            self.renderer.free_texture(id);
        }
        extra(&mut enc);
        {
            let _q = gpu.queue_guard();
            gpu.queue.submit(Some(enc.finish()));
        }
        out.viewport_output
            .values()
            .next()
            .map(|v| v.repaint_delay)
            .filter(|d| *d < std::time::Duration::from_secs(60))
    }
}

/// An egui page rendered into its own texture.
pub struct Panel {
    pub ctx: egui::Context,
    painter: Painter,
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: [u32; 2],
    pub ppp: f32,
    /// D3D12 resource + queue for SteamVR (null off Windows / offscreen).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub raw: (*mut c_void, *mut c_void),
    /// The Vulkan image + device handles for SteamVR (Linux, shared panel).
    #[cfg(not(windows))]
    pub vk: Option<rsf_openvr::VulkanImage>,
    /// 4 bytes the panel copies one pixel into after drawing, so the image
    /// ends up in TRANSFER_SRC_OPTIMAL (what SteamVR reads it as).
    #[cfg(not(windows))]
    sync_buf: Option<wgpu::Buffer>,
}

impl Panel {
    /// `shared`: build the texture so SteamVR can read it (D3D12);
    /// otherwise a plain texture (screenshots).
    pub fn new(gpu: &Gpu, size: [u32; 2], ppp: f32, shared: bool) -> Result<Panel> {
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let (tex, raw) = if shared {
            #[cfg(windows)]
            {
                let (t, r, q) = shared_texture(gpu, size[0], size[1])?;
                (t, (r, q))
            }
            #[cfg(not(windows))]
            {
                let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("dashboard"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    // SteamVR copies the image with the transfer queue:
                    // TRANSFER_SRC (COPY_SRC) and SAMPLED (TEXTURE_BINDING).
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                (t, (std::ptr::null_mut(), std::ptr::null_mut()))
            }
        } else {
            let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("panel"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            (t, (std::ptr::null_mut(), std::ptr::null_mut()))
        };
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        #[cfg(not(windows))]
        let vk = if shared {
            Some(vulkan::image_for_steamvr(&gpu.device, &tex, size)?)
        } else {
            None
        };
        #[cfg(not(windows))]
        let sync_buf = shared.then(|| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("panel sync"),
                size: 4,
                usage: wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(ppp);
        crate::theme::install_style(&ctx);
        Ok(Panel {
            ctx,
            painter: Painter::new(gpu, format),
            tex,
            view,
            size,
            ppp,
            raw,
            #[cfg(not(windows))]
            vk,
            #[cfg(not(windows))]
            sync_buf,
        })
    }

    pub fn points(&self) -> egui::Vec2 {
        egui::vec2(
            self.size[0] as f32 / self.ppp,
            self.size[1] as f32 / self.ppp,
        )
    }

    /// One egui frame, drawn into the texture. Returns how long egui
    /// wants until the next repaint (animations), if it does.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        mut raw: egui::RawInput,
        build: impl FnOnce(&egui::Context),
    ) -> Option<std::time::Duration> {
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.points()));
        let out = self.ctx.run(raw, build);
        // Linux: SteamVR reads the image as TRANSFER_SRC_OPTIMAL. Copying
        // one pixel makes wgpu leave it in that layout, and waiting for the
        // queue means the drawing is done before SetOverlayTexture.
        #[cfg(not(windows))]
        let wants = {
            let (tex, sync) = (&self.tex, &self.sync_buf);
            self.painter
                .paint_with(gpu, &self.ctx, out, &self.view, self.size, |enc| {
                    if let Some(buf) = sync {
                        enc.copy_texture_to_buffer(
                            tex.as_image_copy(),
                            wgpu::ImageCopyBuffer {
                                buffer: buf,
                                layout: wgpu::ImageDataLayout {
                                    offset: 0,
                                    bytes_per_row: None,
                                    rows_per_image: None,
                                },
                            },
                            wgpu::Extent3d {
                                width: 1,
                                height: 1,
                                depth_or_array_layers: 1,
                            },
                        );
                    }
                })
        };
        #[cfg(windows)]
        let wants = self
            .painter
            .paint(gpu, &self.ctx, out, &self.view, self.size);
        #[cfg(not(windows))]
        if self.sync_buf.is_some() {
            gpu.device.poll(wgpu::Maintain::Wait);
        }
        wants
    }

    /// Read the texture back as RGBA8 (screenshots).
    pub fn read_rgba(&self, gpu: &Gpu) -> Vec<u8> {
        let [w, h] = self.size;
        let row = (w * 4).div_ceil(256) * 256;
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.tex.as_image_copy(),
            wgpu::ImageCopyBuffer {
                buffer: &buf,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::Maintain::Wait);
        let data = slice.get_mapped_range();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let r = &data[(y * row) as usize..(y * row + w * 4) as usize];
            for px in r.as_chunks::<4>().0 {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]); // BGRA → RGBA
            }
        }
        out
    }
}

/// A BGRA8 texture wgpu renders into and SteamVR reads, built through
/// wgpu-hal so the raw `ID3D12Resource*` and the queue are at hand.
#[cfg(windows)]
fn shared_texture(
    gpu: &Gpu,
    width: u32,
    height: u32,
) -> Result<(wgpu::Texture, *mut c_void, *mut c_void)> {
    use winapi::um::d3d12 as d;
    #[allow(clippy::type_complexity)]
    // SAFETY: the hal device is wgpu's own; the committed resource is
    // created with a valid description and handed to wgpu, which owns it.
    let built: Result<(d3d12::Resource, *mut c_void, *mut c_void)> = unsafe {
        gpu.device
            .as_hal::<wgpu_hal::api::Dx12, _, _>(|hal| -> Result<_> {
                let hal = hal.ok_or_else(|| anyhow!("wgpu is not on Direct3D 12"))?;
                let (dev, queue) = (hal.raw_device(), hal.raw_queue());
                let mut res: *mut d::ID3D12Resource = std::ptr::null_mut();
                let heap = d::D3D12_HEAP_PROPERTIES {
                    Type: d::D3D12_HEAP_TYPE_DEFAULT,
                    CPUPageProperty: d::D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
                    MemoryPoolPreference: d::D3D12_MEMORY_POOL_UNKNOWN,
                    CreationNodeMask: 1,
                    VisibleNodeMask: 1,
                };
                let desc = d::D3D12_RESOURCE_DESC {
                    Dimension: d::D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Alignment: 0,
                    Width: width as u64,
                    Height: height,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: winapi::shared::dxgiformat::DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: winapi::shared::dxgitype::DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Layout: d::D3D12_TEXTURE_LAYOUT_UNKNOWN,
                    Flags: d::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                        | d::D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
                };
                let iid = <d::ID3D12Resource as winapi::Interface>::uuidof();
                let hr = (*dev.as_mut_ptr()).CreateCommittedResource(
                    &heap,
                    d::D3D12_HEAP_FLAG_NONE,
                    &desc,
                    d::D3D12_RESOURCE_STATE_COMMON,
                    std::ptr::null(),
                    &iid,
                    &mut res as *mut _ as *mut *mut c_void,
                );
                if hr < 0 || res.is_null() {
                    return Err(anyhow!("CreateCommittedResource failed: {hr:#x}"));
                }
                Ok((
                    d3d12::ComPtr::from_raw(res),
                    res as *mut c_void,
                    queue.as_mut_ptr() as *mut c_void,
                ))
            })
            .ok_or_else(|| anyhow!("wgpu has no hal device"))?
    };
    let (resource, res, queue) = built?;
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    // SAFETY: `resource` matches the description below exactly.
    let hal_tex = unsafe {
        wgpu_hal::dx12::Device::texture_from_raw(
            resource,
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureDimension::D2,
            size,
            1,
            1,
        )
    };
    let desc = wgpu::TextureDescriptor {
        label: Some("dashboard"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    // SAFETY: the hal texture was made on this device.
    let tex = unsafe {
        gpu.device
            .create_texture_from_hal::<wgpu_hal::api::Dx12>(hal_tex, &desc)
    };
    Ok((tex, res, queue))
}
