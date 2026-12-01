//! The GPU side of Drivey: the wgpu renderer with the silhouette shader,
//! and the loader that turns a level name into meshes and a driving car.
//! Used by the `drivey-scr` app and by the macOS `.saver` bundle.

pub mod loader;
pub mod render;

pub use loader::{Loaded, Loader};
pub use render::{
    CarInstance, DUMP_FORMAT, Frame, Gpu, Offscreen, PREFERRED_BACKENDS, Renderer, Scene, instance,
    render_to_rgba,
};

/// Write RGBA8 rows as a PNG.
pub fn write_png(
    path: &std::path::Path,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> anyhow::Result<()> {
    use anyhow::Context;
    image::save_buffer(path, rgba, width, height, image::ColorType::Rgba8)
        .with_context(|| format!("writing {}", path.display()))
}
