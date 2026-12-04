//! Frames handed to the screen as IOSurfaces: the GPU renders straight
//! into a pair of IOSurface-backed Metal textures and a layer on the view
//! shows the finished one.  Nothing is copied back to the CPU or redrawn
//! by AppKit, which is what the bitmap path (`Offscreen` plus
//! `NSBitmapImageRep` in `drawRect:`) spends most of its time on.  A
//! `CAMetalLayer` showed nothing under legacyScreenSaver; an IOSurface as a
//! plain layer's contents is what the compositor itself passes between
//! processes.

use anyhow::{Context, Result, anyhow};
use drivey_gpu::Gpu;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityResize};

/// The pixel format: `'BGRA'`, 8 bits a channel.
const BGRA: i32 = i32::from_be_bytes(*b"BGRA");

/// The texture format the renderer draws in for this path.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// One IOSurface and the texture over it.
struct Buffer {
    surface: CFRetained<IOSurfaceRef>,
    view: wgpu::TextureView,
    /// Kept alive for `view`.
    _texture: wgpu::Texture,
}

impl Buffer {
    fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Buffer> {
        let number = |n: i32| CFNumber::new_i32(n);
        let (w, h, bpe, format) = (
            number(width as i32),
            number(height as i32),
            number(4),
            number(BGRA),
        );
        // SAFETY: the keys are the framework's own constant strings.
        let keys: [&CFString; 4] = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ]
        };
        let properties = CFDictionary::from_slices(&keys, &[&*w, &*h, &*bpe, &*format]);
        // SAFETY: a dictionary of the documented keys with CFNumber values.
        let surface = unsafe { IOSurfaceRef::new(properties.as_opaque()) }
            .context("creating an IOSurface")?;

        // SAFETY: only the device handle is used, on the thread that owns
        // the device's work (the main thread); the guard is dropped before
        // wgpu is asked to wrap the texture.
        let raw = unsafe {
            let hal = gpu
                .device
                .as_hal::<wgpu::hal::api::Metal>()
                .ok_or_else(|| anyhow!("the GPU is not on Metal"))?;
            let descriptor =
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::BGRA8Unorm,
                    width as usize,
                    height as usize,
                    false,
                );
            descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
            hal.raw_device()
                .newTextureWithDescriptor_iosurface_plane(&descriptor, &surface, 0)
                .context("creating a Metal texture over the IOSurface")?
        };
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        // SAFETY: `raw` is a 2D, single-level BGRA8 texture of `size` made on
        // this device, matching the descriptor below; its contents may be
        // discarded, hence UNINITIALIZED.
        let texture = unsafe {
            let hal_texture = wgpu::hal::metal::Device::texture_from_raw(
                raw,
                FORMAT,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                None,
            );
            gpu.device.create_texture_from_hal::<wgpu::hal::api::Metal>(
                hal_texture,
                &wgpu::TextureDescriptor {
                    label: Some("IOSurface"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                },
                wgpu::TextureUses::UNINITIALIZED,
            )
        };
        Ok(Buffer {
            surface,
            view: texture.create_view(&Default::default()),
            _texture: texture,
        })
    }
}

/// Two IOSurfaces taking turns, and the layer that shows them.
pub struct SurfaceChain {
    layer: Retained<CALayer>,
    buffers: [Buffer; 2],
    /// The buffer drawn into next.
    next: usize,
    size: (u32, u32),
}

impl std::fmt::Debug for SurfaceChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceChain")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl SurfaceChain {
    /// Surfaces of `size` pixels, shown by a new layer over `view`'s own.
    pub fn new(gpu: &Gpu, view: &NSView, size: (u32, u32)) -> Result<SurfaceChain> {
        let buffers = [
            Buffer::new(gpu, size.0, size.1)?,
            Buffer::new(gpu, size.0, size.1)?,
        ];
        view.setWantsLayer(true);
        let host = view.layer().context("the view has no layer")?;
        let layer = CALayer::new();
        layer.setFrame(host.bounds());
        layer.setAutoresizingMask(
            objc2_quartz_core::CAAutoresizingMask::LayerWidthSizable
                | objc2_quartz_core::CAAutoresizingMask::LayerHeightSizable,
        );
        // SAFETY: a framework constant.
        layer.setContentsGravity(unsafe { kCAGravityResize });
        layer.setOpaque(true);
        host.addSublayer(&layer);
        tracing::info!(
            width = size.0,
            height = size.1,
            "frames go to the screen as IOSurfaces"
        );
        Ok(SurfaceChain {
            layer,
            buffers,
            next: 0,
            size,
        })
    }

    /// Size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// New surfaces for a new size.
    pub fn resize(&mut self, gpu: &Gpu, size: (u32, u32)) -> Result<()> {
        if size == self.size || size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        self.buffers = [
            Buffer::new(gpu, size.0, size.1)?,
            Buffer::new(gpu, size.0, size.1)?,
        ];
        self.size = size;
        Ok(())
    }

    /// Where to render the next frame.
    pub fn target(&self) -> &wgpu::TextureView {
        &self.buffers[self.next].view
    }

    /// Show the frame just rendered into [`SurfaceChain::target`], once
    /// the GPU has finished it, and turn to the other surface.
    pub fn present(&mut self, gpu: &Gpu) -> Result<()> {
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| anyhow!("waiting for the GPU: {e}"))?;
        let surface: &IOSurfaceRef = &self.buffers[self.next].surface;
        // SAFETY: an IOSurfaceRef is a CoreFoundation object, which is an
        // Objective-C object (toll-free bridged); layer contents accept an
        // IOSurface.  Implicit animations are off so the change is
        // immediate rather than a quarter-second crossfade.
        unsafe {
            let contents = &*(surface as *const IOSurfaceRef).cast::<AnyObject>();
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            self.layer.setContents(Some(contents));
            CATransaction::commit();
        }
        self.next = 1 - self.next;
        Ok(())
    }

    /// The frame last shown, as tightly packed RGBA8 rows (for the test
    /// host's snapshot).
    pub fn read_rgba(&self) -> Vec<u8> {
        let shown = &self.buffers[1 - self.next].surface;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut rgba = Vec::with_capacity(w * h * 4);
        // SAFETY: the surface is locked for reading while its memory is
        // read, within the bytes-per-row × height it reports.
        unsafe {
            if shown.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) != 0 {
                return rgba;
            }
            let base = shown.base_address().as_ptr().cast::<u8>();
            let stride = shown.bytes_per_row();
            for y in 0..h {
                let row = std::slice::from_raw_parts(base.add(y * stride), w * 4);
                for [b, g, r, a] in row.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[*r, *g, *b, *a]);
                }
            }
            shown.unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut());
        }
        rgba
    }
}

impl Drop for SurfaceChain {
    fn drop(&mut self) {
        // The view may get a new drive (and a new layer) later.
        self.layer.removeFromSuperlayer();
    }
}
