//! Render the real native window with in-memory fixtures only.
use eframe::{
    App,
    egui::{self, ViewportCommand},
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
struct Snapshot {
    app: study_task_desktop::Dashboard,
    frame: usize,
    inbox: bool,
    study: bool,
    portals: bool,
    empty: bool,
    compact: bool,
    done: Arc<AtomicBool>,
    start: Instant,
}
impl App for Snapshot {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.frame == 2 && self.portals {
            self.app.show_platforms();
        }
        if self.frame == 2 && !self.empty {
            if self.study {
                self.app.simulate_study();
            } else if self.inbox {
                self.app.simulate_partial();
            } else {
                self.app.simulate_pta();
            }
        }
        self.app.ui(ui, frame);
        let ctx = ui.ctx();
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_after(Duration::from_millis(35));
        self.frame += 1;
        if self.frame >= 10
            && (!self.portals || self.start.elapsed() >= Duration::from_millis(800))
            && !self.done.load(Ordering::Acquire)
        {
            let done = self.done.clone();
            let view = if self.portals {
                "platforms"
            } else if self.empty {
                "empty"
            } else if self.study {
                "study"
            } else if self.inbox {
                "inbox"
            } else {
                "preview"
            };
            let suffix = if self.compact { "-compact" } else { "" };
            let filename = format!("{view}{suffix}.png");
            ctx.request_screenshot(move |image| {
                let data: Vec<_> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
                let dest = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target")
                    .join(filename);
                image::save_buffer(
                    dest,
                    &data,
                    image.resolution()[0] as u32,
                    image.resolution()[1] as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                done.store(true, Ordering::Release);
            });
        }
        assert!(
            self.start.elapsed() < Duration::from_secs(20),
            "preview timeout"
        );
        if self.done.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}
fn main() -> eframe::Result {
    let compact = std::env::args_os().any(|a| a == "--compact");
    let portals = std::env::args_os().any(|a| a == "--platforms");
    let empty = portals || std::env::args_os().any(|a| a == "--empty");
    let size = if compact {
        [1020., 645.]
    } else {
        [1210., 760.]
    };
    eframe::run_native(
        "Preview smoke",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size(size)
                .with_visible(false),
            ..Default::default()
        },
        Box::new(move |cc| {
            Ok(Box::new(Snapshot {
                app: study_task_desktop::Dashboard::open(
                    &cc.egui_ctx,
                    Path::new(":memory:"),
                    !empty,
                )?,
                frame: 0,
                compact,
                empty,
                portals,
                study: std::env::args_os().any(|a| a == "--study"),
                inbox: std::env::args_os().any(|a| a == "--inbox"),
                done: Arc::default(),
                start: Instant::now(),
            }))
        }),
    )
}
