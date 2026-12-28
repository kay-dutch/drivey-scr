//! The wgpu renderer: one pipeline (two variants, opaque and blended), the
//! WGSL port of the Drivey silhouette shader, 4× MSAA, a reverse-z float
//! depth buffer.  Draws a [`Scene`] from a camera [`Pose`] into any colour
//! target: a window's surface or an offscreen texture for `--dump`.
//!
//! The blueprint look (Drivey.js's wireframe effect) draws each modelled
//! piece's id flat into an integer texture instead, then outlines the
//! pieces in a full-screen pass.

use anyhow::{Context, Result, anyhow};
use drivey_core::camera::{self, Pose, View};
use drivey_core::cargen::CarModel;
use drivey_core::dashboard::{DashboardModel, PARTS};
use drivey_core::mesh::sky_dome;
use drivey_core::settings::Look;
use drivey_core::sun::SunPos;
use drivey_core::weather::{CloudDisc, Streak, Weather};
use drivey_core::{Level, MeshData, Models, Vertex};
use glam::DMat4;
use wgpu::util::DeviceExt;

/// MSAA sample count.
pub const SAMPLES: u32 = 4;
/// Depth format: 32-bit float, for the 0.05 m … 100 km range.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Dither amplitude in shade units (Drivey.js `ditherMagnitude`).
const DITHER_MAGNITUDE: f32 = 0.02;

/// PCI vendor id of Intel.
const INTEL: u32 = 0x8086;

/// How strongly an adapter is preferred: lower is better.  First the
/// kind of GPU the power preference asks for, then the graphics API:
/// Vulkan (or Metal), then DirectX 12, then GL, except on Intel, where
/// DirectX 12 comes first.  wgpu 30's Vulkan backend crashes Intel's
/// older Vulkan drivers (UHD 620/630) while opening the device
/// (wgpu#9845, a native crash no handler sees; fixed upstream, not in
/// 30.0.2) and turns a one-second present stall into a lost device
/// (wgpu#9029).  NVIDIA and AMD keep Vulkan.
fn adapter_rank(
    kind: wgpu::DeviceType,
    backend: wgpu::Backend,
    vendor: u32,
    power: wgpu::PowerPreference,
) -> (u8, u8) {
    use wgpu::{Backend, DeviceType};
    let kind = match (power, kind) {
        (wgpu::PowerPreference::HighPerformance, DeviceType::DiscreteGpu) => 0,
        (wgpu::PowerPreference::HighPerformance, DeviceType::IntegratedGpu) => 1,
        (_, DeviceType::IntegratedGpu) => 0,
        (_, DeviceType::DiscreteGpu) => 1,
        (_, DeviceType::VirtualGpu) => 2,
        (_, DeviceType::Other) => 3,
        (_, DeviceType::Cpu) => 4,
    };
    let api = match (vendor == INTEL, backend) {
        (true, Backend::Dx12) => 0,
        (true, Backend::Vulkan) => 1,
        (false, Backend::Vulkan | Backend::Metal) => 0,
        (false, Backend::Dx12) => 1,
        (_, Backend::Gl) => 2,
        _ => 3,
    };
    (kind, api)
}

/// A wgpu instance with every backend; `WGPU_BACKEND=dx12|vulkan|gl`
/// (and wgpu's other variables) narrow it.
pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

/// The GPU: adapter, device, queue.  (Surfaces keep their instance alive
/// on their own.)
#[derive(Debug)]
pub struct Gpu {
    /// The chosen adapter.
    pub adapter: wgpu::Adapter,
    /// The device.
    pub device: wgpu::Device,
    /// Its queue.
    pub queue: wgpu::Queue,
    /// Set when the driver reports the device lost (a driver reset, a
    /// GPU switch on a hybrid laptop); everything on it is gone then.
    lost: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Gpu {
    /// Pick an adapter (compatible with `surface` when given) and open a
    /// device.
    ///
    /// The power-saving GPU by default (`WGPU_POWER_PREF=high` asks for
    /// the other one; `WGPU_BACKEND=dx12|vulkan|gl` picks the API).
    /// Every adapter found is logged with its driver, and GPU errors that
    /// nothing caught are logged instead of panicking, which is wgpu's
    /// default and would end the screen saver.
    /// Adapters on the backends in `exclude` are skipped (one that
    /// refused a window's surface, say).
    pub fn new(
        instance: &wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        exclude: wgpu::Backends,
    ) -> Result<Gpu> {
        let power_preference =
            wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
        let mut adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        for adapter in &adapters {
            let info = adapter.get_info();
            tracing::info!(
                name = %info.name,
                backend = ?info.backend,
                kind = ?info.device_type,
                driver = %info.driver,
                driver_info = %info.driver_info,
                "adapter found"
            );
        }
        // Our own choice rather than wgpu's `request_adapter`, which takes
        // the first backend it enumerated (Vulkan) for every vendor.
        adapters.retain(|a| {
            !exclude.contains(wgpu::Backends::from(a.get_info().backend))
                && surface.is_none_or(|s| a.is_surface_supported(s))
        });
        adapters.sort_by_key(|a| {
            let info = a.get_info();
            adapter_rank(
                info.device_type,
                info.backend,
                info.vendor,
                power_preference,
            )
        });
        let adapter = adapters.into_iter().next().context("no graphics adapter")?;
        let info = adapter.get_info();
        tracing::info!(
            name = %info.name,
            backend = ?info.backend,
            kind = ?info.device_type,
            driver = %info.driver,
            driver_info = %info.driver_info,
            ?power_preference,
            "adapter"
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("drivey"),
            ..Default::default()
        }))
        .context("opening the graphics device")?;

        let errors = std::sync::atomic::AtomicU64::new(0);
        device.on_uncaptured_error(std::sync::Arc::new(move |error: wgpu::Error| {
            // The first few in full, then a reminder now and then: the same
            // error tends to repeat every frame.
            let n = errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 10 || n.is_multiple_of(1000) {
                tracing::error!(count = n + 1, %error, "GPU error");
            }
        }));
        let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&lost);
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                tracing::error!(?reason, message, "GPU device lost");
            }
            flag.store(true, std::sync::atomic::Ordering::Release);
        });
        Ok(Gpu {
            adapter,
            device,
            queue,
            lost,
        })
    }

    /// Whether the device is gone (see [`Gpu::new`]); a new [`Gpu`], and
    /// new surfaces, renderers and scenes, are needed then.
    ///
    /// Polls the device without waiting first: wgpu delivers the lost
    /// callback only from a poll, and a renderer that never waits on the
    /// GPU would otherwise never hear of it.
    pub fn is_lost(&self) -> bool {
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.lost.load(std::sync::atomic::Ordering::Acquire)
    }

    /// A headless GPU for dumps.
    pub fn headless() -> Result<Gpu> {
        Gpu::new(&instance(), None, wgpu::Backends::empty())
    }

    /// The graphics API in use.
    pub fn backend(&self) -> wgpu::Backend {
        self.adapter.get_info().backend
    }

    /// Configure `surface`, returning the error instead of leaving it to
    /// the uncaptured-error handler: an unconfigured surface makes wgpu
    /// panic on the next frame, so the caller must know.
    pub fn configure_surface(
        &self,
        surface: &wgpu::Surface<'_>,
        config: &wgpu::SurfaceConfiguration,
    ) -> Result<()> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(&self.device, config);
        match pollster::block_on(scope.pop()) {
            None => Ok(()),
            Some(error) => Err(anyhow!("configuring the surface: {error}")),
        }
    }
}

/// Uniforms as the shader sees them (see `shader.wgsl`).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    model_view: [[f32; 4]; 4],
    projection: [[f32; 4]; 4],
    gl_projection: [[f32; 4]; 4],
    /// xy = resolution in pixels, z = how lit the obstruction lights are.
    resolution: [f32; 4],
    /// x = scramble, y = dither magnitude, z = fade to the background.
    params: [f32; 4],
    full_tint: [f32; 4],
    dark_tint: [f32; 4],
    light_tint: [f32; 4],
    background: [f32; 4],
    /// x = how far road paint goes toward its own colour, y = how far the
    /// holiday lights go toward their own warm white (from the palette's
    /// light end) and whether the scene's lights stay white, z = how much
    /// the holiday lights show, w = how bright road paint is.
    paint: [f32; 4],
    /// The direction to the sun in view space.
    sun: [f32; 4],
    /// The world's up in view space.
    up: [f32; 4],
    /// x, y = the sky's shade at the horizon and overhead, z = how much the
    /// City's windows mirror the sky (0 but for the City's world by day),
    /// w = how much the other windows do (0 but in the Cartoon look by
    /// day).
    glass: [f32; 4],
    /// The sky's palette, for what the windows mirror.
    sky_dark: [f32; 4],
    sky_full: [f32; 4],
    sky_light: [f32; 4],
    /// x = 1 where the Central Systems Matrix's floor draws its grid.
    grid: [f32; 4],
}

/// A vertex as uploaded: the position, then shade, alpha, bulge and
/// blink as bytes (the shader reads them as 0..1, bulge mapped back to
/// −1..1), then the fade as a 16-bit float and the piece's id.  20 bytes
/// instead of 32: the Star Gate streams 11 million of them a frame.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuVertex {
    pos: [f32; 3],
    packed: [u8; 4],
    /// Fade (`f16` bits), piece id.
    extra: [u16; 2],
}

/// Ids of the modelled pieces wrap below this; the ones above are the
/// cars, the dashboard and the console, which must never share an id
/// with the level.
const LEVEL_IDS: u32 = 60_000;
/// First id of the car models.
const CAR_ID: u32 = LEVEL_IDS + 1;
/// First id of the dashboard parts.
const DASHBOARD_ID: u32 = 62_000;
/// The starship console's id.
const COCKPIT_ID: u32 = 63_000;

impl GpuVertex {
    /// Pack `v`, as part of piece `id` when given (otherwise its own).
    fn pack(v: &Vertex, id: Option<u32>) -> GpuVertex {
        let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        let id = id.unwrap_or(match v.id {
            0 => 0,
            n => 1 + (n - 1) % LEVEL_IDS,
        });
        GpuVertex {
            pos: v.pos,
            packed: [
                byte(v.shade),
                byte(v.alpha),
                byte((v.bulge + 1.0) / 2.0),
                byte(v.blink),
            ],
            extra: [half::f16::from_f32(v.fade).to_bits(), id as u16],
        }
    }
}

/// Vertices per buffer, a multiple of three so no triangle straddles
/// two: 3 M of them are 63 MB, well under the 256 MB a buffer may be,
/// and a big level is split over several.
const CHUNK_VERTICES: usize = 3 << 20;

/// A mesh on the GPU, in one or more vertex buffers.
#[derive(Debug)]
pub struct GpuMesh {
    chunks: Vec<(wgpu::Buffer, u32)>,
}

impl GpuMesh {
    /// Upload a mesh, all of it as piece `id` when given; `None` when it
    /// is empty or the device refuses the buffers (a validation error or
    /// no memory), which is logged and leaves that mesh undrawn rather
    /// than taking the process down: wgpu's default for an uncaptured
    /// error is a panic.
    fn upload(
        device: &wgpu::Device,
        label: &str,
        mesh: &MeshData,
        id: Option<u32>,
    ) -> Option<GpuMesh> {
        if mesh.is_empty() {
            return None;
        }
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let chunks = mesh
            .vertices
            .chunks(CHUNK_VERTICES)
            .map(|chunk| {
                let packed: Vec<GpuVertex> = chunk.iter().map(|v| GpuVertex::pack(v, id)).collect();
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytemuck::cast_slice(&packed),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                (buffer, chunk.len() as u32)
            })
            .collect();
        let memory = pollster::block_on(memory.pop());
        let validation = pollster::block_on(validation.pop());
        if let Some(error) = memory.or(validation) {
            tracing::error!(
                label,
                triangles = mesh.triangle_count(),
                %error,
                "mesh not uploaded"
            );
            return None;
        }
        Some(GpuMesh { chunks })
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (buffer, count) in &self.chunks {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }
}

/// The duotone palette of a level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tints {
    /// Shade 0.
    pub dark: [f32; 3],
    /// Shade 0.5: the level's `tint`.
    pub full: [f32; 3],
    /// Shade 1.
    pub light: [f32; 3],
}

impl Tints {
    /// Drivey.js `blendColors`: a shade through the ramp.
    pub fn blend(&self, shade: f64) -> [f32; 3] {
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        let shade = shade as f32;
        if shade < 0.5 {
            mix(self.dark, self.full, shade * 2.0)
        } else {
            mix(self.full, self.light, shade * 2.0 - 1.0)
        }
    }
}

/// A car ready to draw.
#[derive(Debug)]
pub struct CarGpu {
    opaque: Option<GpuMesh>,
    windows: Option<GpuMesh>,
}

/// A car to draw this frame: which model, where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarInstance {
    /// Index into the scene's car models.
    pub model: usize,
    /// Position and heading.
    pub pose: Pose,
    /// How strongly it glows from inside, 0 to 1 (a hot-air balloon's
    /// burner).
    pub glow: f32,
}

/// Everything that changes from frame to frame.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// Where the camera's car is.
    pub pose: Pose,
    /// The camera.
    pub view: View,
    /// 0..1 blend toward the background (level changes).
    pub fade: f32,
    /// Seconds, for animated sprites (the neutron stars' jets); wrapped
    /// every 600 s by the renderer to keep `f32` precise.
    pub time: f32,
    /// The cars in view (the own car too, when the camera is outside it).
    pub cars: &'a [CarInstance],
    /// The dashboard's part matrices in camera space, when it is shown.
    pub dashboard: Option<[DMat4; PARTS]>,
    /// Whether to draw the starship console (the dashboard on levels
    /// that have one).
    pub cockpit: bool,
    /// How to draw it.
    pub look: Look,
    /// The weather: its clouds, rain or snow, and light (silhouette looks
    /// only).
    pub weather: Option<&'a Weather>,
    /// Steam from a train's chimney (silhouette looks only).
    pub smoke: &'a [Streak],
    /// Lights that move with what carries them (boats' navigation lamps
    /// and holiday bulbs; silhouette looks only).
    pub lamps: &'a [drivey_core::Star],
}

/// The car's model matrix: at its position, heading `angle` (the model
/// heads along +y), on the road's height and climb.
pub fn car_model(pose: &Pose) -> DMat4 {
    camera::car_model(pose)
}

/// A level ready to draw.
#[derive(Debug)]
pub struct Scene {
    /// The stars, one instance each, and how many.
    stars: Option<(wgpu::Buffer, u32)>,
    /// The holiday lights, likewise.
    lights: Option<(wgpu::Buffer, u32)>,
    opaque: Option<GpuMesh>,
    /// Rock in the level's own colour (see [`Part::Rock`]).
    rock: Option<GpuMesh>,
    /// A river's surface (see [`Part::Water`]).
    water: Option<GpuMesh>,
    transparent: Option<GpuMesh>,
    clouds: Option<GpuMesh>,
    sky: Option<GpuMesh>,
    /// The sky the Cartoon look draws on every open-sky level
    /// ([`CARTOON_SKY`](drivey_core::mesh::CARTOON_SKY)).
    cartoon_sky: Option<GpuMesh>,
    cars: Vec<CarGpu>,
    dashboard: Vec<Option<GpuMesh>>,
    /// The starship console, on levels that have one instead of the car
    /// dashboard.
    cockpit: Option<GpuMesh>,
    /// The palette.
    pub tints: Tints,
    /// Clear colour: the ground shade through the palette.
    pub background: [f32; 3],
    /// The level's ground shade, for palettes other than its own.
    ground: f64,
    /// Whether the level is a road under an open sky, which the time of
    /// day colours (the others keep their own).
    open_sky: bool,
    /// Whether the land keeps the level's own colour in the Cartoon look,
    /// lit by the time of day, while the sky takes the sky's colours.
    own_land: bool,
    /// Whether the ground is the sea (the coast road), which the Cartoon
    /// look colours as water rather than as land.
    sea: bool,
    /// The colour the rock part takes in the Cartoon look before the time
    /// of day lights it: the level's own, or Overpass's concrete.
    rock_tint: [f32; 3],
    /// The level's own sky shades at the horizon and overhead.
    sky_shades: (f32, f32),
    /// Whether this is the City, whose windows mirror the sky by day.
    city: bool,
    /// Whether the level has the grid floor ([`drivey_core::grid`]).
    grid: bool,
}

impl Scene {
    /// Upload a modelled level and its cars.
    pub fn new(gpu: &Gpu, level: &Level, models: &Models, cars: &[CarModel]) -> Scene {
        let tints = Tints {
            dark: [0.0; 3],
            full: [
                level.tint[0] as f32,
                level.tint[1] as f32,
                level.tint[2] as f32,
            ],
            light: [1.0; 3],
        };
        let device = &gpu.device;
        let stars = (!models.stars.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("stars"),
                contents: bytemuck::cast_slice(&models.stars),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, models.stars.len() as u32)
        });
        let lights = (!models.lights.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("holiday lights"),
                contents: bytemuck::cast_slice(&models.lights),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, models.lights.len() as u32)
        });
        Scene {
            stars,
            lights,
            opaque: GpuMesh::upload(device, "opaque", &models.opaque, None),
            transparent: GpuMesh::upload(device, "transparent", &models.transparent, None),
            clouds: GpuMesh::upload(device, "clouds", &models.clouds, None),
            rock: GpuMesh::upload(device, "rock", &models.rock, None),
            water: GpuMesh::upload(device, "water", &models.water, None),
            sky: GpuMesh::upload(
                device,
                "sky",
                &sky_dome(level.sky_low, level.sky_high),
                None,
            ),
            cartoon_sky: GpuMesh::upload(
                device,
                "cartoon sky",
                &sky_dome(
                    drivey_core::mesh::CARTOON_SKY.0,
                    drivey_core::mesh::CARTOON_SKY.1,
                ),
                None,
            ),
            cars: (CAR_ID..)
                .zip(cars)
                .map(|(id, c)| CarGpu {
                    opaque: GpuMesh::upload(device, "car", &c.opaque, Some(id)),
                    windows: GpuMesh::upload(device, "car windows", &c.windows, Some(id)),
                })
                .collect(),
            dashboard: (DASHBOARD_ID..)
                .zip(&DashboardModel::new().parts)
                .map(|(id, m)| GpuMesh::upload(device, "dashboard", m, Some(id)))
                .collect(),
            cockpit: if level.cockpit {
                GpuMesh::upload(
                    device,
                    "cockpit",
                    &drivey_core::cockpit::cockpit(),
                    Some(COCKPIT_ID),
                )
            } else {
                None
            },
            background: tints.blend(level.ground),
            ground: level.ground,
            open_sky: drivey_core::weather::suits(level),
            own_land: drivey_core::west::runs_on(level) || level.name == "Overpass",
            sea: drivey_core::coast::runs_on(level),
            rock_tint: if level.name == "Overpass" {
                CONCRETE
            } else {
                tints.full
            },
            sky_shades: (level.sky_low as f32, level.sky_high as f32),
            city: level.name == "The City",
            grid: drivey_core::grid::runs_on(level),
            tints,
        }
    }
}

/// Every drawable's [`Uniforms`] for one frame live in a single buffer,
/// written once, and are picked by dynamic offset: one write and one
/// bind group per frame instead of one of each per car.
#[derive(Debug)]
struct UniformBlock {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// How many [`Uniforms`] fit.
    capacity: usize,
    /// Staging for the frame's uniforms, with each padded to [`STRIDE`].
    staging: Vec<u8>,
}

/// Distance between consecutive [`Uniforms`] in the block: the struct's
/// size rounded up to the 256 bytes every backend accepts as an offset
/// alignment.
const STRIDE: usize = std::mem::size_of::<Uniforms>().div_ceil(256) * 256;

impl UniformBlock {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, capacity: usize) -> UniformBlock {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: (STRIDE * capacity) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("uniforms"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64),
                }),
            }],
        });
        UniformBlock {
            buffer,
            bind_group,
            capacity,
            staging: Vec::new(),
        }
    }

    /// Append one drawable's uniforms; returns its dynamic offset.
    fn push(&mut self, uniforms: &Uniforms) -> u32 {
        let offset = self.staging.len();
        self.staging.extend_from_slice(bytemuck::bytes_of(uniforms));
        self.staging.resize(offset + STRIDE, 0);
        offset as u32
    }

    /// Upload the frame's uniforms, growing the buffer when they do not fit.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) {
        let used = self.staging.len() / STRIDE;
        if used > self.capacity {
            let staging = std::mem::take(&mut self.staging);
            *self = UniformBlock::new(device, layout, used.next_power_of_two());
            self.staging = staging;
        }
        queue.write_buffer(&self.buffer, 0, &self.staging);
    }
}

/// Format of the blueprint look's id texture.
const IDS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;

/// The blueprint look's offscreen target: the solid pieces' ids, the
/// see-through pieces' ids apart (so a fence is outlined without hiding
/// the outlines behind it), and a depth buffer, all single-sample.
#[derive(Debug)]
struct IdTarget {
    solid: wgpu::TextureView,
    glass: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// Both id textures, bound for the outlining pass.
    bind_group: wgpu::BindGroup,
}

impl IdTarget {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, width: u32, height: u32) -> Self {
        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        let make = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let ids = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let solid = make("solid ids", IDS_FORMAT, ids);
        let glass = make("glass ids", IDS_FORMAT, ids);
        let depth = make(
            "ids depth",
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ids"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&solid),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&glass),
                },
            ],
        });
        IdTarget {
            solid,
            glass,
            depth,
            bind_group,
        }
    }
}

/// Where each drawable's uniforms sit in the frame's [`UniformBlock`].
#[derive(Debug)]
struct Offsets {
    world: u32,
    sky: u32,
    /// World space in the sky's palette: clouds and the night sky.
    clouds: u32,
    /// World space in the rock's palette.
    rock: u32,
    /// World space in the water's palette.
    water: u32,
    cars: Vec<u32>,
    dashboard: Vec<u32>,
    cockpit: Option<u32>,
}

/// A vertex buffer of instances rewritten every frame, grown as needed.
#[derive(Debug)]
struct InstanceBuffer {
    label: &'static str,
    buffer: Option<wgpu::Buffer>,
    /// Instances written this frame.
    count: u32,
}

impl InstanceBuffer {
    fn new(label: &'static str) -> InstanceBuffer {
        InstanceBuffer {
            label,
            buffer: None,
            count: 0,
        }
    }

    /// Write `items` as this frame's instances.
    fn write<T: bytemuck::Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[T]) {
        self.count = items.len() as u32;
        if items.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(items);
        let size = bytes.len() as wgpu::BufferAddress;
        if self.buffer.as_ref().is_none_or(|b| b.size() < size) {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    /// The buffer, when this frame has instances.
    fn live(&self) -> Option<(&wgpu::Buffer, u32)> {
        self.buffer
            .as_ref()
            .filter(|_| self.count > 0)
            .map(|b| (b, self.count))
    }
}

/// Vertices of one weather cloud: `CLOUD_SEGMENTS` triangles in the shader.
const CLOUD_VERTICES: u32 = 64 * 3;

/// Pipelines and size-dependent attachments.
#[derive(Debug)]
pub struct Renderer {
    format: wgpu::TextureFormat,
    opaque_pipeline: wgpu::RenderPipeline,
    blend_pipeline: wgpu::RenderPipeline,
    star_pipeline: wgpu::RenderPipeline,
    /// The weather's clouds (solid) and its rain, snow and lightning.
    cloud_pipeline: wgpu::RenderPipeline,
    streak_pipeline: wgpu::RenderPipeline,
    weather_clouds: InstanceBuffer,
    weather_streaks: InstanceBuffer,
    weather_stars: InstanceBuffer,
    smoke: InstanceBuffer,
    /// Moving lamps, as stars.
    lamps: InstanceBuffer,
    /// The blueprint look: pieces drawn as flat ids, stars too, the
    /// see-through ones apart, then outlined onto the target.
    id_pipeline: wgpu::RenderPipeline,
    glass_id_pipeline: wgpu::RenderPipeline,
    star_id_pipeline: wgpu::RenderPipeline,
    blueprint_pipeline: wgpu::RenderPipeline,
    retro_pipeline: wgpu::RenderPipeline,
    ids_layout: wgpu::BindGroupLayout,
    /// Made on the first blueprint frame, remade at a new size.
    ids: Option<IdTarget>,
    uniforms: UniformBlock,
    bind_layout: wgpu::BindGroupLayout,
    width: u32,
    height: u32,
    msaa_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

impl Renderer {
    /// Pipelines for `format` targets of `width × height`.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, width: u32, height: u32) -> Renderer {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("silhouette"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("silhouette"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Unorm8x4,
                2 => Uint16x2,
            ],
        };
        let pipeline = |label: &str, blend: Option<wgpu::BlendState>| {
            // Translucent geometry is not sorted; without depth writes
            // every layer still blends in, which is what the Star Gate's
            // cloud sheets want.
            let depth_write = blend.is_none();
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex_layout.clone())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let opaque_pipeline = pipeline("opaque", None);
        let blend_pipeline = pipeline("blend", Some(wgpu::BlendState::ALPHA_BLENDING));
        let star_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<drivey_core::Star>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32,
                2 => Float32x4,
                3 => Float32x4,
            ],
        };
        let star_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stars"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_star"),
                compilation_options: Default::default(),
                buffers: &[Some(star_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            // Hidden behind solid things, not hiding anything themselves.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_star"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let instanced = |label: &str,
                         vs: &str,
                         fs: &str,
                         buffer: wgpu::VertexBufferLayout<'_>,
                         blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(buffer)],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(blend.is_none()),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let cloud_pipeline = instanced(
            "weather clouds",
            "vs_cloud",
            "fs_main",
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<CloudDisc>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32],
            },
            None,
        );
        let streak_pipeline = instanced(
            "rain and snow",
            "vs_streak",
            "fs_streak",
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Streak>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32,
                    2 => Float32x3,
                    3 => Float32,
                    4 => Float32,
                    5 => Float32,
                    6 => Float32,
                    7 => Float32,
                    8 => Float32,
                ],
            },
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        // The blueprint look's passes: ids into an R32Uint texture (no
        // multisampling, ids must not blend), then a full-screen triangle.
        let id_target = [Some(wgpu::ColorTargetState {
            format: IDS_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let id_pipeline_for = |label: &str,
                               vs: &str,
                               fs: &str,
                               buffer: &wgpu::VertexBufferLayout<'_>,
                               solid: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(buffer.clone())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(solid),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &id_target,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let id_pipeline = id_pipeline_for("ids", "vs_main", "fs_id", &vertex_layout, true);
        let glass_id_pipeline =
            id_pipeline_for("glass ids", "vs_main", "fs_id", &vertex_layout, false);
        let star_id_pipeline =
            id_pipeline_for("star ids", "vs_star", "fs_star_id", &star_layout, true);
        let ids_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ids"),
            entries: &[0, 1].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }),
        });
        let blueprint_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blueprint"),
            bind_group_layouts: &[Some(&bind_layout), Some(&ids_layout)],
            immediate_size: 0,
        });
        let outline_pipeline = |label: &str, fs: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&blueprint_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blueprint_pipeline = outline_pipeline("blueprint", "fs_blueprint");
        let retro_pipeline = outline_pipeline("retro", "fs_retro");
        let (msaa_view, depth_view) = attachments(device, format, width, height);
        Renderer {
            format,
            opaque_pipeline,
            blend_pipeline,
            star_pipeline,
            cloud_pipeline,
            streak_pipeline,
            weather_clouds: InstanceBuffer::new("weather clouds"),
            weather_streaks: InstanceBuffer::new("rain and snow"),
            weather_stars: InstanceBuffer::new("night sky"),
            smoke: InstanceBuffer::new("steam"),
            lamps: InstanceBuffer::new("moving lamps"),
            id_pipeline,
            glass_id_pipeline,
            star_id_pipeline,
            blueprint_pipeline,
            retro_pipeline,
            ids_layout,
            ids: None,
            // World, sky, the default number of cars and the dashboard parts.
            uniforms: UniformBlock::new(device, &bind_layout, 2 + 8 + PARTS),
            bind_layout,
            width,
            height,
            msaa_view,
            depth_view,
        }
    }

    /// Rebuild the attachments for a new size.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        if (width, height) == (self.width, self.height) || width == 0 || height == 0 {
            return;
        }
        self.width = width;
        self.height = height;
        (self.msaa_view, self.depth_view) = attachments(&gpu.device, self.format, width, height);
        self.ids = None;
    }

    fn uniforms(&self, model_view: DMat4, scene: &Scene, frame: &Frame<'_>) -> Uniforms {
        self.uniforms_in(model_view, palette(scene, frame, Part::Land), scene, frame)
    }

    /// [`Self::uniforms`] with the palette and background given.
    fn uniforms_in(
        &self,
        model_view: DMat4,
        (tints, background): (Tints, [f32; 3]),
        scene: &Scene,
        frame: &Frame<'_>,
    ) -> Uniforms {
        let aspect = f64::from(self.width) / f64::from(self.height);
        let (fov_y, fade, time) = (frame.view.fov_y, frame.fade, frame.time);
        let v4 = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        let view = camera::view_matrix(&frame.pose, &frame.view);
        let to_view = |d: glam::DVec3| {
            let d = view.transform_vector3(d).normalize_or_zero().as_vec3();
            [d.x, d.y, d.z, 0.0]
        };
        let (sky_tints, _) = palette(scene, frame, Part::Sky);
        let (sky_low, sky_high) = if cartoon_colours(scene, frame) {
            (
                drivey_core::mesh::CARTOON_SKY.0 as f32,
                drivey_core::mesh::CARTOON_SKY.1 as f32,
            )
        } else {
            scene.sky_shades
        };
        Uniforms {
            model_view: model_view.as_mat4().to_cols_array_2d(),
            projection: camera::projection(fov_y, aspect)
                .as_mat4()
                .to_cols_array_2d(),
            gl_projection: camera::gl_projection(fov_y, aspect)
                .as_mat4()
                .to_cols_array_2d(),
            resolution: [self.width as f32, self.height as f32, after_sunset(), 0.0],
            params: [
                0.0,
                DITHER_MAGNITUDE,
                fade.clamp(0.0, 1.0),
                time.rem_euclid(600.0),
            ],
            full_tint: v4(tints.full),
            dark_tint: v4(tints.dark),
            light_tint: v4(tints.light),
            background: v4(background),
            paint: [
                paint_amount(scene, frame),
                if cartoon_colours(scene, frame) {
                    1.0
                } else {
                    0.0
                },
                lights_shown(scene),
                paint_light(),
            ],
            sun: to_view(sun_direction()),
            up: to_view(glam::DVec3::Z),
            glass: [
                sky_low,
                sky_high,
                0.0,
                if cartoon_colours(scene, frame) {
                    1.0 - after_sunset()
                } else {
                    0.0
                },
            ],
            sky_dark: v4(sky_tints.dark),
            sky_full: v4(sky_tints.full),
            sky_light: v4(sky_tints.light),
            grid: [
                if scene.grid && frame.look == Look::Cartoon && !crate::clock::classic() {
                    1.0
                } else {
                    0.0
                },
                0.0,
                0.0,
                0.0,
            ],
        }
    }

    /// Clear `target` to black (a monitor switched off in the settings).
    pub fn clear(&self, gpu: &Gpu, target: &wgpu::TextureView) {
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("clear"),
            });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        gpu.queue.submit([encoder.finish()]);
    }

    /// Draw `scene` for `frame` into `target`, which must have this
    /// renderer's format and size.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
    ) {
        let matrix = camera::view_matrix(&frame.pose, &frame.view);
        let mut world = self.uniforms(matrix, scene, frame);
        if scene.city && cartoon_colours(scene, frame) {
            // The City by day: its towers' windows mirror the sky.
            world.glass[2] = 1.0 - after_sunset();
        }
        let sky_palette = palette(scene, frame, Part::Sky);
        let sky = self.uniforms_in(
            matrix * camera::sky_model(&frame.pose, &frame.view),
            sky_palette,
            scene,
            frame,
        );
        let clouds = self.uniforms_in(matrix, sky_palette, scene, frame);
        let rock = self.uniforms_in(matrix, palette(scene, frame, Part::Rock), scene, frame);
        let water = self.uniforms_in(matrix, palette(scene, frame, Part::Water), scene, frame);
        self.uniforms.staging.clear();
        let world = self.uniforms.push(&world);
        let sky = self.uniforms.push(&sky);
        let clouds = self.uniforms.push(&clouds);
        let rock = self.uniforms.push(&rock);
        let water = self.uniforms.push(&water);
        let cars = frame
            .cars
            .iter()
            .map(|car| {
                let mut u = self.uniforms(matrix * car_model(&car.pose), scene, frame);
                u.resolution[3] = car.glow;
                self.uniforms.push(&u)
            })
            .collect();
        let dashboard = frame
            .dashboard
            .iter()
            .flatten()
            .map(|m| {
                // Camera space already: the model-view is the part matrix.
                let u = self.uniforms(*m, scene, frame);
                self.uniforms.push(&u)
            })
            .collect();
        // The console is in camera space, at the distance where its units
        // (half the screen height) fill the screen: a vertical field of
        // view `f` shows ±d·tan(f/2) at distance d.
        let cockpit = (frame.cockpit && scene.cockpit.is_some()).then(|| {
            const D: f64 = 0.2;
            let fill = D * (frame.view.fov_y / 2.0).tan();
            let m = DMat4::from_translation(glam::DVec3::new(0.0, 0.0, -D))
                * DMat4::from_scale(glam::DVec3::new(fill, fill, D));
            let u = self.uniforms(m, scene, frame);
            self.uniforms.push(&u)
        });
        let at = Offsets {
            world,
            sky,
            clouds,
            rock,
            water,
            cars,
            dashboard,
            cockpit,
        };
        self.uniforms
            .upload(&gpu.device, &gpu.queue, &self.bind_layout);
        let (clouds, streaks, stars): (&[CloudDisc], &[Streak], &[drivey_core::Star]) =
            match frame.weather {
                Some(w) if !outlined(frame.look) => (&w.discs, &w.streaks, &w.stars),
                _ => (&[], &[], &[]),
            };
        self.weather_clouds.write(&gpu.device, &gpu.queue, clouds);
        self.weather_streaks.write(&gpu.device, &gpu.queue, streaks);
        self.weather_stars.write(&gpu.device, &gpu.queue, stars);
        let smoke = if outlined(frame.look) {
            &[]
        } else {
            frame.smoke
        };
        self.smoke.write(&gpu.device, &gpu.queue, smoke);
        let lamps = if outlined(frame.look) {
            &[]
        } else {
            frame.lamps
        };
        self.lamps.write(&gpu.device, &gpu.queue, lamps);
        match frame.look {
            Look::Normal | Look::Technicolor | Look::Cartoon => {
                self.draw_normal(gpu, scene, frame, target, &at)
            }
            Look::Blueprint | Look::Retro => self.draw_outlines(gpu, scene, frame, target, &at),
        }
    }

    /// The duotone silhouettes, multisampled, resolved into `target`.
    fn draw_normal(
        &self,
        gpu: &Gpu,
        scene: &Scene,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
        at: &Offsets,
    ) {
        let (_, bg) = palette(scene, frame, Part::Land);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("silhouettes"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(target),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(bg[0]),
                            g: f64::from(bg[1]),
                            b: f64::from(bg[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.uniforms.bind_group, &[0]);
            let draw = |pass: &mut wgpu::RenderPass<'_>, mesh: &Option<GpuMesh>, at: u32| {
                if let Some(mesh) = mesh {
                    pass.set_bind_group(0, &self.uniforms.bind_group, &[at]);
                    mesh.draw(pass);
                }
            };
            pass.set_pipeline(&self.opaque_pipeline);
            draw(&mut pass, &scene.opaque, at.world);
            draw(&mut pass, &scene.rock, at.rock);
            draw(&mut pass, &scene.water, at.water);
            // Drivey.js hides the sky only from the aerial and satellite
            // mounts, which a screensaver does not use.
            let sky = if cartoon_colours(scene, frame) {
                &scene.cartoon_sky
            } else {
                &scene.sky
            };
            draw(&mut pass, sky, at.sky);
            draw(&mut pass, &scene.clouds, at.clouds);
            if let Some((buffer, count)) = self.weather_clouds.live() {
                pass.set_pipeline(&self.cloud_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.clouds]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..CLOUD_VERTICES, 0..count);
                pass.set_pipeline(&self.opaque_pipeline);
            }
            for (car, &offset) in frame.cars.iter().zip(&at.cars) {
                if let Some(model) = scene.cars.get(car.model) {
                    draw(&mut pass, &model.opaque, offset);
                }
            }
            // Stars after everything solid, before the translucent layers
            // that may lie in front of them.
            if let Some((buffer, count)) = &scene.stars {
                pass.set_pipeline(&self.star_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.world]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
            if let Some((buffer, count)) = &scene.lights
                && lights_shown(scene) > 0.0
            {
                pass.set_pipeline(&self.star_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.world]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
            if let Some((buffer, count)) = self.lamps.live() {
                pass.set_pipeline(&self.star_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.world]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..count);
            }
            if let Some((buffer, count)) = self.weather_stars.live() {
                pass.set_pipeline(&self.star_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.clouds]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..count);
            }
            if let Some((buffer, count)) = self.weather_streaks.live() {
                pass.set_pipeline(&self.streak_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.world]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..count);
            }
            if let Some((buffer, count)) = self.smoke.live() {
                pass.set_pipeline(&self.streak_pipeline);
                pass.set_bind_group(0, &self.uniforms.bind_group, &[at.world]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..count);
            }
            pass.set_pipeline(&self.blend_pipeline);
            draw(&mut pass, &scene.transparent, at.world);
            for (car, &offset) in frame.cars.iter().zip(&at.cars) {
                if let Some(model) = scene.cars.get(car.model) {
                    draw(&mut pass, &model.windows, offset);
                }
            }
            if !at.dashboard.is_empty() {
                pass.set_pipeline(&self.opaque_pipeline);
                for (mesh, &offset) in scene.dashboard.iter().zip(&at.dashboard) {
                    draw(&mut pass, mesh, offset);
                }
            }
            if let Some(offset) = at.cockpit {
                pass.set_pipeline(&self.opaque_pipeline);
                draw(&mut pass, &scene.cockpit, offset);
            }
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// The blueprint look (Drivey.js's wireframe effect): every piece's id
    /// drawn flat, no sky, then a pass that outlines where ids change,
    /// pale on Prussian blue.  See-through pieces go into a texture of
    /// their own, behind solid ones but hiding nothing, so both outlines
    /// show (Drivey.js left them out, and the Star Gate with them).
    fn draw_outlines(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        frame: &Frame<'_>,
        target: &wgpu::TextureView,
        at: &Offsets,
    ) {
        let ids = self.ids.get_or_insert_with(|| {
            IdTarget::new(&gpu.device, &self.ids_layout, self.width, self.height)
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blueprint"),
            });
        let bind = &self.uniforms.bind_group;
        let draw = |pass: &mut wgpu::RenderPass<'_>, mesh: &Option<GpuMesh>, at: u32| {
            if let Some(mesh) = mesh {
                pass.set_bind_group(0, bind, &[at]);
                mesh.draw(pass);
            }
        };
        {
            let solid = wgpu::LoadOp::Clear(0.0);
            let mut pass = id_pass(&mut encoder, "solid ids", &ids.solid, &ids.depth, solid);
            pass.set_pipeline(&self.id_pipeline);
            draw(&mut pass, &scene.opaque, at.world);
            draw(&mut pass, &scene.rock, at.world);
            draw(&mut pass, &scene.water, at.world);
            draw(&mut pass, &scene.clouds, at.world);
            for (car, &offset) in frame.cars.iter().zip(&at.cars) {
                if let Some(model) = scene.cars.get(car.model) {
                    draw(&mut pass, &model.opaque, offset);
                }
            }
            for (mesh, &offset) in scene.dashboard.iter().zip(&at.dashboard) {
                draw(&mut pass, mesh, offset);
            }
            if let Some(offset) = at.cockpit {
                draw(&mut pass, &scene.cockpit, offset);
            }
            if let Some((buffer, count)) = &scene.stars {
                pass.set_pipeline(&self.star_id_pipeline);
                pass.set_bind_group(0, bind, &[at.world]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
        }
        {
            let mut pass = id_pass(
                &mut encoder,
                "glass ids",
                &ids.glass,
                &ids.depth,
                wgpu::LoadOp::Load,
            );
            pass.set_pipeline(&self.glass_id_pipeline);
            draw(&mut pass, &scene.transparent, at.world);
            for (car, &offset) in frame.cars.iter().zip(&at.cars) {
                if let Some(model) = scene.cars.get(car.model) {
                    draw(&mut pass, &model.windows, offset);
                }
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("outlines"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(match frame.look {
                Look::Retro => &self.retro_pipeline,
                _ => &self.blueprint_pipeline,
            });
            // The world's uniforms, for the fade between levels.
            pass.set_bind_group(0, &self.uniforms.bind_group, &[at.world]);
            pass.set_bind_group(1, &ids.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

/// A pass drawing ids into `view` (cleared to 0, the background), with
/// `depth` cleared or kept as `load` says.
fn id_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &'static str,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    load: wgpu::LoadOp<f32>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Seconds for one full turn of the hue in the technicolor look (Drivey.js
/// took 1000 frames, about 17 s at 60 Hz; this is slower).
const TECHNICOLOR_PERIOD: f32 = 180.0;

/// `color` with its hue turned by `turns` of a full circle: a rotation about
/// the grey axis (Drivey.js's `hueShift`, with 1/√3 where it had 0.55735,
/// which dimmed whites and greys halfway round).  Black and white stay; the
/// turn is linear, so turning a palette's ends turns every blend between
/// them.
fn hue_turn(color: [f32; 3], turns: f32) -> [f32; 3] {
    let axis = glam::Vec3::splat(1.0 / 3f32.sqrt());
    let c = glam::Vec3::from(color);
    let along = axis * axis.dot(c);
    let across = c - along;
    let (sin, cos) = (turns * std::f32::consts::TAU).sin_cos();
    let turned = across * cos + axis.cross(across) * sin + along;
    turned.clamp(glam::Vec3::ZERO, glam::Vec3::ONE).to_array()
}

/// The light through a day as the sun climbs: (sun height in degrees,
/// the duotone's full tint, its light end), lowest first.  Bold, saturated
/// colours like the levels' own tints rather than the real sky's paler
/// ones; at night even the light end stays a dim violet.
const RISING: [(f32, [f32; 3], [f32; 3]); 7] = [
    (-18.0, [0.14, 0.03, 0.40], [0.36, 0.20, 0.75]), // night: dark violet
    (-11.0, [0.10, 0.10, 0.55], [0.35, 0.35, 0.95]), // before dawn: indigo
    (-5.0, [0.42, 0.08, 0.75], [0.78, 0.52, 1.0]),   // dawn: purple
    (0.0, [1.0, 0.30, 0.10], [1.0, 0.85, 0.65]),     // sunrise: red-orange
    (4.0, [1.0, 0.62, 0.0], [1.0, 0.95, 0.80]),      // early sun: gold
    (12.0, [0.0, 0.62, 1.0], [1.0, 1.0, 1.0]),       // morning: cyan
    (40.0, [0.10, 0.42, 1.0], [1.0, 1.0, 1.0]),      // high sun: blue
];

/// The light as the sun sinks, like [`RISING`].
const SETTING: [(f32, [f32; 3], [f32; 3]); 8] = [
    (-18.0, [0.14, 0.03, 0.40], [0.36, 0.20, 0.75]), // night: dark violet
    (-14.0, [0.30, 0.04, 0.60], [0.55, 0.30, 0.90]), // late dusk: violet
    (-8.0, [0.40, 0.06, 0.72], [0.72, 0.45, 0.98]),  // twilight: purple
    (-3.0, [0.88, 0.12, 0.06], [1.0, 0.58, 0.40]),   // dusk: deep red
    (2.0, [1.0, 0.40, 0.0], [1.0, 0.90, 0.60]),      // sunset: orange
    (6.0, [1.0, 0.72, 0.08], [1.0, 1.0, 0.90]),      // low sun: gold
    (14.0, [0.0, 0.58, 1.0], [1.0, 1.0, 1.0]),       // afternoon: sky blue
    (40.0, [0.10, 0.42, 1.0], [1.0, 1.0, 1.0]),      // high sun: blue
];

/// The full tint and light end at sun height `e` on one curve: an eased
/// blend between the two entries either side, held beyond the ends.
fn sky_ramp(keys: &[(f32, [f32; 3], [f32; 3])], e: f32) -> ([f32; 3], [f32; 3]) {
    let next = keys.iter().position(|&(k, ..)| k > e).unwrap_or(keys.len());
    if next == 0 || next == keys.len() {
        let (_, c, l) = keys[next.min(keys.len() - 1)];
        return (c, l);
    }
    let ((e0, c0, l0), (e1, c1, l1)) = (keys[next - 1], keys[next]);
    let t = (e - e0) / (e1 - e0);
    let t = t * t * (3.0 - 2.0 * t);
    let mix = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    (mix(c0, c1), mix(l0, l1))
}

/// The full tint and light end for the sun at `sun`: the rising curve
/// before solar noon, the setting one after, eased into each other around
/// noon and midnight so the colour never jumps, even where the sun never
/// sets or never rises.
fn day_light(sun: SunPos) -> ([f32; 3], [f32; 3]) {
    let e = sun.elevation as f32;
    let w = (0.5 + 2.0 * (sun.hour_angle as f32).to_radians().sin()).clamp(0.0, 1.0);
    let w = w * w * (3.0 - 2.0 * w);
    let ((c0, l0), (c1, l1)) = (sky_ramp(&RISING, e), sky_ramp(&SETTING, e));
    let mix = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w);
    (mix(c0, c1), mix(l0, l1))
}

/// Which part of the scene a palette colours: they differ only in the
/// Cartoon look, on levels that keep their own land colour or have rock
/// that does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The ground and everything on it; also the clear colour.
    Land,
    /// The sky dome, clouds and the night sky.
    Sky,
    /// Rock that keeps the level's own colour (the coast's cliff), or
    /// concrete (Overpass's structure), lit by the time of day, in the
    /// Cartoon look, whatever the rest takes.
    Rock,
    /// A river's surface: water's blues in the Cartoon look, the land's
    /// palette otherwise.
    Water,
}

/// The palette and background colour `part` of `frame` is drawn with: the
/// level's, turned through the hues over time in the technicolor look, or
/// the sky's colour for where the sun stands now in the Cartoon look;
/// then greyed by clouds and lit by lightning.
fn palette(scene: &Scene, frame: &Frame<'_>, part: Part) -> (Tints, [f32; 3]) {
    let (tints, background) = look_palette(scene, frame, part);
    match frame.weather {
        Some(w) if !outlined(frame.look) && (w.overcast > 0.0 || w.flash > 0.0) => {
            let ground = if scene.sea && cartoon_colours(scene, frame) {
                // The water under the same clouds as everything else.
                let water = Tints {
                    dark: background,
                    full: background,
                    light: background,
                };
                weathered(water, w.overcast, w.snowy, w.flash).full
            } else {
                weathered(tints, w.overcast, w.snowy, w.flash).blend(scene.ground)
            };
            (weathered(tints, w.overcast, w.snowy, w.flash), ground)
        }
        _ => (tints, background),
    }
}

/// How far road paint goes toward its own colour: most of the way, so it
/// still carries a little of the scene's hue rather than standing apart
/// from the sky.
const PAINT_MIX: f32 = 0.7;

/// How bright road paint is at night, against its daytime colour.
const PAINT_NIGHT: f32 = 0.45;

/// How far road paint goes toward its own colour (off-white, the centre
/// line yellow; see the shader): [`PAINT_MIX`] in the Cartoon look under
/// an open sky, day and night (darker at night, see [`paint_light`]),
/// none otherwise.
fn paint_amount(scene: &Scene, frame: &Frame<'_>) -> f32 {
    if !cartoon_colours(scene, frame) {
        return 0.0;
    }
    PAINT_MIX
}

/// Whether `frame` takes the Cartoon look's sky colours: under an open
/// sky, unless the original's time of day is chosen, which keeps each
/// level's classic colours throughout: sky, land, lights, aircraft and
/// billboards as in the Normal look.
fn cartoon_colours(scene: &Scene, frame: &Frame<'_>) -> bool {
    frame.look == Look::Cartoon && scene.open_sky && !crate::clock::classic()
}

/// How bright road paint is: 1 by day, easing down through sunset to
/// [`PAINT_NIGHT`].
fn paint_light() -> f32 {
    let e = crate::clock::sun_now().elevation as f32;
    let t = ((e + 4.0) / 8.0).clamp(0.0, 1.0);
    PAINT_NIGHT + (1.0 - PAINT_NIGHT) * t * t * (3.0 - 2.0 * t)
}

/// How much the holiday lights show, 0..1: in the festive days (15
/// December to 7 January) after sunset, coming on as the sun sinks to 5°
/// below the horizon (and going off likewise before sunrise).
fn lights_shown(scene: &Scene) -> f32 {
    if scene.lights.is_none() || !crate::clock::festive_now() {
        return 0.0;
    }
    after_sunset()
}

/// 0 while the sun is up, coming on at sunset to 1 at 5° below: when the
/// holiday and obstruction lights shine.
/// The direction to the sun in world space (z up).  The levels have no
/// compass: the sun stands at −y at solar noon, toward −x in the morning
/// and +x in the afternoon, at its real height.
fn sun_direction() -> glam::DVec3 {
    let sun = crate::clock::sun_now();
    let (e, h) = (sun.elevation.to_radians(), sun.hour_angle.to_radians());
    glam::DVec3::new(h.sin() * e.cos(), -h.cos() * e.cos(), e.sin())
}

fn after_sunset() -> f32 {
    let e = crate::clock::sun_now().elevation as f32;
    let t = (-e / 5.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Whether `look` draws outlines rather than silhouettes (no weather).
fn outlined(look: Look) -> bool {
    matches!(look, Look::Blueprint | Look::Retro)
}

/// `tints` under the weather: greyer and darker as rain clouds cover the
/// sky, paler under snow clouds, and the sky lit up by lightning behind
/// silhouettes that stay dark.
fn weathered(tints: Tints, overcast: f32, snowy: bool, flash: f32) -> Tints {
    let grey = |c: [f32; 3], level: f32| {
        let l = (0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]) * level;
        [l.min(1.0); 3]
    };
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    };
    let o = overcast.clamp(0.0, 1.0);
    let (full, light) = if snowy {
        (
            mix(tints.full, grey(tints.full, 1.1), 0.35 * o),
            mix(tints.light, [0.9; 3], 0.3 * o),
        )
    } else {
        (
            mix(tints.full, grey(tints.full, 0.85), 0.4 * o),
            mix(tints.light, grey(tints.light, 0.7), 0.45 * o),
        )
    };
    let f = flash.clamp(0.0, 1.0);
    Tints {
        dark: mix(tints.dark, full, 0.1 * f),
        full: mix(full, [0.9, 0.92, 1.0], 0.6 * f),
        light: mix(light, [1.0; 3], f),
    }
}

/// How far the land's colour goes toward the sky's at night, on levels
/// that keep their own land colour in the Cartoon look.
const LAND_NIGHT_SKY: f32 = 0.3;

/// The land's full tint in the Cartoon look on levels that keep their own
/// colour: the level's `tint` lit by the sky's `light`, drawn toward the
/// sky's colour `sky` as the sun sinks below the horizon `elevation`
/// degrees, all the way 12° down.
fn land_light(tint: [f32; 3], sky: [f32; 3], light: [f32; 3], elevation: f32) -> [f32; 3] {
    let t = (-elevation / 12.0).clamp(0.0, 1.0);
    let night = LAND_NIGHT_SKY * t * t * (3.0 - 2.0 * t);
    std::array::from_fn(|i| {
        let lit = tint[i] * light[i];
        lit + (sky[i] - lit) * night
    })
}

/// The sea's very dark blue at night.
const SEA_NIGHT: [f32; 3] = [0.02, 0.03, 0.1];
/// Overpass's concrete in the Cartoon look: a warm pale grey.
const CONCRETE: [f32; 3] = [0.7, 0.68, 0.63];

/// The sea's full tint in the Cartoon look: the midday sky's blue, only
/// darker as the sky's `light` dims (never taking its sunset hues), going
/// to [`SEA_NIGHT`] as the sun sinks to 12° below the horizon `elevation`.
fn sea_colour(light: [f32; 3], elevation: f32) -> [f32; 3] {
    let blue = sky_ramp(&SETTING, 90.0).0;
    let bright = (0.3 * light[0] + 0.59 * light[1] + 0.11 * light[2]).min(1.0);
    let t = (-elevation / 12.0).clamp(0.0, 1.0);
    let night = t * t * (3.0 - 2.0 * t);
    std::array::from_fn(|i| {
        let lit = blue[i] * bright;
        lit + (SEA_NIGHT[i] - lit) * night
    })
}

/// Water's palette in the Cartoon look, its full tint [`sea_colour`]:
/// deeper blue near (shade 0), paler toward the light far off (shade 1),
/// all of it going dark at night.
fn water_tints(light: [f32; 3], elevation: f32) -> Tints {
    let full = sea_colour(light, elevation);
    let t = (-elevation / 12.0).clamp(0.0, 1.0);
    let day = 1.0 - t * t * (3.0 - 2.0 * t);
    Tints {
        dark: full.map(|c| c * 0.55),
        full,
        light: full.map(|c| c + (1.0 - c) * 0.35 * day),
    }
}

/// The palette and background colour of `part` in `frame`'s look, before
/// the weather.  The Cartoon look colours only roads under an open sky:
/// the tunnel and the fantasy levels keep their own colours; where the
/// land keeps its own colour, only the sky takes the sky's.
fn look_palette(scene: &Scene, frame: &Frame<'_>, part: Part) -> (Tints, [f32; 3]) {
    if cartoon_colours(scene, frame) {
        let sun = crate::clock::sun_now();
        let (sky, light) = day_light(sun);
        let full = if part == Part::Rock {
            land_light(scene.rock_tint, sky, light, sun.elevation as f32)
        } else if scene.own_land && part == Part::Land {
            land_light(scene.tints.full, sky, light, sun.elevation as f32)
        } else {
            sky
        };
        let tints = if part == Part::Water {
            water_tints(light, sun.elevation as f32)
        } else {
            Tints {
                full,
                light,
                ..scene.tints
            }
        };
        let background = if scene.sea && part == Part::Land {
            Tints {
                full: sea_colour(light, sun.elevation as f32),
                ..tints
            }
            .blend(scene.ground)
        } else {
            tints.blend(scene.ground)
        };
        return (tints, background);
    }
    if frame.look != Look::Technicolor {
        return (scene.tints, scene.background);
    }
    let turns = (frame.time / TECHNICOLOR_PERIOD).fract();
    let t = scene.tints;
    (
        Tints {
            dark: hue_turn(t.dark, turns),
            full: hue_turn(t.full, turns),
            light: hue_turn(t.light, turns),
        },
        hue_turn(scene.background, turns),
    )
}

fn attachments(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> (wgpu::TextureView, wgpu::TextureView) {
    let size = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let make = |label, format| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: SAMPLES,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    (make("msaa colour", format), make("depth", DEPTH_FORMAT))
}

/// Colour format for offscreen dumps.  Not sRGB-tagged: like WebGL, the
/// shader's values go to the bytes unchanged.
pub const DUMP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// An offscreen colour target with a readback buffer, reused frame after
/// frame: for `--dump` and for hosts that want pixels rather than a
/// surface (the macOS saver draws them through AppKit).
#[derive(Debug)]
pub struct Offscreen {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    width: u32,
    height: u32,
    bytes_per_row: u32,
}

impl Offscreen {
    /// A target of `width × height` in [`DUMP_FORMAT`].
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Offscreen {
        let (width, height) = (width.max(1), height.max(1));
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DUMP_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bytes_per_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Offscreen {
            texture,
            view,
            readback,
            width,
            height,
            bytes_per_row,
        }
    }

    /// Size in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Render one frame and copy it into `rgba` as tightly packed RGBA8
    /// rows (resized as needed).  `renderer` must match this target's
    /// size.
    pub fn render_into(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        frame: &Frame<'_>,
        rgba: &mut Vec<u8>,
    ) -> Result<()> {
        renderer.render(gpu, scene, frame, &self.view);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bytes_per_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| anyhow!("waiting for the GPU: {e}"))?;
        rx.recv()
            .context("map callback never ran")?
            .context("mapping the readback buffer")?;
        {
            let data = self
                .readback
                .slice(..)
                .get_mapped_range()
                .map_err(|e| anyhow!("reading the mapped buffer: {e}"))?;
            let row_bytes = (self.width * 4) as usize;
            rgba.clear();
            rgba.reserve(row_bytes * self.height as usize);
            for row in data.chunks(self.bytes_per_row as usize) {
                rgba.extend_from_slice(&row[..row_bytes]);
            }
        }
        self.readback.unmap();
        Ok(())
    }
}

/// Render one frame offscreen and return it as RGBA8 rows.
pub fn render_to_rgba(
    gpu: &Gpu,
    renderer: &mut Renderer,
    scene: &Scene,
    frame: &Frame<'_>,
) -> Result<Vec<u8>> {
    let target = Offscreen::new(gpu, renderer.width, renderer.height);
    let mut rgba = Vec::new();
    target.render_into(gpu, renderer, scene, frame, &mut rgba)?;
    Ok(rgba)
}

#[cfg(test)]
mod rank_tests {
    use super::*;
    use wgpu::{Backend, DeviceType, PowerPreference};

    const NVIDIA: u32 = 0x10de;

    /// The best of `adapters` (kind, backend, vendor) under `power`.
    fn best(
        adapters: &[(DeviceType, Backend, u32)],
        power: PowerPreference,
    ) -> (DeviceType, Backend, u32) {
        *adapters
            .iter()
            .min_by_key(|(k, b, v)| adapter_rank(*k, *b, *v, power))
            .unwrap()
    }

    #[test]
    fn hue_turn_spins_colours_and_keeps_black_and_white() {
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        for turns in [0.0, 0.25, 0.5, 0.9] {
            assert!(close(hue_turn([0.0; 3], turns), [0.0; 3]));
            assert!(close(hue_turn([1.0; 3], turns), [1.0; 3]));
        }
        // A third of a turn carries red to green and green to blue.
        assert!(close(hue_turn([1.0, 0.0, 0.0], 1.0 / 3.0), [0.0, 1.0, 0.0]));
        assert!(close(hue_turn([0.0, 1.0, 0.0], 1.0 / 3.0), [0.0, 0.0, 1.0]));
        // A whole turn comes back.
        let orange = [1.0, 0.5, 0.1];
        assert!(close(hue_turn(orange, 1.0), orange));
        assert!(!close(hue_turn(orange, 0.5), orange));
    }

    #[test]
    fn the_sea_stays_blue_and_darkens_to_night() {
        let mut last = f32::MAX;
        for e in (-30..=60).rev() {
            for hour_angle in [-90.0, 90.0] {
                let (_, light) = day_light(SunPos {
                    elevation: f64::from(e),
                    hour_angle,
                });
                let sea = sea_colour(light, e as f32);
                // Blue, never brown, whatever colour the sky turns; a
                // river's shades too.
                let river = water_tints(light, e as f32);
                for c in [sea, river.dark, river.full, river.light] {
                    assert!(c[2] >= c[1] && c[1] >= c[0], "{e} deg: {c:?}");
                }
                if hour_angle > 0.0 {
                    let level = sea[2];
                    assert!(level <= last + 1e-4, "{e} deg: brighter as the sun sinks");
                    last = level;
                }
            }
        }
        let night = sea_colour(
            day_light(SunPos {
                elevation: -30.0,
                hour_angle: 180.0,
            })
            .1,
            -30.0,
        );
        assert!(night.iter().all(|&c| c < 0.15), "{night:?}");
    }

    #[test]
    fn day_light_follows_the_sun() {
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        let at = |elevation, hour_angle| {
            day_light(SunPos {
                elevation,
                hour_angle,
            })
        };
        // On a key height, its colour: rising in the morning, setting after.
        for (e, colour, _) in RISING {
            assert!(close(at(f64::from(e), -90.0).0, colour));
        }
        for (e, colour, _) in SETTING {
            assert!(close(at(f64::from(e), 90.0).0, colour));
        }
        // Deep night: dark violet, and even the light end stays dim.
        let (night, moon) = at(-40.0, 180.0);
        assert!(night[2] > night[0] && night[0] > night[1] && night[2] < 0.5);
        assert!(moon[2] > moon[0] && moon.iter().all(|&c| c < 0.8));
        // High sun: the light end is white.
        assert!(close(at(60.0, 0.0).1, [1.0; 3]));
    }

    #[test]
    fn day_light_never_jumps() {
        use drivey_core::sun::{days_from_civil, position, zone_place};
        let places = [
            ("America/Denver", 2026, 12, 21),
            ("Arctic/Longyearbyen", 2026, 6, 21), // the sun never sets
            ("Arctic/Longyearbyen", 2026, 12, 21), // it never rises
            ("Europe/Berlin", 2026, 3, 20),
            ("America/Santiago", 2026, 12, 21),
            ("Africa/Nairobi", 2026, 9, 23),
        ];
        for (zone, y, m, d) in places {
            let (lat, lon) = zone_place(zone).unwrap();
            let start = days_from_civil(y, m, d) as f64 * 86_400.0;
            let light =
                |minute: i32| day_light(position(start + f64::from(minute) * 60.0, lat, lon));
            // Dawn at the equator moves a channel up to ~0.045 a minute; a jump
            // would be far more.
            for minute in 0..1440 {
                let (a, b) = (light(minute), light(minute + 1));
                let near =
                    |x: [f32; 3], y: [f32; 3]| x.iter().zip(y).all(|(p, q)| (p - q).abs() < 0.06);
                assert!(near(a.0, b.0) && near(a.1, b.1), "{zone} {minute}");
            }
        }
    }

    #[test]
    fn day_light_through_a_winter_day() {
        use drivey_core::sun::{days_from_civil, position, zone_place};
        let (lat, lon) = zone_place("Europe/London").unwrap();
        // UTC hour on the December solstice (sunrise 08:04, sunset 15:53)
        // to the full tint.
        let tint = |hour: f64| {
            let t = days_from_civil(2026, 12, 21) as f64 * 86_400.0 + hour * 3600.0;
            day_light(position(t, lat, lon)).0
        };
        // 06:45: still night-dark; 07:45: dawn, before the sunrise rose.
        assert!(tint(6.75)[0] < 0.25);
        let dawn = tint(7.75);
        assert!(dawn[0] > 0.3 && dawn[0] < 0.95);
        // 11:00: daylight; 16:05, after sunset: deep red, not orange.
        assert!(tint(11.0)[2] > 0.5);
        let dusk = tint(16.0 + 5.0 / 60.0);
        assert!(dusk[0] > dusk[1] * 3.0);
    }

    #[test]
    fn vulkan_except_on_intel() {
        // A desktop with one NVIDIA card: Vulkan.
        let desktop = [
            (DeviceType::DiscreteGpu, Backend::Vulkan, NVIDIA),
            (DeviceType::DiscreteGpu, Backend::Dx12, NVIDIA),
            (DeviceType::Cpu, Backend::Dx12, 0x1414),
        ];
        assert_eq!(best(&desktop, PowerPreference::LowPower).1, Backend::Vulkan);
        // A hybrid laptop: the Intel chip, on DirectX 12.
        let laptop = [
            (DeviceType::DiscreteGpu, Backend::Vulkan, NVIDIA),
            (DeviceType::IntegratedGpu, Backend::Vulkan, INTEL),
            (DeviceType::IntegratedGpu, Backend::Dx12, INTEL),
            (DeviceType::DiscreteGpu, Backend::Dx12, NVIDIA),
        ];
        assert_eq!(
            best(&laptop, PowerPreference::LowPower),
            (DeviceType::IntegratedGpu, Backend::Dx12, INTEL)
        );
        // Asking for the fast one: the NVIDIA card, on Vulkan.
        assert_eq!(
            best(&laptop, PowerPreference::HighPerformance),
            (DeviceType::DiscreteGpu, Backend::Vulkan, NVIDIA)
        );
        // Intel with no DirectX 12: Vulkan, not the software renderer.
        let old = [
            (DeviceType::IntegratedGpu, Backend::Vulkan, INTEL),
            (DeviceType::Cpu, Backend::Dx12, 0x1414),
        ];
        assert_eq!(best(&old, PowerPreference::LowPower).1, Backend::Vulkan);
    }
}
