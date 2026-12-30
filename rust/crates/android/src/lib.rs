#![cfg(target_os = "android")]

use android_activity::AndroidApp;
use eframe::{EframePumpStatus, NativeOptions, UserEvent};
use study_task_android_bridge as bridge;
use study_task_desktop::Dashboard;
use winit::{event_loop::EventLoop, platform::android::EventLoopBuilderExtAndroid};

// winit 0.30 receives Android's content rect but does not forward its insets.
// Feed the actual physical safe area to egui before every frame, including IME
// and rotation changes. No fixed status-bar height or drawing offset is assumed.
struct AndroidDashboard {
    dashboard: Dashboard,
    app: AndroidApp,
}

impl eframe::App for AndroidDashboard {
    fn raw_input_hook(&mut self, ctx: &eframe::egui::Context, input: &mut eframe::egui::RawInput) {
        let Some(window) = self.app.native_window() else {
            return;
        };
        let rect = self.app.content_rect();
        let scale = ctx.native_pixels_per_point().unwrap_or(1.) * ctx.zoom_factor();
        let width = window.width();
        let height = window.height();
        if scale > 0.
            && rect.left >= 0
            && rect.top >= 0
            && rect.right <= width
            && rect.bottom <= height
            && rect.right > rect.left
            && rect.bottom > rect.top
        {
            input.safe_area_insets = Some(eframe::egui::SafeAreaInsets(
                eframe::egui::epaint::MarginF32 {
                    left: rect.left as f32 / scale,
                    top: rect.top as f32 / scale,
                    right: (width - rect.right) as f32 / scale,
                    bottom: (height - rect.bottom) as f32 / scale,
                },
            ));
        }
    }
    fn logic(&mut self, ctx: &eframe::egui::Context, frame: &mut eframe::Frame) {
        self.dashboard.logic(ctx, frame);
    }
    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        // egui 0.38's root UI covers the viewport, including the system bars.
        let safe = ui.ctx().content_rect();
        let mut content = ui.new_child(eframe::egui::UiBuilder::new().max_rect(safe));
        content.set_clip_rect(safe);
        self.dashboard.ui(&mut content, frame);
    }
    fn on_exit(&mut self) {
        self.dashboard.on_exit();
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    // Keep diagnostics independent of page, account, and database contents.
    std::panic::set_hook(Box::new(|_| eprintln!("Study Task Hub: native failure")));
    let Some(root) = app.internal_data_path() else {
        return;
    };
    // SAFETY: android-activity owns the reference through android_main.
    if unsafe { bridge::attach(app.activity_as_ptr(), &root) }.is_err() {
        return;
    }
    if run(app).is_err() {
        eprintln!("Study Task Hub: initialization failed");
    }
    bridge::detach();
}

fn run(app: AndroidApp) -> Result<(), Box<dyn std::error::Error>> {
    let path = bridge::database().ok_or("missing private directory")?;
    let activity = app.clone();
    let options = NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    // winit 0.30 consumes MainEvent::Destroy without exiting the loop. Pump
    // explicitly so Java's onDestroy can invalidate sessions and join this thread.
    let mut events = EventLoop::<UserEvent>::with_user_event()
        .with_android_app(options.android_app.clone().ok_or("missing activity")?)
        .build()?;
    let mut ui = eframe::create_native(
        "学习任务中心",
        options,
        Box::new(move |cc| {
            Ok(Box::new(AndroidDashboard {
                dashboard: Dashboard::open(&cc.egui_ctx, path, false)?,
                app: activity,
            }))
        }),
        &events,
    );
    while !bridge::destroyed() {
        if matches!(
            ui.pump_eframe_app(&mut events, None),
            EframePumpStatus::Exit(_)
        ) {
            break;
        }
    }
    Ok(())
}
