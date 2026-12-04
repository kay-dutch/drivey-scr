//! Drivey as a screensaver: windows, the GPU renderer, and the
//! screensaver shell.  See `HANDOFF.md` at the repository root.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod cli;
mod configure;
mod present;
mod priority;

use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use drivey_core::Schedule;
use drivey_core::settings::Settings;

use drivey_gpu::{Loader, render};

use cli::{Cli, Mode};

/// Log lines go to stderr and to `drivey-scr.log` beside the settings
/// file (the Windows build has no console).  Runs append, so a run that
/// a later one follows (the host relaunches its preview after the
/// full-screen one) stays readable; the file starts over past 1 MB.
#[derive(Clone)]
struct Tee {
    file: Option<std::sync::Arc<std::sync::Mutex<std::fs::File>>>,
}

impl Tee {
    fn open() -> Tee {
        let file = Settings::path()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .and_then(|dir| {
                std::fs::create_dir_all(&dir).ok()?;
                let path = dir.join("drivey-scr.log");
                let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20);
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(!too_big)
                    .truncate(too_big)
                    .write(true)
                    .open(path)
                    .ok()
            })
            .map(|f| std::sync::Arc::new(std::sync::Mutex::new(f)));
        Tee { file }
    }
}

impl std::io::Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(file) = &self.file
            && let Ok(mut f) = file.lock()
        {
            let _ = f.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(file) = &self.file
            && let Ok(mut f) = file.lock()
        {
            let _ = f.flush();
        }
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Tee {
    type Writer = Tee;

    fn make_writer(&'a self) -> Tee {
        self.clone()
    }
}

fn init_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("DRIVEY_LOG")
                // wgpu's own messages come through the `log` bridge; only
                // its warnings and errors are worth the file.
                .unwrap_or_else(|_| {
                    tracing_subscriber::EnvFilter::new(
                        "info,wgpu=warn,wgpu_core=warn,wgpu_hal=warn,naga=warn",
                    )
                }),
        )
        .with_writer(Tee::open())
        .with_target(false)
        .compact()
        .init();
    // A panic would otherwise vanish with the missing console.
    std::panic::set_hook(Box::new(|info| {
        tracing::error!(%info, "panic");
    }));
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        args = ?std::env::args().skip(1).collect::<Vec<_>>(),
        "drivey-scr starting"
    );
}

fn dump(cli: &Cli, settings: &Settings, loader: &Loader, path: &std::path::Path) -> Result<()> {
    let seed = cli.seed();
    let name = Schedule::new(
        settings.level_names(),
        None,
        std::time::Duration::ZERO,
        seed,
    )
    .level()
    .to_string();
    let mut loaded = loader.load(&name, seed)?;
    if cli.seconds > 0.0 {
        let started = Instant::now();
        loaded.sim.run(loaded.models.main_road(), cli.seconds);
        tracing::info!(
            seconds = cli.seconds,
            along = format_args!("{:.3}", loaded.sim.along()),
            speed = format_args!("{:.1}", loaded.sim.car.velocity.length()),
            ms = started.elapsed().as_millis(),
            "drove"
        );
    }
    let (width, height) = cli.size;
    let gpu = render::Gpu::headless()?;
    let mut renderer = render::Renderer::new(&gpu, render::DUMP_FORMAT, width, height);
    let scene = render::Scene::new(&gpu, &loaded.level, &loaded.models, &loaded.car_models);
    let started = Instant::now();
    let view = drivey_core::camera::View::plain(settings.camera);
    let cars = loaded.car_instances(&view);
    if let Some(nearest) = loaded
        .sim
        .others
        .iter()
        .map(|c| c.position.distance(loaded.sim.car.position))
        .min_by(f64::total_cmp)
    {
        tracing::info!(
            cars = loaded.sim.others.len(),
            nearest_m = format_args!("{nearest:.1}"),
            "traffic"
        );
        let me = &loaded.sim.car;
        let dir = me.dir();
        let left = dir.perp();
        for other in &loaded.sim.others {
            let rel = other.position - me.position;
            let (ahead, lateral) = (rel.dot(dir), rel.dot(left));
            if ahead.abs() < 250.0 {
                tracing::debug!(
                    ahead = format_args!("{ahead:.1}"),
                    left = format_args!("{lateral:.1}"),
                    heading = format_args!("{:.2}", other.dir().dot(dir)),
                    "car nearby"
                );
            }
        }
    }
    let frame = render::Frame {
        pose: loaded.pose(),
        view,
        fade: 0.0,
        time: cli.seconds as f32,
        cars: &cars,
        dashboard: loaded.dashboard_matrices(&view),
        cockpit: loaded.cockpit_visible(&view),
        look: loaded.look,
    };
    let rgba = render::render_to_rgba(&gpu, &mut renderer, &scene, &frame)?;
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    drivey_gpu::write_png(path, &rgba, width, height)?;
    tracing::info!(
        path = %path.display(),
        width,
        height,
        camera = ?settings.camera,
        ms = format_args!("{ms:.1}"),
        "wrote dump"
    );
    Ok(())
}

fn main() -> Result<()> {
    init_logging();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let (mode, cli) = match cli::windows_saver_args(&raw) {
        Some(mode) => {
            // The screensaver host passes only /s, /p or /c; the user's
            // options come from the registry.
            let saved = present::saved_args();
            let args = std::iter::once("drivey-scr".to_string()).chain(saved);
            (mode, Cli::parse_from(args))
        }
        None => {
            let cli = Cli::parse();
            (cli.mode(), cli)
        }
    };
    let settings = cli.settings(Settings::load());
    if cli.save {
        settings.save().context("saving settings")?;
        return Ok(());
    }
    tracing::info!(
        level = settings.level,
        minutes = settings.minutes,
        side = ?settings.side,
        camera = ?settings.camera,
        speed_mph = settings.speed,
        cars = settings.cars,
        "settings"
    );
    let loader = Loader {
        levels_dir: cli.levels_dir.clone(),
        side: settings.side,
        speed_mph: settings.speed,
        cars: settings.cars,
        dashboard: settings.dashboard,
        look: settings.look,
    };
    match mode {
        Mode::Configure { parent } => {
            #[cfg(windows)]
            {
                let saved = configure::run(parent)?;
                tracing::info!(saved, "settings dialog closed");
            }
            #[cfg(not(windows))]
            {
                // The macOS bundle has its sheet; here the file is shown.
                let _ = parent;
                let path = Settings::path().context("no settings directory on this system")?;
                tracing::info!(path = %path.display(), "settings file");
                for line in settings.to_toml().context("encoding settings")?.lines() {
                    tracing::info!("{line}");
                }
            }
            Ok(())
        }
        Mode::Dump { path } => dump(&cli, &settings, &loader, &path),
        mode => {
            let levels = settings.level_names();
            app::run(
                app::Options {
                    mode,
                    levels,
                    period: settings.period(),
                    mount: settings.camera,
                    exit_after: cli.exit_after(),
                    snapshot_after: cli.snapshot_after(),
                    seed: cli.seed(),
                    size: cli.size,
                    fps: settings.fps,
                    monitors: settings.monitors.clone(),
                },
                loader,
            )
        }
    }
}
