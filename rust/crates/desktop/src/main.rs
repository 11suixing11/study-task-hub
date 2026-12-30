#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
use std::path::PathBuf;
use study_task_desktop::Dashboard;

fn main() -> eframe::Result {
    let (demo, explicit_root) = arguments().map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("embedded app icon"),
            )
            .with_inner_size([1210., 760.])
            .with_min_inner_size([360., 560.]),
        ..Default::default()
    };
    eframe::run_native(
        "学习任务中心 · Rust 开发预览",
        options,
        Box::new(move |cc| {
            let path = if demo {
                PathBuf::from(":memory:")
            } else {
                let root = match explicit_root {
                    Some(path) => path,
                    None => default_data_root()?,
                };
                #[cfg(not(target_os = "linux"))]
                std::fs::create_dir_all(&root)?;
                root.join("preview.db")
            };
            Ok(Box::new(Dashboard::open(&cc.egui_ctx, &path, demo)?))
        }),
    )
}

fn arguments() -> Result<(bool, Option<PathBuf>), std::io::Error> {
    let mut demo = false;
    let mut root = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--demo" {
            demo = true;
        } else if arg == "--data-dir" && root.is_none() {
            root = Some(PathBuf::from(args.next().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "--data-dir requires a directory",
                )
            })?));
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Usage: study-task-desktop [--demo] [--data-dir DIRECTORY]",
            ));
        }
    }
    if demo && root.is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Demo mode uses memory storage; omit --data-dir",
        ));
    }
    Ok((demo, root))
}

fn default_data_root() -> Result<PathBuf, std::io::Error> {
    #[cfg(target_os = "windows")]
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("StudyTaskHub-Rust-Preview"));
    #[cfg(not(target_os = "windows"))]
    let root = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".local/share"))
        })
        .map(|p| p.join("study-task-hub-rust"));
    root.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Application data directory is unavailable; use --data-dir",
        )
    })
}
