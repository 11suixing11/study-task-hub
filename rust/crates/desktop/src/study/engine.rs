use super::{bank::Bank, gaps::Gap};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Engine {
    pub review: Vec<String>,
    pub total: u32,
    pub filled: u32,
    pub sent: bool,
    pub confirmed: bool,
    preview: Option<Preview>,
    attempted: bool,
}

#[derive(PartialEq)]
struct Preview {
    questions: Vec<Value>,
    answers: Vec<Option<Vec<String>>>,
    complete: bool,
}

fn unique<'a>(items: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    items
        .map(str::trim)
        .all(|s| !s.is_empty() && seen.insert(s))
}

fn valid_slots(slots: &[Value]) -> bool {
    (2..=12).contains(&slots.len())
        && slots
            .iter()
            .enumerate()
            .all(|(i, slot)| slot.as_str() == Some(format!("第{}空", i + 1).as_str()))
}

fn valid_answer(question: &Value, values: &[String]) -> bool {
    if question["kind"] == "blanks" {
        // 各空按位置匹配，同一答案可出现在多个位置。
        return question["slots"]
            .as_array()
            .is_some_and(|slots| slots.len() == values.len())
            && values.iter().all(|s| !s.trim().is_empty());
    }
    !values.is_empty()
        && (question["kind"] == "multi" || values.len() == 1)
        && unique(values.iter().map(String::as_str))
}

fn short(text: &str) -> String {
    let mut chars = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut line: String = chars.by_ref().take(40).collect();
    if chars.next().is_some() {
        line.push('…');
    }
    line
}

fn check(reply: &Value, expected: &str) -> Result<(), &'static str> {
    match reply["status"].as_str() {
        Some(s) if s == expected => Ok(()),
        Some("blocked") => Err("页面受限，请检查登录或验证"),
        Some("changed") => Err("页面已变化，请重新核对"),
        Some("incomplete") => Err("页面内容不完整，请手动核对"),
        Some("ambiguous") => Err("无法唯一确定页面控件，请手动核对"),
        Some("unsupported") => Err("暂不支持此页面或题型"),
        Some("conflict" | "manual" | "occupied") => Err("与手动填写的值冲突，已停止"),
        Some("duplicate") => Err("检测到重复操作，已停止"),
        _ => Err("页面响应异常，请手动核对"),
    }
}

fn count(reply: &Value) -> Option<u32> {
    u32::try_from(reply["count"].as_u64()?).ok()
}

impl Preview {
    fn read(mut reply: Value, bank: &Bank) -> Result<Self, &'static str> {
        check(&reply, "scanned")?;
        let complete = reply["complete"].as_bool().ok_or("无法确认页面完整性")?;
        let Value::Array(questions) = reply["questions"].take() else {
            return Err("题目列表异常");
        };
        if questions.is_empty() {
            return Err("当前页面未识别到题目");
        }
        let stems = questions
            .iter()
            .map(|q| q["stem"].as_str().unwrap_or_default());
        if !unique(stems) {
            return Err("题干缺失或重复，请手动核对");
        }
        for q in &questions {
            let options = q["options"].as_array().ok_or("选项列表异常")?;
            match (q["kind"].as_str(), q.get("slots")) {
                (Some("text"), None) if options.is_empty() => {}
                (Some("single" | "multi"), None) if !options.is_empty() => {}
                (Some("blanks"), Some(Value::Array(slots)))
                    if options.is_empty() && valid_slots(slots) => {}
                _ => return Err("题型或选项结构异常"),
            }
            if !unique(options.iter().map(|v| v.as_str().unwrap_or_default())) {
                return Err("选项缺失或重复，请手动核对");
            }
        }
        let answers = bank.solve(&questions);
        if answers.len() != questions.len() {
            return Err("匹配结果数量异常");
        }
        for (q, answer) in questions.iter().zip(&answers) {
            let Some(values) = answer else { continue };
            if !valid_answer(q, values) {
                return Err("匹配结果异常，请手动核对");
            }
        }
        Ok(Self {
            questions,
            answers,
            complete,
        })
    }

    fn permits_refill(&self, next: &Self) -> bool {
        self.complete
            && next.complete
            && self.questions == next.questions
            && self
                .answers
                .iter()
                .zip(&next.answers)
                .all(|(old, new)| old.is_none() || old == new)
    }

    fn review(&self) -> Vec<String> {
        // 未匹配项优先显示，保留原题号，避免被预览上限截掉。
        let rows = self.questions.iter().zip(&self.answers).enumerate();
        let missing = rows.clone().filter(|(_, (_, answer))| answer.is_none());
        missing
            .chain(rows.filter(|(_, (_, answer))| answer.is_some()))
            .take(100)
            .map(|(i, (q, answer))| {
                let stem = short(q["stem"].as_str().unwrap_or_default());
                match (answer, q["slots"].as_array()) {
                    (None, Some(slots)) => {
                        format!("{}. 未匹配 · {stem}（按序填写{}空）", i + 1, slots.len())
                    }
                    (Some(values), Some(_)) => {
                        let ordered = values
                            .iter()
                            .enumerate()
                            .map(|(n, value)| format!("第{}空「{}」", n + 1, short(value)))
                            .collect::<Vec<_>>()
                            .join("、");
                        format!("{}. {stem} → {ordered}", i + 1)
                    }
                    (None, None) => format!("{}. 未匹配 · {stem}", i + 1),
                    (Some(values), None) => {
                        format!("{}. {stem} → {}", i + 1, short(&values.join("、")))
                    }
                }
            })
            .collect()
    }
}

impl Engine {
    pub(super) fn complete(&self) -> bool {
        self.preview.as_ref().is_some_and(|page| page.complete)
    }

    pub(super) fn gaps(&self) -> Vec<Gap> {
        let Some(page) = &self.preview else {
            return Vec::new();
        };
        page.questions
            .iter()
            .zip(&page.answers)
            .enumerate()
            .filter(|(_, (_, answer))| answer.is_none())
            .map(|(i, (question, _))| Gap {
                number: i + 1,
                question: question.clone(),
            })
            .collect()
    }

    pub(super) fn can_submit(&self) -> bool {
        !self.attempted
            && self.preview.as_ref().is_some_and(|page| {
                page.complete
                    && !page.questions.is_empty()
                    && page.answers.iter().all(Option::is_some)
            })
    }

    pub(super) fn run(
        &mut self,
        op: &str,
        bank: &Bank,
        mut exec: impl FnMut(Value) -> Result<Value, &'static str>,
    ) -> Result<&'static str, &'static str> {
        if op == "receipt" {
            // 官网可能仍显示上一次的成功页，只有本次有效的 sent 才能关联回执。
            if !self.sent {
                return Err("本次尚未确认发出提交，请在官网手动核对");
            }
            let reply = exec(json!({"op":"receipt"})).map_err(|_| "读取官网回执失败")?;
            self.confirmed = reply["status"] == "confirmed";
            return Ok(if self.confirmed {
                "官网已确认提交"
            } else {
                "等待官网确认，请稍后再查"
            });
        }
        if !matches!(op, "scan" | "assist" | "refill" | "fill" | "submit") {
            return Err("不支持此操作");
        }
        if self.attempted || self.confirmed {
            return Err("本次提交已锁定，请核对官网回执");
        }
        if matches!(op, "submit" | "refill") && self.preview.is_none() {
            return Err("请先扫描并复核答题预览");
        }

        // 重新读取失败或页面变化时，旧预览不能继续授权提交。
        let previous = self.preview.take();
        self.review.clear();
        self.total = 0;
        self.filled = 0;
        let mut scan = || {
            let reply = exec(json!({"op":"scan"})).map_err(|_| "读取题目失败，请重新扫描")?;
            Preview::read(reply, bank)
        };
        let page = scan()?;
        let total = u32::try_from(page.questions.len()).map_err(|_| "题目数量异常")?;
        let matched = page.answers.iter().flatten().count() as u32;
        // 普通作答零命中时只刷新预览，保留当前页面的全部缺题。
        let preview_only = match op {
            "scan" => true,
            "fill" => matched == 0,
            "assist" => !page.complete || matched == 0,
            _ => false,
        };
        // 打开即作答由 worker 在第二次扫描前等待，补题只允许原未命中项新增答案。
        let changed = match op {
            "assist" => scan()? != page,
            "refill" => !previous
                .as_ref()
                .is_some_and(|old| old.permits_refill(&page)),
            _ => !preview_only && previous.as_ref().is_some_and(|old| old != &page),
        };
        if changed {
            return Err("页面完整性、题目或答案已变化，请重新预览");
        }
        self.total = total;
        self.review = page.review();
        if preview_only {
            let message = if !page.complete {
                "仅预览当前可见题目，页面不完整，不能提交"
            } else if matched == 0 {
                "题库未匹配到答案，可补充后重新填写"
            } else if matched != self.total {
                "未匹配题目已置顶，不能提交"
            } else {
                "已生成预览，请复核答案"
            };
            self.preview = Some(page);
            return Ok(message);
        }
        if matched == 0 {
            return Err("题库未匹配到答案，请手动作答");
        }
        if op == "submit" && (!page.complete || matched != self.total) {
            return Err("页面不完整或答案未全部匹配，已停止提交");
        }

        let request =
            |action: &str| json!({"op":action, "expected":page.questions, "answers":page.answers});
        let mut fill = request("fill");
        // 最后一次扫描后仍可能出现分页，要求页面在写入时再次确认完整性。
        if matches!(op, "assist" | "refill") {
            fill["requireComplete"] = json!(true);
        }
        let reply = exec(fill).map_err(|_| "填写结果未知，请手动核对")?;
        check(&reply, "filled")?;
        self.filled = count(&reply)
            .filter(|&n| n <= matched)
            .ok_or("填写数量异常")?;
        if self.filled != matched {
            return Err("匹配题目未全部填好，请手动核对");
        }
        if op != "submit" {
            let complete = page.complete;
            self.preview = Some(page);
            return Ok(if !complete {
                "仅填写了当前可见的匹配题目，页面不完整，不能提交"
            } else if matched == self.total {
                "已填写全部匹配题目，请复核"
            } else {
                "已填写匹配题目，可补充缺题答案后继续填写"
            });
        }

        // 指令可能已到达页面，即使超时也不能重发。
        self.attempted = true;
        let reply = exec(request("submit")).map_err(|_| "提交结果未知，请在官网手动核对")?;
        check(&reply, "sent")?;
        if count(&reply) != Some(self.total) {
            return Err("提交数量异常，请核对官网回执");
        }
        self.sent = true;
        Ok("已发出提交，等待官网确认")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = "合成填空样例 => 纸船\n合成单选样例 => 风筝\n合成多选样例 => 蓝莓|橙子";
    const ORDERED: &str = "合成多空样例 => [填空] 乙 | 甲 | 乙";

    fn text(stem: &str) -> Value {
        json!({"stem":stem,"kind":"text","options":[]})
    }

    fn page() -> Value {
        json!({"status":"scanned","complete":true,"questions":[
            text("合成填空样例"),
            {"stem":"合成单选样例","kind":"single","options":["风筝","木马"]},
            {"stem":"合成多选样例","kind":"multi","options":["蓝莓","梨子","橙子"]}
        ]})
    }

    fn blanks(count: usize) -> Value {
        let slots: Vec<_> = (1..=count).map(|i| format!("第{i}空")).collect();
        json!({"stem":"合成多空样例","kind":"blanks","options":[],"slots":slots})
    }

    fn with_blanks() -> Value {
        let mut reply = page();
        reply["questions"].as_array_mut().unwrap().push(blanks(3));
        reply
    }

    // 每一步都校验指令，额外的页面操作或少执行一步均会失败。
    fn steps(
        engine: &mut Engine,
        bank: &Bank,
        op: &str,
        script: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> Result<&'static str, &'static str> {
        let mut script = script.into_iter();
        let result = engine.run(op, bank, |request| {
            let (expected, reply) = script.next().expect("出现意外指令");
            assert_eq!(request["op"].as_str(), Some(expected));
            if expected == "fill" && matches!(op, "assist" | "refill") {
                assert_eq!(request["requireComplete"].as_bool(), Some(true));
            } else {
                assert!(request.get("requireComplete").is_none());
            }
            Ok(reply)
        });
        assert!(script.next().is_none());
        result
    }

    fn scanned(bank: &Bank, reply: Value) -> Engine {
        let mut engine = Engine::default();
        steps(&mut engine, bank, "scan", [("scan", reply)]).unwrap();
        engine
    }

    #[test]
    fn blanks_require_canonical_slots_and_one_nonempty_value_per_slot() {
        let bank = Bank::default();
        let read = |question: Value| {
            let mut reply = page();
            reply["questions"] = json!([question]);
            Preview::read(reply, &bank)
        };
        for n in [2, 12] {
            assert!(read(blanks(n)).is_ok());
        }
        for n in [0, 1, 13] {
            assert!(read(blanks(n)).is_err());
        }
        assert!(read(json!({"stem":"合成多空样例","kind":"blanks","options":[]})).is_err());
        for (key, value) in [
            ("slots", json!(null)),
            ("slots", json!("第1空")),
            ("slots", json!(["第1空", 2])),
            ("slots", json!(["第1空", "第1空"])),
            ("slots", json!(["第2空", "第1空"])),
            ("slots", json!(["第1空", "第3空"])),
            ("slots", json!(["第01空", "第2空"])),
            ("options", json!(["甲", "乙"])),
            ("kind", json!("text")),
        ] {
            let mut question = blanks(2);
            question[key] = value;
            assert!(read(question).is_err());
        }
        let same = [String::from("甲"), String::from("甲")];
        assert!(valid_answer(&blanks(2), &same));
        assert!(!valid_answer(&blanks(3), &same));
        assert!(!valid_answer(&blanks(2), &["甲".into(), " ".into()]));
        assert!(!valid_answer(&page()["questions"][2], &same));
    }

    #[test]
    fn assist_preserves_ordered_repeats_and_waits_for_a_separate_submit() {
        let bank = Bank::parse(&format!("{DATA}\n{ORDERED}")).unwrap();
        let mut engine = Engine::default();
        let mut script = [
            ("scan", with_blanks()),
            ("scan", with_blanks()),
            ("fill", json!({"status":"filled","count":4})),
        ]
        .into_iter();
        engine
            .run("assist", &bank, |request| {
                let (op, reply) = script.next().expect("不应自动提交");
                assert_eq!(request["op"], op);
                if op == "fill" {
                    assert_eq!(request["requireComplete"].as_bool(), Some(true));
                    assert!(request["expected"] == with_blanks()["questions"]);
                    assert!(request["answers"][3] == json!(["乙", "甲", "乙"]));
                }
                Ok(reply)
            })
            .unwrap();
        assert!(script.next().is_none());
        assert_eq!((engine.total, engine.filled), (4, 4));
        assert!(engine.review[3].contains("第1空「乙」、第2空「甲」、第3空「乙」"));
        assert!(engine.gaps().is_empty() && engine.can_submit() && !engine.sent);
        let submit = [
            ("scan", with_blanks()),
            ("fill", json!({"status":"filled","count":4})),
            ("submit", json!({"status":"sent","count":4})),
        ];
        steps(&mut engine, &bank, "submit", submit).unwrap();
        assert!(engine.sent && !engine.confirmed);
    }

    #[test]
    fn zero_matches_keep_all_gaps_without_writing_for_scan_assist_and_fill() {
        let bank = Bank::default();
        let mut reply = with_blanks();
        let questions = reply["questions"].as_array_mut().unwrap();
        questions.extend((5..=101).map(|i| text(&format!("合成未收录题{i}"))));
        let updated = Bank::parse(DATA).unwrap();
        for op in ["scan", "assist", "fill"] {
            let mut engine = Engine::default();
            let scans = if op == "assist" { 2 } else { 1 };
            let script = (0..scans).map(|_| ("scan", reply.clone()));
            let message = steps(&mut engine, &bank, op, script).unwrap();
            assert!(message.contains("补充"));
            assert_eq!((engine.total, engine.filled), (101, 0));
            assert_eq!(engine.review.len(), 100);
            assert!(!engine.can_submit() && !engine.sent);
            let gaps = engine.gaps();
            assert_eq!(gaps.len(), 101);
            for (i, gap) in gaps.iter().enumerate() {
                assert_eq!(gap.number, i + 1);
                assert!(gap.question == reply["questions"][i]);
            }
            let refill = [
                ("scan", reply.clone()),
                ("fill", json!({"status":"filled","count":3})),
            ];
            let message = steps(&mut engine, &updated, "refill", refill).unwrap();
            assert!(message.contains("补充缺题答案"));
            assert_eq!(engine.gaps()[0].number, 4);
            assert!(!engine.can_submit() && !engine.sent);
        }
    }

    #[test]
    fn zero_match_fill_replaces_old_preview_but_cannot_submit_or_refill_incomplete_pages() {
        let bank = Bank::parse(DATA).unwrap();
        let mut reply = page();
        reply["questions"] = json!([text("未收录的题目")]);
        for complete in [true, false] {
            let mut engine = scanned(&bank, page());
            assert!(engine.can_submit());
            reply["complete"] = json!(complete);
            steps(&mut engine, &bank, "fill", [("scan", reply.clone())]).unwrap();
            assert_eq!((engine.total, engine.filled), (1, 0));
            assert!(engine.review[0].starts_with("1. 未匹配"));
            let gaps = engine.gaps();
            assert_eq!(gaps.len(), 1);
            assert!(gaps[0].number == 1 && gaps[0].question == reply["questions"][0]);
            assert!(!engine.can_submit() && !engine.sent);
            if complete {
                assert!(steps(&mut engine, &bank, "submit", [("scan", reply.clone())]).is_err());
            } else {
                let updated = Bank::parse("未收录的题目 => 合成答案").unwrap();
                let scan = [("scan", reply.clone())];
                assert!(steps(&mut engine, &updated, "refill", scan).is_err());
            }
            assert!(!engine.can_submit() && !engine.sent);
        }
    }

    #[test]
    fn assist_and_refill_stop_if_pagination_appears_at_fill_time() {
        let bank = Bank::parse(DATA).unwrap();
        let preview = scanned(&Bank::default(), page());
        for (op, mut engine) in [("assist", Engine::default()), ("refill", preview)] {
            let mut script = vec![("scan", page())];
            if op == "assist" {
                script.push(("scan", page()));
            }
            script.push(("fill", json!({"status":"incomplete"})));
            let error = steps(&mut engine, &bank, op, script).unwrap_err();
            assert!(error.contains("不完整"));
            assert_eq!(engine.filled, 0);
            assert!(!engine.can_submit() && !engine.sent);
            assert!(steps(&mut engine, &bank, "submit", []).is_err());
        }
    }

    #[test]
    fn assist_previews_incomplete_pages_and_stops_on_change_or_block() {
        let bank = Bank::parse(DATA).unwrap();
        let mut partial = with_blanks();
        partial["complete"] = json!(false);
        let mut engine = Engine::default();
        let scans = [("scan", partial.clone()), ("scan", partial.clone())];
        steps(&mut engine, &bank, "assist", scans).unwrap();
        assert_eq!((engine.total, engine.filled), (4, 0));
        assert_eq!(engine.gaps()[0].number, 4);
        assert!(!engine.can_submit());

        // 普通作答仍可填写当前可见的匹配题，不授予提交权限。
        let fill = [
            ("scan", partial.clone()),
            ("fill", json!({"status":"filled","count":3})),
        ];
        steps(&mut engine, &bank, "fill", fill).unwrap();
        assert_eq!(engine.filled, 3);
        assert!(!engine.can_submit() && !engine.sent);

        let mut resized = with_blanks();
        resized["questions"][3] = blanks(2);
        for second in [partial, resized, json!({"status":"blocked"})] {
            let mut engine = scanned(&bank, page());
            let script = [("scan", with_blanks()), ("scan", second)];
            assert!(steps(&mut engine, &bank, "assist", script).is_err());
            assert!(engine.review.is_empty() && engine.gaps().is_empty());
            assert!(!engine.can_submit() && !engine.sent);
        }
    }

    #[test]
    fn partial_assist_then_refill_only_adds_matches_and_retains_the_preview() {
        let bank = Bank::parse(DATA).unwrap();
        let mut engine = Engine::default();
        let assist = [
            ("scan", with_blanks()),
            ("scan", with_blanks()),
            ("fill", json!({"status":"filled","count":3})),
        ];
        steps(&mut engine, &bank, "assist", assist).unwrap();
        assert_eq!((engine.total, engine.filled), (4, 3));
        assert!(!engine.can_submit() && !engine.sent);
        let gaps = engine.gaps();
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].number == 4 && gaps[0].question == blanks(3));
        assert!(engine.review[0].starts_with("4. 未匹配"));

        let augmented = Bank::parse(&format!("{DATA}\n{ORDERED}")).unwrap();
        let refill = [
            ("scan", with_blanks()),
            ("fill", json!({"status":"filled","count":4})),
        ];
        steps(&mut engine, &augmented, "refill", refill).unwrap();
        assert_eq!((engine.total, engine.filled), (4, 4));
        assert!(engine.gaps().is_empty() && engine.can_submit() && !engine.sent);
        for op in ["fill", "submit"] {
            let mut engine = scanned(&bank, with_blanks());
            assert!(steps(&mut engine, &augmented, op, [("scan", with_blanks())]).is_err());
        }
    }

    #[test]
    fn refill_requires_a_preview_and_an_identical_complete_question_list() {
        let bank = Bank::parse(DATA).unwrap();
        assert!(steps(&mut Engine::default(), &bank, "refill", []).is_err());
        let reject = |before: Value, after: Value| {
            let mut engine = scanned(&Bank::default(), before);
            assert!(steps(&mut engine, &bank, "refill", [("scan", after)]).is_err());
            assert!(engine.gaps().is_empty() && !engine.can_submit() && !engine.sent);
        };
        let mut partial = with_blanks();
        partial["complete"] = json!(false);
        reject(partial.clone(), partial.clone());
        reject(partial.clone(), with_blanks());
        reject(with_blanks(), partial);
        let mut reordered = with_blanks();
        reordered["questions"].as_array_mut().unwrap().swap(0, 1);
        reject(with_blanks(), reordered);
        for (key, value) in [
            ("stem", json!("另一道合成题")),
            ("kind", json!("multi")),
            ("options", json!(["木马", "风筝"])),
        ] {
            let mut changed = with_blanks();
            changed["questions"][1][key] = value;
            reject(with_blanks(), changed);
        }
        let mut resized = with_blanks();
        resized["questions"][3] = blanks(2);
        reject(with_blanks(), resized);
    }

    #[test]
    fn new_matches_cannot_hide_a_lost_or_reordered_answer() {
        let old = Bank::parse(ORDERED).unwrap();
        let changed = ORDERED.replace("乙 | 甲 | 乙", "甲 | 乙 | 乙");
        for draft in [DATA.to_owned(), format!("{DATA}\n{changed}")] {
            let mut engine = scanned(&old, with_blanks());
            let bank = Bank::parse(&draft).unwrap();
            assert!(steps(&mut engine, &bank, "refill", [("scan", with_blanks())]).is_err());
            assert!(steps(&mut engine, &bank, "submit", []).is_err());
        }
    }

    #[test]
    fn blanks_and_multi_rows_do_not_cross_match() {
        let rows = "合成多空样例 => 乙 | 甲 | 丙\n合成多选样例 => [填空] 蓝莓 | 橙子";
        let bank = Bank::parse(rows).unwrap();
        assert_eq!(scanned(&bank, with_blanks()).gaps().len(), 4);
    }

    #[test]
    fn old_success_page_cannot_confirm_an_unsent_submission() {
        let bank = Bank::parse(DATA).unwrap();
        let reject_old_receipt = |engine: &mut Engine| {
            let mut queried = false;
            let result = engine.run("receipt", &bank, |_| {
                queried = true;
                Ok(json!({"status":"confirmed"}))
            });
            assert!(result.is_err() && !queried);
            assert!(!engine.sent && !engine.confirmed);
        };
        let mut engine = Engine::default();
        reject_old_receipt(&mut engine);
        steps(&mut engine, &bank, "scan", [("scan", page())]).unwrap();
        reject_old_receipt(&mut engine);
        let filled = json!({"status":"filled","count":3});
        steps(
            &mut engine,
            &bank,
            "fill",
            [("scan", page()), ("fill", filled)],
        )
        .unwrap();
        reject_old_receipt(&mut engine);
    }

    #[test]
    fn submit_rechecks_and_binds_both_commands_then_waits_for_receipt() {
        let bank = Bank::parse(DATA).unwrap();
        let mut engine = scanned(&bank, page());
        assert_eq!((engine.total, engine.filled), (3, 0));
        assert!(engine.can_submit());
        assert!(engine.review[0].contains("纸船"));
        let questions = page()["questions"].clone();
        let answers = bank.solve(questions.as_array().unwrap());
        let mut commands = Vec::new();
        engine
            .run("submit", &bank, |command| {
                commands.push(command);
                Ok(match commands.len() {
                    1 => page(),
                    2 => json!({"status":"filled","count":3}),
                    3 => json!({"status":"sent","count":3,"confirmed":true}),
                    _ => panic!("重复指令"),
                })
            })
            .unwrap();
        assert_eq!(commands.len(), 3);
        assert_eq!(commands[0], json!({"op":"scan"}));
        for (command, op) in commands[1..].iter().zip(["fill", "submit"]) {
            assert!(command == &json!({"op":op,"expected":questions,"answers":answers}));
        }
        assert_eq!(engine.filled, 3);
        assert!(engine.sent && !engine.confirmed);
        assert!(steps(&mut engine, &bank, "submit", []).is_err());
        for status in ["sent", "pending", "unknown", "confirmed", "pending"] {
            let reply = json!({"status":status});
            steps(&mut engine, &bank, "receipt", [("receipt", reply)]).unwrap();
            assert_eq!(engine.confirmed, status == "confirmed");
        }
        assert!(steps(&mut engine, &bank, "submit", []).is_err());
    }

    #[test]
    fn direct_fill_preserves_unmatched_positions_and_cannot_submit_them() {
        let bank = Bank::parse(DATA).unwrap();
        let mut engine = Engine::default();
        let mut partial = page();
        partial["questions"] = json!([text("无对应条目"), text("合成填空样例")]);
        let mut requests = Vec::new();
        engine
            .run("fill", &bank, |request| {
                requests.push(request);
                Ok(match requests.len() {
                    1 => partial.clone(),
                    2 => json!({"status":"filled","count":1}),
                    _ => panic!("填写不应提交"),
                })
            })
            .unwrap();
        assert_eq!(requests[0], json!({"op":"scan"}));
        assert!(
            requests[1]
                == json!({
                    "op":"fill","expected":partial["questions"],"answers":[null,["纸船"]]
                })
        );
        assert_eq!((engine.total, engine.filled), (2, 1));
        assert!(!engine.can_submit());
        assert_eq!(engine.review[0], "1. 未匹配 · 无对应条目");
        assert!(steps(&mut engine, &bank, "submit", [("scan", partial)]).is_err());
    }

    #[test]
    fn submission_requires_a_current_preview_and_two_complete_scans() {
        let bank = Bank::parse(DATA).unwrap();
        let mut engine = Engine::default();
        for op in ["submit", "other"] {
            assert!(steps(&mut engine, &bank, op, []).is_err());
        }
        for (before, after) in [(false, false), (true, false), (false, true)] {
            let mut reply = page();
            reply["complete"] = json!(before);
            let mut engine = scanned(&bank, reply.clone());
            assert_eq!(engine.can_submit(), before);
            reply["complete"] = json!(after);
            assert!(steps(&mut engine, &bank, "submit", [("scan", reply)]).is_err());
        }
        let mut engine = scanned(&bank, page());
        let error = engine
            .run("scan", &bank, |_| Err("合成敏感内容"))
            .unwrap_err();
        assert!(!error.contains("合成敏感内容"));
        assert!(engine.review.is_empty());
        assert!(steps(&mut engine, &bank, "submit", []).is_err());
    }

    #[test]
    fn changed_stem_kind_options_order_or_solved_answer_blocks_before_fill() {
        let bank = Bank::parse(DATA).unwrap();
        for (key, value) in [
            ("stem", json!("更换后的题干")),
            ("kind", json!("multi")),
            ("options", json!(["木马", "风筝"])),
        ] {
            let mut engine = scanned(&bank, page());
            let mut changed = page();
            changed["questions"][1][key] = value;
            assert!(steps(&mut engine, &bank, "submit", [("scan", changed)]).is_err());
            assert!(steps(&mut engine, &bank, "submit", []).is_err());
        }
        let mut engine = scanned(&bank, page());
        let mut reordered = page();
        reordered["questions"].as_array_mut().unwrap().swap(0, 1);
        assert!(steps(&mut engine, &bank, "submit", [("scan", reordered)]).is_err());
        let mut engine = scanned(&bank, page());
        let other = Bank::parse(&DATA.replace("纸船", "纸鹤")).unwrap();
        assert!(steps(&mut engine, &other, "submit", [("scan", page())]).is_err());
    }

    #[test]
    fn invalid_empty_or_duplicate_pages_never_fill_or_authorize_submit() {
        let bank = Bank::parse(DATA).unwrap();
        for questions in [
            json!(null),
            json!([]),
            json!([text("合成填空样例"), text("  ")]),
            json!([text("合成填空样例"), text("合成填空样例")]),
            json!([{"stem":"合成填空样例","kind":"other","options":[]}]),
            json!([{"stem":"合成单选样例","kind":"single","options":["风筝","风筝"]}]),
            json!([{"stem":"合成单选样例","kind":"single","options":[1]}]),
        ] {
            let mut reply = page();
            reply["questions"] = questions;
            let mut engine = Engine::default();
            assert!(steps(&mut engine, &bank, "fill", [("scan", reply)]).is_err());
            assert!(engine.gaps().is_empty() && !engine.can_submit());
            assert!(steps(&mut engine, &bank, "submit", []).is_err());
        }
        let mut invalid = page();
        invalid["complete"] = json!("true");
        assert!(steps(&mut Engine::default(), &bank, "fill", [("scan", invalid)]).is_err());
    }

    #[test]
    fn conflicts_blockers_and_invalid_fill_counts_never_reach_submit() {
        let bank = Bank::parse(DATA).unwrap();
        for (status, keyword) in [
            ("blocked", "验证"),
            ("changed", "变化"),
            ("incomplete", "不完整"),
            ("ambiguous", "唯一"),
            ("unsupported", "不支持"),
            ("conflict", "手动"),
            ("duplicate", "重复"),
            ("合成敏感内容", "异常"),
        ] {
            let mut engine = scanned(&bank, page());
            let script = [
                ("scan", page()),
                ("fill", json!({"status":status,"count":3})),
            ];
            let error = steps(&mut engine, &bank, "submit", script).unwrap_err();
            assert!(error.contains(keyword) && !error.contains("合成敏感内容"));
            assert!(!engine.sent && !engine.confirmed);
        }
        for n in [
            json!(0),
            json!(2),
            json!(4),
            json!(-1),
            json!(3.5),
            json!("3"),
            Value::Null,
        ] {
            let mut engine = scanned(&bank, page());
            let reply = json!({"status":"filled","count":n});
            let script = [("scan", page()), ("fill", reply)];
            assert!(steps(&mut engine, &bank, "submit", script).is_err());
            assert_eq!(engine.filled, if n == 2 { 2 } else { 0 });
        }
    }

    #[test]
    fn even_unknown_submit_results_consume_the_only_attempt() {
        let bank = Bank::parse(DATA).unwrap();
        for result in [
            Err("合成敏感内容"),
            Ok(json!({"status":"sent","count":2})),
            Ok(json!({"status":"confirmed","count":3})),
            Ok(json!({"status":"conflict"})),
        ] {
            let mut engine = scanned(&bank, page());
            let mut replies =
                [Ok(page()), Ok(json!({"status":"filled","count":3})), result].into_iter();
            let error = engine
                .run("submit", &bank, |_| replies.next().unwrap())
                .unwrap_err();
            assert!(replies.next().is_none() && !error.contains("合成敏感内容"));
            assert!(!engine.sent && !engine.confirmed);
            for op in ["submit", "scan", "fill", "assist", "refill", "receipt"] {
                assert!(steps(&mut engine, &bank, op, []).is_err());
            }
            assert!(!engine.confirmed);
        }
    }

    #[test]
    fn bounded_unicode_review_does_not_truncate_the_snapshot() {
        let bank = Bank::parse(DATA).unwrap();
        let mut reply = page();
        let long = "合成\n样例".repeat(50);
        let questions = reply["questions"].as_array_mut().unwrap();
        questions.extend((4..=101).map(|i| text(&format!("{long}{i}"))));
        let mut engine = scanned(&bank, reply.clone());
        assert_eq!((engine.total, engine.review.len()), (101, 100));
        assert!(
            engine
                .review
                .iter()
                .all(|s| s.chars().count() <= 90 && !s.contains('\n'))
        );
        assert!(engine.review[0].starts_with("4. 未匹配"));
        assert!(engine.review[97].starts_with("101. 未匹配"));
        assert!(engine.review[98].starts_with("1. 合成填空样例"));
        reply["questions"][100] = text("最后一道已变更");
        let error = steps(&mut engine, &bank, "fill", [("scan", reply)]).unwrap_err();
        assert!(error.contains("变化"));
    }
}
