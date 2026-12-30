//! Read-only history for the task in the detail pane.
use super::*;
use std::sync::Arc;
use study_task_store::{EventOrigin, TaskEvent};

#[cfg(test)]
mod tests;

struct Snapshot {
    task_id: String,
    revision: i32,
    // Cache failures too. Only a successful read can report an empty history.
    events: Option<Vec<TaskEvent>>,
}

pub(super) fn show(ui: &mut Ui, repo: &Repository, task: &Task) {
    show_with(ui, task, |id| repo.timeline(id));
}

fn show_with(
    ui: &mut Ui,
    task: &Task,
    load: impl FnOnce(&str) -> Result<Vec<TaskEvent>, StoreError>,
) {
    egui::CollapsingHeader::new("变更记录")
        .id_salt(("task_timeline", &task.id))
        .show(ui, |ui| {
            // Keep one snapshot per dashboard, even when the enclosing scroll area
            // changes its id with the selection. Never hold egui's lock during I/O.
            let key = egui::Id::unique("task_timeline_snapshot");
            let cached = ui.ctx().data(|data| data.get_temp::<Arc<Snapshot>>(key));
            let snapshot = cached
                .filter(|s| s.task_id == task.id && s.revision == task.revision)
                .unwrap_or_else(|| {
                    let snapshot = Arc::new(Snapshot {
                        task_id: task.id.clone(),
                        revision: task.revision,
                        events: load(&task.id).ok(),
                    });
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(key, snapshot.clone()));
                    snapshot
                });
            if history(ui, snapshot.events.as_deref()) {
                ui.ctx().data_mut(|data| data.remove::<Arc<Snapshot>>(key));
                ui.ctx().request_repaint();
            }
        });
}

fn history(ui: &mut Ui, events: Option<&[TaskEvent]>) -> bool {
    let Some(events) = events else {
        return ui
            .horizontal_wrapped(|ui| {
                ui.colored_label(RED, "变更记录读取失败");
                ui.button("重试").clicked()
            })
            .inner;
    };
    let refresh = ui
        .horizontal_wrapped(|ui| {
            if events.is_empty() {
                caption(ui, "暂无变更记录");
            } else {
                caption(ui, "本地时间 · 最新在前");
            }
            ui.button("刷新").clicked()
        })
        .inner;
    if events.is_empty() {
        caption(ui, "记录从功能启用后开始积累。");
    } else {
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 14,
                ..Default::default()
            })
            .show(ui, |ui| rows(ui, events));
    }
    refresh
}

fn rows(ui: &mut Ui, events: &[TaskEvent]) {
    ui.spacing_mut().item_spacing.y = 3.;
    ui.spacing_mut().interact_size.y = 18.;
    let mut previous = None;
    for event in events {
        let (origin, color) = match event.origin {
            EventOrigin::Manual => ("手动", BLUE),
            EventOrigin::Sync => ("官网同步", GREEN),
            EventOrigin::Batch => ("批量", AMBER),
            EventOrigin::Undo => ("撤销", MUTED),
        };
        let at = event.at.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S");
        let dot = ui
            .horizontal_wrapped(|ui| {
                let label = ui.label(RichText::new(origin).size(13.).strong().color(color));
                caption(ui, &at.to_string());
                label.rect.left_center() - egui::vec2(10., 0.)
            })
            .inner;
        if let Some(start) = previous {
            ui.painter()
                .line_segment([start, dot], egui::Stroke::new(1., LINE));
        }
        ui.painter().circle_filled(dot, 3.5, color);
        previous = Some(dot + egui::vec2(0., 3.5));
        ui.add(egui::Label::new(event.summary.as_str()).wrap());
        ui.add_space(5.);
    }
}
