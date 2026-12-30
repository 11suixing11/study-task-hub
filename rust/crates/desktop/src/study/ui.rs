use super::{ai, bank::Bank, gaps::Gap};
use crate::{BLUE, GREEN, LINE, MUTED, PALE, PAPER, RED};
use eframe::egui::{
    self, Button, Color32, Frame, Label, RichText, ScrollArea, Stroke, TextEdit, Ui,
};

const RATES: [f64; 6] = [0.5, 1.0, 1.25, 1.5, 1.75, 2.0];

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    Open,
    Demo,
    Close,
    Scan,
    Fill,
    Supplement,
    Submit,
    Play,
    Pause,
    Save,
    Forget,
    SaveModel,
    ForgetModel,
    TestModel,
    CancelModel,
}

#[derive(Default)]
pub(super) struct Controls {
    pub bank: String,
    pub query: String,
    pub rate: f64,
    pub next: bool,
    pub auto_fill: bool,
    pub gaps: Vec<Gap>,
    pub typed: Vec<String>,
    pub model: ai::Config,
    pub ai_enabled: bool,
    model_open: bool,
    confirm: Option<(egui::Id, u64)>,
    cache: Option<Draft>,
}

struct Draft {
    text: String,
    parsed: Result<Bank, &'static str>,
}

#[derive(Clone, Copy)]
pub(super) struct Info<'a> {
    pub title: &'a str,
    pub platform: &'a str,
    pub linked: bool,
    pub running: bool,
    pub demo: bool,
    pub busy: bool,
    pub model_busy: bool,
    pub model_allowed: bool,
    pub status: &'a str,
    pub media: &'a str,
    pub review: &'a [String],
    pub saved: bool,
    pub can_submit: bool,
    pub submitted: bool,
}

fn card(ui: &mut Ui, fill: Color32, body: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1., LINE))
        .corner_radius(14)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
}

fn rows(ui: &mut Ui, id: &str, items: &[String]) {
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(92.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for item in items {
                ui.add(Label::new(item.as_str()).wrap());
            }
        });
}

fn command(ui: &mut Ui, enabled: bool, label: &str, kind: Action, action: &mut Option<Action>) {
    let button = match kind {
        Action::Open | Action::Scan | Action::Supplement | Action::Play | Action::Save => {
            Button::new(RichText::new(label).color(Color32::WHITE)).fill(BLUE)
        }
        Action::Submit => Button::new(RichText::new(label).color(RED)),
        _ => Button::new(label),
    };
    if ui.add_enabled(enabled, button).clicked() && action.is_none() {
        *action = Some(kind);
    }
}

fn gap_input(ui: &mut Ui, gap: &Gap, answer: &mut String) {
    let question = &gap.question;
    let stem = question["stem"].as_str().unwrap_or_default();
    let kind = question["kind"].as_str().unwrap_or_default();
    let tag = match kind {
        "single" => "单选".to_owned(),
        "multi" => "多选，至少两项".to_owned(),
        "text" => "填空".to_owned(),
        "blanks" => {
            let count = question["slots"].as_array().map_or(0, Vec::len);
            format!("共 {count} 空，按顺序用 | 分隔")
        }
        _ => "未知题型".to_owned(),
    };
    ui.add(Label::new(format!("{}. {stem}（{tag}）", gap.number)).wrap());
    match kind {
        "single" | "multi" => {
            let Some(options) = question["options"].as_array() else {
                return;
            };
            // 选中状态只从本题的输入行读取，多选按原选项顺序写回。
            let mut selected = Vec::new();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for option in options {
                    let Some(label) = option.as_str().map(str::trim) else {
                        continue;
                    };
                    if label.is_empty() || label.contains('|') {
                        ui.add_enabled(false, Button::new(label))
                            .on_disabled_hover_text("此选项无法写入题库，请在原页面作答。");
                        continue;
                    }
                    if kind == "multi" {
                        let mut checked = answer.split('|').any(|s| s.trim() == label);
                        changed |= ui.checkbox(&mut checked, label).changed();
                        if checked {
                            selected.push(label);
                        }
                    } else {
                        let checked = answer.trim() == label;
                        if ui.radio(checked, label).clicked() {
                            answer.clear();
                            if !checked {
                                answer.push_str(label);
                            }
                        }
                    }
                }
            });
            if changed {
                *answer = selected.join(" | ");
            }
        }
        "text" | "blanks" => {
            let hint = if kind == "blanks" {
                "只填答案，无需 [填空] 前缀"
            } else {
                "输入答案"
            };
            ui.add(
                TextEdit::singleline(answer)
                    .id_salt(("study_answer", stem, kind))
                    .desired_width(f32::INFINITY)
                    .hint_text(hint),
            );
        }
        _ => {}
    }
}

// 只检查输入是否填完，冲突和实际匹配由 extend_draft 在点击后统一核对。
fn answer_complete(gap: &Gap, answer: &str) -> bool {
    if answer.contains(['\t', '\r', '\n']) || answer.contains("=>") {
        return false;
    }
    let parts = answer.split('|').map(str::trim);
    if parts.clone().any(str::is_empty) {
        return false;
    }
    let n = parts.count();
    match gap.question["kind"].as_str() {
        Some("single" | "text") => n == 1,
        Some("multi") => n >= 2,
        Some("blanks") => {
            !answer.trim_start().starts_with("[填空]")
                && (2..=12).contains(&n)
                && gap.question["slots"]
                    .as_array()
                    .is_some_and(|slots| slots.len() == n)
        }
        _ => false,
    }
}

impl Controls {
    // 大题库只在草稿变化时重新解析。外部载入和编辑都会撤销待确认的提交。
    fn draft(&mut self) -> &Result<Bank, &'static str> {
        if self.cache.as_ref().is_some_and(|d| d.text != self.bank) {
            self.confirm = None;
            self.cache = None;
        }
        let draft = self.cache.get_or_insert_with(|| Draft {
            text: self.bank.clone(),
            parsed: Bank::parse(&self.bank),
        });
        &draft.parsed
    }

    pub(super) fn draw(&mut self, ui: &mut egui::Ui, info: Info<'_>) -> Option<Action> {
        let screen = ui.ctx().content_rect();
        let width = (screen.width() - 32.).clamp(0., 548.);
        ui.set_width(ui.available_width().min(width));
        let top = ui.cursor().top();
        ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
        ui.spacing_mut().button_padding = egui::vec2(9., 4.);
        ui.spacing_mut().interact_size.y = 28.;
        if !RATES.contains(&self.rate) {
            self.rate = 1.;
        }
        let mut action = None;
        card(ui, PALE, |ui| {
            let title = format!("{}  ·  {}", info.platform, info.title);
            ui.add(Label::new(RichText::new(title).strong().size(17.).color(BLUE)).truncate())
                .on_hover_text(info.title);
            let can_open = !info.running && !info.busy;
            ui.horizontal_wrapped(|ui| {
                let official = can_open && info.linked && (!self.auto_fill || self.draft().is_ok());
                command(ui, official, "打开官网", Action::Open, &mut action);
                command(ui, can_open, "离线试用", Action::Demo, &mut action);
                command(
                    ui,
                    info.running || (info.busy && !info.model_busy),
                    "关闭窗口",
                    Action::Close,
                    &mut action,
                );
                if info.busy {
                    ui.spinner();
                    if info.model_busy {
                        command(ui, true, "取消请求", Action::CancelModel, &mut action);
                    }
                } else if info.demo {
                    ui.colored_label(BLUE, "离线示例页");
                } else if info.running {
                    ui.colored_label(GREEN, "官网窗口已打开");
                } else if !info.linked {
                    ui.colored_label(MUTED, "此任务暂无链接");
                }
            });
            if !info.running {
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(
                        can_open,
                        egui::Checkbox::new(&mut self.auto_fill, "打开即作答"),
                    );
                    ui.colored_label(MUTED, "仅本次打开，匹配后作答，不会提交。");
                });
            }
            if !info.demo {
                ui.label(
                    RichText::new("学习窗口单独保留登录，请在官网退出账号")
                        .size(13.)
                        .color(MUTED),
                );
            }
            if !info.status.is_empty() {
                ui.add(Label::new(info.status).truncate())
                    .on_hover_text(info.status);
            }
        });

        let ready = info.running && !info.busy;
        let header = ui.cursor().top() - top;
        let height = (screen.height() - header - 90.).clamp(96., 610.);
        ScrollArea::vertical()
            .id_salt("study_body")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                card(ui, Color32::WHITE, |ui| {
                    self.practice(ui, &info, ready, &mut action);
                });
                if !info.demo {
                    card(ui, PALE, |ui| self.model_settings(ui, &info, &mut action));
                }
                card(ui, PAPER, |ui| {
                    self.playback(ui, &info, ready, &mut action);
                });
                if info.demo {
                    ui.colored_label(BLUE, "离线试用使用内置示例题库，不读取或修改你的草稿。");
                } else {
                    card(ui, Color32::WHITE, |ui| {
                        self.library(ui, &info, &mut action);
                    });
                }
            });
        if action.is_some() {
            self.confirm = None;
        }
        if matches!(action, Some(Action::Forget | Action::Close)) {
            self.cache = None;
        }
        action
    }

    fn practice(&mut self, ui: &mut Ui, info: &Info<'_>, ready: bool, action: &mut Option<Action>) {
        let valid = info.demo || self.draft().is_ok();
        let can_answer = ready && valid && !info.submitted;
        let can_submit =
            can_answer && info.can_submit && self.gaps.is_empty() && !info.review.is_empty();
        // 只在同一窗口连续展示同一任务和预览时保留确认框。
        let preview = ui.layer_id().id.with((
            ui.scope_id(),
            info.platform,
            info.title,
            info.linked,
            info.demo,
            info.status,
            info.review,
        ));
        let frame = ui.ctx().cumulative_frame_nr();
        if let Some((last, seen)) = self.confirm {
            self.confirm = (can_submit && last == preview && frame.wrapping_sub(seen) <= 1)
                .then_some((preview, frame));
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("页面练习");
            command(ui, can_answer, "读题与匹配", Action::Scan, action);
            command(ui, can_answer, "自动作答", Action::Fill, action);
            let submit = Button::new("自动作答并提交…");
            if ui.add_enabled(can_submit, submit).clicked() {
                self.confirm = Some((preview, frame));
            }
        });
        if !info.review.is_empty() {
            rows(ui, "study_review", info.review);
        }
        if self.confirm.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.confirm = None;
        }
        if info.submitted {
            ui.colored_label(MUTED, "已请求提交，请在页面核对回执。");
        } else if !valid {
            ui.colored_label(RED, "请先修正下方题库格式。");
        } else if !info.busy && !info.review.is_empty() && !can_submit {
            ui.colored_label(MUTED, "页面或匹配结果不完整，已停用提交。请核对剩余题目。");
        } else if self.confirm.is_some() {
            ui.horizontal_wrapped(|ui| {
                if ui.button("取消").clicked() {
                    self.confirm = None;
                    return;
                }
                let target = if info.demo {
                    "离线示例页"
                } else {
                    "官网"
                };
                ui.colored_label(RED, format!("仅本次，自动作答并提交到{target}？"));
                command(ui, can_submit, "确认本次提交", Action::Submit, action);
            });
        } else {
            ui.colored_label(
                MUTED,
                "请先读题并核对匹配结果。仅在全部匹配时提交，每次单独确认。",
            );
        }
        if !info.demo && !self.gaps.is_empty() {
            self.supplement(ui, can_answer && !info.review.is_empty(), action);
        }
    }

    fn supplement(&mut self, ui: &mut Ui, enabled: bool, action: &mut Option<Action>) {
        egui::CollapsingHeader::new(format!("补充缺题（{} 题）", self.gaps.len()))
            .id_salt("study_supplement")
            .default_open(true)
            .show(ui, |ui| {
                if self.typed.len() != self.gaps.len() {
                    ui.colored_label(RED, "缺题列表已变化，请重新读题。");
                    return;
                }
                let mut filled = false;
                let mut incomplete = None;
                let height = (ui.ctx().content_rect().height() * 0.25).clamp(100., 220.);
                ScrollArea::vertical()
                    .id_salt("study_gaps")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if !enabled {
                            ui.disable();
                        }
                        let rows = self.gaps.iter().zip(&mut self.typed);
                        for (i, (gap, answer)) in rows.enumerate() {
                            if i > 0 {
                                ui.separator();
                            }
                            ui.push_id(gap.number, |ui| gap_input(ui, gap, answer));
                            if !answer.trim().is_empty() {
                                filled = true;
                                if !answer_complete(gap, answer) {
                                    incomplete.get_or_insert(gap.number);
                                }
                            }
                        }
                    });
                let valid = incomplete.is_none();
                ui.horizontal_wrapped(|ui| {
                    command(
                        ui,
                        enabled && filled && valid,
                        "补入草稿并作答",
                        Action::Supplement,
                        action,
                    );
                    if let Some(number) = incomplete {
                        ui.colored_label(RED, format!("请核对第 {number} 题，或清空该题以跳过。"));
                    } else {
                        ui.colored_label(MUTED, "跳过空题，不会提交。保存请另点“保存到本机”。");
                    }
                });
            });
    }

    fn model_settings(&mut self, ui: &mut Ui, info: &Info<'_>, action: &mut Option<Action>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("AI 补题");
            if self.ai_enabled {
                ui.colored_label(GREEN, "已启用 · 仅本次学习");
            } else {
                ui.colored_label(MUTED, "已关闭 · 题库优先");
            }
            if ui
                .button(if self.model_open {
                    "收起设置"
                } else {
                    "配置模型"
                })
                .clicked()
            {
                self.model_open = !self.model_open;
                self.confirm = None;
            }
        });
        if !self.model_open {
            if self.ai_enabled
                && let Ok(target) = self.model.destination()
            {
                ui.add(
                    Label::new(format!(
                        "{} · {target} · 提交前请核对 [AI] 标记的答案",
                        self.model.model
                    ))
                    .wrap(),
                );
            }
            return;
        }
        if !info.model_allowed {
            ui.colored_label(MUTED, "演示模式或题库读取失败时不会调用模型。");
        }
        if info.busy || !info.model_allowed {
            ui.disable();
        }
        let config = &mut self.model;
        let previous = config.protocol;
        ui.horizontal_wrapped(|ui| {
            ui.label("接口协议");
            egui::ComboBox::from_id_salt("study_model_protocol")
                .selected_text(config.protocol.label())
                .width(264.)
                .height(320.)
                .show_ui(ui, |ui| {
                    for protocol in ai::Protocol::ALL {
                        ui.selectable_value(&mut config.protocol, protocol, protocol.label());
                    }
                });
        });
        if previous != config.protocol {
            config.base = config.protocol.base().into();
            config.model.clear();
            config.key.clear();
            self.ai_enabled = false;
        }
        if config.protocol == ai::Protocol::Chat {
            ui.colored_label(
                MUTED,
                "兼容服务请按提供方填写基础地址，如需 /v1 请保留该路径。",
            );
        }
        let field = |ui: &mut Ui, name: &str, text: &mut String, hint: &str, secret| {
            ui.horizontal(|ui| {
                ui.label(name);
                ui.add(
                    TextEdit::singleline(text)
                        .id_salt(("model", name))
                        .password(secret)
                        .desired_width(ui.available_width())
                        .hint_text(hint),
                )
                .changed()
            })
            .inner
        };
        if field(
            ui,
            "接口地址",
            &mut config.base,
            "服务根地址、版本路径或完整接口地址",
            false,
        ) {
            config.key.clear();
            self.ai_enabled = false;
        }
        if field(
            ui,
            "模型名称",
            &mut config.model,
            "模型 ID 或 Azure 部署名",
            false,
        ) {
            self.ai_enabled = false;
        }
        if field(
            ui,
            "访问密钥",
            &mut config.key,
            "API Key · 无鉴权的本机服务可留空",
            true,
        ) {
            self.ai_enabled = false;
        }
        let destination = config.destination();
        match &destination {
            Ok(target) => {
                ui.add(
                    Label::new(format!(
                        "{target} · 仅发送缺题的题号、题干、题型、选项或空数。"
                    ))
                    .wrap(),
                );
            }
            Err(message) => {
                ui.colored_label(MUTED, *message);
            }
        }
        if ui
            .add_enabled(
                destination.is_ok(),
                egui::Checkbox::new(
                    &mut self.ai_enabled,
                    "允许本次自动作答时发送缺题并填写 AI 答案",
                ),
            )
            .changed()
        {
            self.confirm = None;
        }
        ui.horizontal_wrapped(|ui| {
            command(
                ui,
                destination.is_ok(),
                "测试连接",
                Action::TestModel,
                action,
            );
            command(
                ui,
                destination.is_ok(),
                "加密保存配置",
                Action::SaveModel,
                action,
            );
            command(ui, true, "清除配置", Action::ForgetModel, action);
        });
        ui.colored_label(
            MUTED,
            "测试只发固定样题，可能计费。AI 答案不入库，提交前请复核。",
        );
    }

    fn playback(&mut self, ui: &mut Ui, info: &Info<'_>, ready: bool, action: &mut Option<Action>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("课程媒体");
            command(ui, ready, "播放或更新倍速", Action::Play, action);
            command(ui, ready, "暂停", Action::Pause, action);
            ui.add_enabled(
                !info.busy,
                egui::Checkbox::new(&mut self.next, "连播下一节"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "播放速度");
            if info.busy {
                ui.disable();
            }
            for rate in RATES {
                ui.selectable_value(&mut self.rate, rate, format!("{rate}×"));
            }
        });
        if !info.media.is_empty() {
            ui.add(Label::new(RichText::new(info.media).color(BLUE)).truncate())
                .on_hover_text(info.media);
        }
    }

    fn library(&mut self, ui: &mut Ui, info: &Info<'_>, action: &mut Option<Action>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("本机题库");
            ui.colored_label(MUTED, "每行  题干 => 答案　多选用竖线 | 分隔");
        });
        ui.colored_label(MUTED, "多空按顺序写  题干 => [填空] 第一项 | 第二项");
        ScrollArea::vertical()
            .id_salt("study_draft")
            .max_height(90.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let edit = TextEdit::multiline(&mut self.bank)
                    .id_salt("study_bank")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("粘贴题库 · 哪些是偶数？ => 2 | 4");
                if ui.add_enabled(!info.busy, edit).changed() {
                    self.confirm = None;
                    if matches!(
                        action,
                        Some(Action::Submit | Action::Fill | Action::Supplement)
                    ) || (self.auto_fill && matches!(action, Some(Action::Open)))
                    {
                        *action = None;
                    }
                }
            });
        let count = self.draft().as_ref().map(Bank::len);
        ui.horizontal_wrapped(|ui| {
            let save = !info.busy && matches!(count, Ok(1..));
            command(ui, save, "保存到本机", Action::Save, action);
            command(ui, info.saved && !info.busy, "忘记", Action::Forget, action);
            match count {
                Ok(n) => ui.colored_label(MUTED, format!("草稿 {n} 条")),
                Err(error) => ui.colored_label(RED, *error),
            };
        });
        ui.add(
            TextEdit::singleline(&mut self.query)
                .id_salt("study_query")
                .desired_width(f32::INFINITY)
                .hint_text("即时搜题 · 输入题干或答案"),
        );
        let query = self.query.trim().to_owned();
        if !query.is_empty()
            && let Ok(bank) = self.draft()
        {
            let hits = bank.search(&query);
            if hits.is_empty() {
                ui.colored_label(MUTED, "草稿中未找到相关题目");
            } else {
                rows(ui, "study_hits", &hits);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Pos2, RawInput, Rect, vec2};
    use serde_json::json;
    use std::collections::HashMap;

    struct Page<'a> {
        ctx: egui::Context,
        window: u32,
        size: egui::Vec2,
        width: f32,
        controls: Controls,
        info: Info<'a>,
        labels: HashMap<String, Pos2>,
    }

    impl<'a> Page<'a> {
        fn new(review: &'a [String]) -> Self {
            Self {
                ctx: egui::Context::default(),
                window: 1,
                size: vec2(600., 840.),
                width: 0.,
                controls: Controls::default(),
                info: Info {
                    title: "示例练习",
                    platform: "本地测试",
                    linked: true,
                    running: true,
                    demo: false,
                    busy: false,
                    model_busy: false,
                    model_allowed: true,
                    status: "等待操作",
                    media: "已暂停",
                    review,
                    saved: false,
                    can_submit: true,
                    submitted: false,
                },
                labels: HashMap::new(),
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<Action> {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            };
            let mut action = None;
            let mut output = self.ctx.run_ui(input, |ui| {
                let response = ui.push_id(self.window, |ui| self.controls.draw(ui, self.info));
                self.width = response.response.rect.width();
                if let Some(clicked) = response.inner {
                    action = Some(clicked);
                }
            });
            output.textures_delta.clear();
            self.labels = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                    }
                    _ => None,
                })
                .collect();
            action
        }

        fn click(&mut self, label: &str) -> Option<Action> {
            assert_eq!(self.frame(vec![]), None);
            assert_eq!(self.frame(vec![]), None);
            let pos = self.labels[label];
            let button = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            assert_eq!(self.frame(vec![Event::PointerMoved(pos)]), None);
            assert_eq!(self.frame(vec![button(true)]), None);
            self.frame(vec![button(false)])
        }

        fn gaps(&mut self, questions: &[(usize, serde_json::Value)]) {
            self.info.can_submit = false;
            self.controls.gaps = questions
                .iter()
                .map(|(number, question)| Gap {
                    number: *number,
                    question: question.clone(),
                })
                .collect();
            self.controls.typed = vec![String::new(); questions.len()];
        }
    }

    #[test]
    fn auto_fill_is_opt_in_for_each_launch_and_never_requests_submission() {
        for launch in [Action::Open, Action::Demo] {
            let mut page = Page::new(&[]);
            page.info.running = false;
            assert!(!page.controls.auto_fill);
            page.info.busy = true;
            assert_eq!(page.click("打开即作答"), None);
            assert!(!page.controls.auto_fill);
            page.info.busy = false;
            assert_eq!(page.click("打开即作答"), None);
            assert!(page.controls.auto_fill);
            assert!(
                page.labels
                    .contains_key("仅本次打开，匹配后作答，不会提交。")
            );
            let button = if launch == Action::Demo {
                page.controls.bank = "格式错误".into();
                assert_eq!(page.click("打开官网"), None);
                "离线试用"
            } else {
                "打开官网"
            };
            assert_eq!(page.click(button), Some(launch));
            // 留给 Assistant 消费，界面本身不派发第二个操作。
            assert!(page.controls.auto_fill);
            assert!(page.controls.confirm.is_none());
        }
    }

    #[test]
    fn choice_clicks_replace_or_undo_and_keep_original_option_text_and_order() {
        let review = ["未匹配".into()];
        let mut page = Page::new(&review);
        page.gaps(&[
            (
                3,
                json!({"stem":"合成单选","kind":"single","options":["A. 风筝","B. 木马"]}),
            ),
            (
                8,
                json!({"stem":"合成多选","kind":"multi","options":["蓝莓","梨子","橙子"]}),
            ),
        ]);
        let apply = "补入草稿并作答";
        assert_eq!(page.click(apply), None);
        assert!(page.labels.contains_key("3. 合成单选（单选）"));
        assert!(page.labels.contains_key("8. 合成多选（多选，至少两项）"));
        assert!(page.width <= 549.);
        assert_eq!(page.click("A. 风筝"), None);
        assert_eq!(page.click("B. 木马"), None);
        assert_eq!(page.controls.typed[0], "B. 木马");
        assert_eq!(page.click("橙子"), None);
        assert_eq!(page.click(apply), None);
        assert_eq!(page.click("蓝莓"), None);
        assert_eq!(page.controls.typed[1], "蓝莓 | 橙子");
        assert_eq!(page.click("橙子"), None);
        assert_eq!(page.controls.typed[1], "蓝莓");
        assert_eq!(page.click("蓝莓"), None);
        assert!(page.controls.typed[1].is_empty());
        assert_eq!(page.click(apply), Some(Action::Supplement));
        assert!(page.controls.bank.is_empty());
        assert!(page.controls.confirm.is_none());
    }

    #[test]
    fn narrow_window_accepts_text_and_ordered_repeated_blanks_without_a_prefix() {
        let review = ["未匹配".into()];
        let mut page = Page::new(&review);
        page.size = vec2(360., 640.);
        page.gaps(&[
            (2, json!({"stem":"示例文本","kind":"text","options":[]})),
            (
                6,
                json!({"stem":"示例多空","kind":"blanks","options":[],
                       "slots":["第1空","第2空","第3空"]}),
            ),
        ]);
        assert_eq!(page.click("输入答案"), None);
        assert_eq!(page.frame(vec![Event::Text("文字".into())]), None);
        assert!(
            page.labels
                .contains_key("6. 示例多空（共 3 空，按顺序用 | 分隔）")
        );
        assert_eq!(page.click("只填答案，无需 [填空] 前缀"), None);
        assert_eq!(page.frame(vec![Event::Paste("甲 | 乙 | 甲".into())]), None);
        assert_eq!(page.controls.typed[0], "文字");
        assert_eq!(page.controls.typed[1], "甲 | 乙 | 甲");
        assert_eq!(page.click("补入草稿并作答"), Some(Action::Supplement));
        assert!(page.width <= page.size.x);
        for partial in [
            "甲 | 乙",
            "甲 | | 甲",
            "甲 | 乙 | 甲 | 丙",
            "[填空] 甲 | 乙 | 甲",
        ] {
            page.controls.typed[1] = partial.into();
            assert_eq!(page.click("补入草稿并作答"), None);
            assert!(
                page.labels
                    .contains_key("请核对第 6 题，或清空该题以跳过。")
            );
        }
    }

    #[test]
    fn gaps_revoke_confirmation_and_supplement_requires_a_live_editable_preview() {
        let review = ["预览".into()];
        let mut page = Page::new(&review);
        assert_eq!(page.click("自动作答并提交…"), None);
        assert!(page.controls.confirm.is_some());
        page.gaps(&[(
            4,
            json!({"stem":"示例","kind":"single","options":["甲","乙"]}),
        )]);
        page.info.can_submit = true;
        assert_eq!(page.click("自动作答并提交…"), None);
        assert!(page.controls.confirm.is_none());
        page.info.can_submit = false;
        assert_eq!(page.click("甲"), None);
        let apply = "补入草稿并作答";
        assert_eq!(page.click(apply), Some(Action::Supplement));
        page.info.busy = true;
        assert_eq!(page.click("乙"), None);
        assert_eq!(page.controls.typed[0], "甲");
        assert_eq!(page.click(apply), None);
        page.info.busy = false;
        page.info.running = false;
        assert_eq!(page.click(apply), None);
        page.info.running = true;
        page.info.submitted = true;
        assert_eq!(page.click(apply), None);
        page.info.submitted = false;
        page.info.review = &[];
        assert_eq!(page.click(apply), None);
        page.info.review = &review;
        page.controls.bank = "格式错误".into();
        assert_eq!(page.click(apply), None);
        page.info.demo = true;
        assert_eq!(page.frame(vec![]), None);
        assert!(!page.labels.contains_key(apply));
        assert_eq!(page.controls.bank, "格式错误");
    }

    #[test]
    fn launch_and_playback_require_explicit_clicks_and_close_stays_available() {
        let mut page = Page::new(&[]);
        page.info.linked = false;
        page.info.running = false;
        assert_eq!(page.click("打开官网"), None);
        assert!(
            page.labels
                .contains_key("学习窗口单独保留登录，请在官网退出账号")
        );
        assert_eq!(page.click("关闭窗口"), None);
        assert_eq!(page.click("播放或更新倍速"), None);
        assert_eq!(page.click("离线试用"), Some(Action::Demo));
        page.info.linked = true;
        assert_eq!(page.click("打开官网"), Some(Action::Open));
        page.info.busy = true;
        assert_eq!(page.click("打开官网"), None);
        assert_eq!(page.click("离线试用"), None);
        assert_eq!(page.click("关闭窗口"), Some(Action::Close));
        page.info.busy = false;
        page.info.running = true;
        assert_eq!(page.click("打开官网"), None);
        assert_eq!(page.click("离线试用"), None);
        assert_eq!(page.controls.rate, 1.);
        for rate in RATES {
            assert_eq!(page.click(&format!("{rate}×")), None);
            assert_eq!(page.controls.rate, rate);
        }
        assert_eq!(page.click("连播下一节"), None);
        assert!(page.controls.next);
        assert_eq!(page.click("播放或更新倍速"), Some(Action::Play));
        assert_eq!(page.click("暂停"), Some(Action::Pause));
        assert!(page.labels.contains_key("已暂停"));
        page.info.busy = true;
        assert_eq!(page.click("读题与匹配"), None);
        assert_eq!(page.click("暂停"), None);
        assert_eq!(page.click("关闭窗口"), Some(Action::Close));
    }

    #[test]
    fn confirmation_is_opt_in_and_escape_or_status_changes_cancel_it() {
        let review = ["示例预览".into()];
        let mut page = Page::new(&review);
        let key = |key, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let enter = egui::Key::Enter;
        let escape = egui::Key::Escape;
        let confirm = "确认本次提交";
        assert_eq!(page.frame(vec![]), None);
        assert_eq!(page.frame(vec![key(enter, true), key(enter, false)]), None);
        assert!(page.controls.confirm.is_none());
        assert!(!page.labels.contains_key(confirm));

        assert_eq!(page.click("自动作答并提交…"), None);
        assert_eq!(page.frame(vec![key(enter, true), key(enter, false)]), None);
        assert!(page.labels.contains_key(confirm));
        assert_eq!(
            page.frame(vec![key(escape, true), key(escape, false)]),
            None
        );
        assert!(page.controls.confirm.is_none());
        assert!(!page.labels.contains_key(confirm));

        assert_eq!(page.click("自动作答并提交…"), None);
        page.info.status = "页面已变化";
        assert_eq!(page.frame(vec![]), None);
        assert!(!page.labels.contains_key(confirm));
    }

    #[test]
    fn partial_preview_allows_filling_but_disables_confirmation() {
        let review = ["示例一".into(), "未匹配".into()];
        let mut page = Page::new(&review);
        page.info.can_submit = false;
        assert_eq!(page.click("自动作答"), Some(Action::Fill));
        assert_eq!(page.click("自动作答并提交…"), None);
        assert!(page.controls.confirm.is_none());
        assert!(!page.labels.contains_key("确认本次提交"));
    }

    #[test]
    fn submit_is_bound_to_one_preview_and_never_repeats() {
        let first = ["示例一".into()];
        let second = ["示例二".into()];
        let mut page = Page::new(&[]);
        let start = "自动作答并提交…";
        let confirm = "确认本次提交";
        assert_eq!(page.click(start), None);
        assert!(!page.labels.contains_key(confirm));
        page.info.review = &first;
        assert_eq!(page.click("读题与匹配"), Some(Action::Scan));
        assert_eq!(page.click("自动作答"), Some(Action::Fill));
        assert_eq!(page.click(start), None);
        assert!(page.labels.contains_key("示例一"));
        assert_eq!(page.click("取消"), None);
        assert!(page.controls.confirm.is_none());
        assert_eq!(page.click(start), None);
        page.info.review = &second;
        assert_eq!(page.frame(vec![]), None);
        assert!(!page.labels.contains_key(confirm));
        for (running, busy, submitted) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            assert_eq!(page.click(start), None);
            assert!(page.controls.confirm.is_some());
            page.info.running = running;
            page.info.busy = busy;
            page.info.submitted = submitted;
            assert_eq!(page.click("读题与匹配"), None);
            assert_eq!(page.click("自动作答"), None);
            assert_eq!(page.click(start), None);
            assert!(page.controls.confirm.is_none());
            page.info.running = true;
            page.info.busy = false;
            page.info.submitted = false;
        }
        assert_eq!(page.click(start), None);
        assert_eq!(page.click(confirm), Some(Action::Submit));
        assert_eq!(page.frame(vec![]), None);
        assert!(!page.labels.contains_key(confirm));
        assert_eq!(page.click(start), None);
        page.controls.bank = "示例二 => 甲".into();
        assert_eq!(page.frame(vec![]), None);
        assert!(!page.labels.contains_key(confirm));
    }

    #[test]
    fn confirmation_does_not_follow_another_task_or_reopened_window() {
        let review = ["相同预览".into()];
        let mut page = Page::new(&review);
        for change in 0..5 {
            assert_eq!(page.click("自动作答并提交…"), None);
            assert!(page.controls.confirm.is_some());
            match change {
                0 => page.info.title = "另一练习",
                1 => page.info.platform = "另一平台",
                2 => page.info.demo = true,
                3 => page.window += 1,
                _ => {
                    let mut output = page.ctx.run_ui(RawInput::default(), |_| {});
                    output.textures_delta.clear();
                }
            }
            assert_eq!(page.frame(vec![]), None);
            assert!(!page.labels.contains_key("确认本次提交"));
        }
    }

    #[test]
    fn model_controls_mask_keys_and_require_fresh_consent_after_edits() {
        let mut page = Page::new(&[]);
        page.size.y = 1020.;
        assert_eq!(page.click("配置模型"), None);
        assert_eq!(page.click("测试连接"), None);
        assert_eq!(page.click("模型 ID 或 Azure 部署名"), None);
        page.frame(vec![Event::Paste("local-model".into())]);
        page.controls.model.key = "dummy-ui-secret".into();
        assert_eq!(page.click("测试连接"), Some(Action::TestModel));
        assert!(!page.labels.keys().any(|s| s.contains("dummy-ui-secret")));
        assert_eq!(page.click("加密保存配置"), Some(Action::SaveModel));
        assert!(!page.controls.ai_enabled);
        assert_eq!(page.click("允许本次自动作答时发送缺题并填写 AI 答案"), None);
        assert!(page.controls.ai_enabled);
        page.click("http://127.0.0.1:11434");
        page.frame(vec![Event::Text("9".into())]);
        assert!(page.controls.model.key.is_empty() && !page.controls.ai_enabled);
        page.info.busy = true;
        page.info.model_busy = true;
        assert_eq!(page.click("取消请求"), Some(Action::CancelModel));
        assert_eq!(page.click("清除配置"), None);
    }

    #[test]
    fn paste_search_save_and_forget_use_the_local_draft() {
        let mut page = Page::new(&[]);
        assert_eq!(page.click("保存到本机"), None);
        assert_eq!(page.click("粘贴题库 · 哪些是偶数？ => 2 | 4"), None);
        let draft = "示例甲 => 2 | 4\n示例乙 => 5";
        assert_eq!(page.frame(vec![Event::Paste(draft.into())]), None);
        assert_eq!(page.controls.bank, draft);
        assert_eq!(page.click("即时搜题 · 输入题干或答案"), None);
        assert_eq!(page.frame(vec![Event::Text("乙".into())]), None);
        assert!(page.labels.contains_key("示例乙 => 5"));
        assert!(!page.labels.contains_key("示例甲 => 2 | 4"));
        assert_eq!(page.click("保存到本机"), Some(Action::Save));
        assert_eq!(page.click("忘记"), None);
        page.info.saved = true;
        assert_eq!(page.click("忘记"), Some(Action::Forget));
        assert!(page.controls.cache.is_none());
    }

    #[test]
    fn demo_ignores_a_malformed_draft_and_keeps_it_untouched() {
        let review = ["内置示例".into()];
        let mut page = Page::new(&review);
        page.info.demo = true;
        page.controls.bank = "格式错误".into();
        assert_eq!(page.click("读题与匹配"), Some(Action::Scan));
        assert_eq!(page.click("自动作答并提交…"), None);
        assert_eq!(page.click("确认本次提交"), Some(Action::Submit));
        assert!(page.controls.cache.is_none());
        assert!(!page.labels.contains_key("保存到本机"));
        page.info.demo = false;
        assert_eq!(page.click("保存到本机"), None);
        assert_eq!(page.click("自动作答"), None);
        assert_eq!(page.controls.bank, "格式错误");
    }
}
