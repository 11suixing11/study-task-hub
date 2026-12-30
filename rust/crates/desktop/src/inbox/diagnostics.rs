use super::*;
use std::collections::BTreeMap;

// Only exact matches can select a label. Never carry input text into the preview.
fn reason(issue: &str) -> &'static str {
    match issue {
        pta::LOGIN => "登录",
        pta::NETWORK => "网络",
        pta::DENIED => "权限",
        pta::LIMIT => "限流",
        pta::CANCEL => "取消",
        study_task_store::REVIEW => "状态或时间",
        "已选课程与当前账号目录不符" | "账号或题目集归属变化" | "选课已变更，请刷新后重试" => {
            "选课或归属"
        }
        "未识别的数据结构" | "分页重复或数据冲突" => "数据结构",
        "达到请求上限" | "达到分页上限" => "读取上限",
        "平台返回错误" => "平台",
        _ => "其他",
    }
}

fn stage(value: Option<&str>) -> &'static str {
    match value {
        Some("登录检查" | "账号复核") => "身份校验",
        Some("课程目录") => "目录",
        Some("选课检查") => "选课",
        Some("题目集读取") => "任务读取",
        Some("读取窗口") => "窗口",
        _ => "其他",
    }
}

pub(super) fn report(inbox: &SyncInbox, demo: bool, busy: bool) -> String {
    let mode = if demo { "演示" } else { "普通" };
    let state = if busy { "忙碌" } else { "空闲" };
    let auto = if inbox.selection.automatic {
        "开启"
    } else {
        "关闭"
    };
    let total = inbox.selection.keys.len();
    let mut streaks = 0;
    let mut complete = 0;
    let mut review = 0;
    let mut failed = 0;
    let mut missing = 0;
    let mut reasons = BTreeMap::<&'static str, usize>::new();
    for key in &inbox.selection.keys {
        // Health can survive a full run that returned no course rows.
        if inbox
            .health
            .get(key)
            .is_some_and(|health| health.consecutive_failures > 0)
        {
            streaks += 1;
        }
        let Some(course) = inbox.courses.get(key) else {
            missing += 1;
            continue;
        };
        match course.status {
            CourseStatus::Complete => {
                complete += 1;
                continue;
            }
            CourseStatus::Review => review += 1,
            CourseStatus::Failed => failed += 1,
        }
        let category = reason(course.issue.as_deref().unwrap_or_default());
        *reasons.entry(category).or_default() += 1;
    }
    let mut lines = vec![
        format!("PTA 同步诊断 · 应用版本 {}", env!("CARGO_PKG_VERSION")),
        format!("{mode}模式 · 当前{state} · 自动同步{auto}"),
        format!("\n已选 {total} 门 · 连续失败 {streaks} 门"),
        format!("覆盖  完整 {complete} · 待核对 {review} · 失败 {failed} · 无结果 {missing}"),
    ];
    if !reasons.is_empty() {
        let counts = reasons
            .into_iter()
            .map(|(label, count)| format!("{label} {count}"))
            .collect::<Vec<_>>()
            .join(" · ");
        lines.push(format!("待核对与失败分类  {counts}"));
    }

    // A failed retry can leave previous coverage intact. Use the run's own
    // counters and issue for its outcome, independently of the merged rows.
    if let Some(run) = &inbox.latest {
        let operation = if run.retry { "重试" } else { "全量同步" };
        let outcome = match run.issue.as_deref() {
            Some(issue) if run.read == 0 => {
                let stage = stage(run.failed_stage.as_deref());
                format!("全局失败\n失败阶段 {stage} · 原因 {}", reason(issue))
            }
            Some(issue) => format!("有异常（{}）", reason(issue)),
            None if run.read == 0 => "无结果".into(),
            None => "完成".into(),
        };
        lines.push(format!("\n上次{operation} · {outcome}"));
        lines.push(format!(
            "本次目标 {} 门 · 读取 {} 门 · 请求 {} 次 · 保存 {} 项",
            run.targeted, run.read, run.requests, run.saved
        ));
    } else {
        lines.push("\n尚未同步".into());
    }
    lines.join("\n")
}

#[derive(Clone, Default)]
struct Preview {
    text: String,
    copied: bool,
}

pub(super) fn show(ui: &mut Ui, inbox: &SyncInbox, demo: bool, busy: bool) {
    let id = egui::Id::unique("inbox_sync_diagnostics");
    let mut preview = if ui.button(RichText::new("同步诊断").color(BLUE)).clicked() {
        // Freeze only the safe text so a background sync cannot change what
        // gets copied after the user has reviewed it.
        Preview {
            text: report(inbox, demo, busy),
            copied: false,
        }
    } else if let Some(preview) = ui.ctx().data_mut(|data| data.remove_temp::<Preview>(id)) {
        preview
    } else {
        return;
    };
    let response = egui::Modal::new(id).show(ui.ctx(), |ui| {
        ui.set_width(460.);
        ui.heading("同步诊断");
        ui.label("仅含打开时的版本、模式、同步状态、统计和原因分类。");
        caption(
            ui,
            "不含账号、课程名或任务内容。点击复制后仅写入剪贴板，不会自动发送。",
        );
        Frame::NONE
            .fill(PAPER)
            .corner_radius(10)
            .inner_margin(12)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(270.)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let text = egui::Label::new(preview.text.as_str());
                        ui.add(text.wrap().selectable(false));
                    });
            });
        ui.horizontal(|ui| {
            if ui.add(primary("复制诊断")).clicked() {
                ui.ctx().copy_text(preview.text.clone());
                preview.copied = true;
            }
            let close = ui.button("关闭").clicked();
            if preview.copied {
                ui.colored_label(GREEN, "已请求复制");
            }
            close
        })
        .inner
    });
    if response.should_close() || response.inner {
        ui.ctx().request_repaint();
    } else {
        ui.ctx().data_mut(|data| data.insert_temp(id, preview));
    }
}
