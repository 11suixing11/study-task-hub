use std::collections::{HashMap, HashSet};

use serde_json::Value;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ROWS: usize = 20_000;
const MAX_LINE_BYTES: usize = 8192;
const BLANK_COUNTS: std::ops::RangeInclusive<usize> = 2..=12;

struct AnswerRow {
    blanks: bool,
    values: Vec<String>,
}

#[derive(Default)]
pub(super) struct Bank {
    rows: Vec<String>,
    answers: HashMap<String, Vec<AnswerRow>>,
}

impl Bank {
    pub(super) fn parse(text: &str) -> Result<Self, &'static str> {
        if text.len() > MAX_BYTES {
            return Err("题库超过 2 MiB");
        }
        let mut bank = Self::default();
        for line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            if line.trim().is_empty() {
                continue;
            }
            if bank.len() >= MAX_ROWS || line.len() > MAX_LINE_BYTES {
                return Err("题库超过 20000 条或单行超过 8192 字节");
            }
            let (stem, raw) = line
                .split_once('\t')
                .or_else(|| line.split_once("=>"))
                .ok_or("题干与答案之间需要制表符或 =>")?;
            if stem.contains("=>") || raw.contains("=>") || raw.contains('\t') {
                return Err("题库行包含多个分隔符");
            }
            let stem = stem.trim();
            let (blanks, raw) = match raw.trim_start().strip_prefix("[填空]") {
                Some(values) => (true, values),
                None => (false, raw),
            };
            let answers: Vec<_> = raw.split('|').map(str::trim).collect();
            if stem.is_empty() || answers.contains(&"") {
                return Err("题干和每个答案均不能为空");
            }
            if blanks && !BLANK_COUNTS.contains(&answers.len()) {
                return Err("多空填空题需要 2 至 12 个答案");
            }
            let prefix = if blanks { "[填空] " } else { "" };
            bank.rows
                .push(format!("{stem} => {prefix}{}", answers.join(" | ")));
            let row = AnswerRow {
                blanks,
                values: answers.into_iter().map(str::to_owned).collect(),
            };
            bank.answers.entry(stem.to_owned()).or_default().push(row);
        }
        Ok(bank)
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    // An ambiguous or incompatible local answer is a conflict, not a missing question.
    pub(super) fn missing(&self, stem: &str) -> bool {
        let stem = stem.trim();
        !stem.is_empty() && !self.answers.contains_key(stem) && arithmetic(stem).is_none()
    }

    pub(super) fn search(&self, query: &str) -> Vec<String> {
        let query = query.trim();
        self.rows
            .iter()
            .filter(|row| row.contains(query))
            .take(20)
            .cloned()
            .collect()
    }

    pub(super) fn solve(&self, questions: &[Value]) -> Vec<Option<Vec<String>>> {
        questions.iter().map(|q| self.solve_one(q)).collect()
    }

    fn solve_one(&self, question: &Value) -> Option<Vec<String>> {
        let stem = question.get("stem")?.as_str()?.trim();
        let kind = question.get("kind")?.as_str()?;
        let options = question.get("options")?.as_array()?;
        match kind {
            "text" | "blanks" if options.is_empty() => {}
            "single" | "multi" if options.len() >= 2 => {}
            _ => return None,
        }

        let options = options
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()?;
        // 只对同一组的两个判断选项合并同义词。同义重复由下方唯一性检查拒绝。
        let key: fn(&str) -> &str =
            if kind == "single" && options.iter().all(|s| judgment_label(s).is_some()) {
                let [left, right] = options.as_slice() else {
                    return None;
                };
                if judgment_label(left)?.0 != judgment_label(right)?.0 {
                    return None;
                }
                |s| judgment_label(s).map_or(s.trim(), |(_, label)| label)
            } else {
                str::trim
            };
        let mut seen = HashSet::new();
        for option in &options {
            let label = key(option);
            if label.is_empty() || !seen.insert(label) {
                return None;
            }
        }

        // 同题混用两种格式也算冲突，不能忽略其中一条去匹配另一条。
        let rows = self
            .answers
            .get(stem)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let blanks = kind == "blanks";
        if rows.iter().any(|row| row.blanks != blanks) {
            return None;
        }
        // 算式与每条同题记录都必须一致。多空逐位比较，不能排序或去重。
        let computed = arithmetic(stem).map(|value| vec![value.to_string()]);
        let mut candidates = rows
            .iter()
            .map(|row| &row.values)
            .chain(computed.as_ref())
            .map(|row| {
                let mut keys: Vec<_> = row.iter().map(|answer| key(answer)).collect();
                if !blanks {
                    keys.sort_unstable();
                }
                keys
            });
        let answers = candidates.next()?;
        if candidates.any(|other| other != answers) {
            return None;
        }
        match kind {
            "blanks" => {
                let slots = question.get("slots")?.as_array()?;
                if !BLANK_COUNTS.contains(&slots.len()) || slots.len() != answers.len() {
                    return None;
                }
                for (index, slot) in slots.iter().enumerate() {
                    if slot.as_str()? != format!("第{}空", index + 1) {
                        return None;
                    }
                }
                return Some(answers.into_iter().map(str::to_owned).collect());
            }
            "text" if answers.len() == 1 => return Some(vec![answers[0].to_owned()]),
            "single" if answers.len() == 1 => {}
            "multi" if answers.len() >= 2 => {}
            _ => return None,
        }
        let selected: Vec<_> = options
            .into_iter()
            .filter(|option| answers.binary_search(&key(option)).is_ok())
            .map(str::to_owned)
            .collect();
        (selected.len() == answers.len()).then_some(selected)
    }
}

#[derive(PartialEq)]
enum JudgmentPair {
    Chinese,
    RootTimes,
    TickCross,
    Boolean,
}

fn judgment_label(text: &str) -> Option<(JudgmentPair, &'static str)> {
    use JudgmentPair::*;
    match text.trim() {
        "是" | "对" | "正确" => Some((Chinese, "是")),
        "否" | "非" | "错" | "错误" => Some((Chinese, "否")),
        "√" => Some((RootTimes, "是")),
        "×" => Some((RootTimes, "否")),
        "✓" => Some((TickCross, "是")),
        "✗" => Some((TickCross, "否")),
        s if s.eq_ignore_ascii_case("true") => Some((Boolean, "是")),
        s if s.eq_ignore_ascii_case("false") => Some((Boolean, "否")),
        _ => None,
    }
}

fn arithmetic(stem: &str) -> Option<i64> {
    // 限制递归深度，只接受完整算式和可选的等号、问号。
    if stem.len() > 128 {
        return None;
    }
    let stem = stem.strip_suffix(['?', '？']).unwrap_or(stem).trim_end();
    let mut rest = stem.strip_suffix(['=', '＝']).unwrap_or(stem).trim_end();
    let mut operated = false;
    let value = expression(&mut rest, 0, &mut operated)?;
    (operated && rest.is_empty()).then_some(value)
}

fn expression(rest: &mut &str, min_priority: u8, operated: &mut bool) -> Option<i64> {
    let input = rest.trim_start();
    let mut value = if let Some(tail) = input.strip_prefix('(') {
        *rest = tail;
        let inner = expression(rest, 0, operated)?;
        *rest = rest.strip_prefix(')')?;
        inner
    } else {
        let digits = input.strip_prefix('-').unwrap_or(input);
        *rest = digits.trim_start_matches(|c: char| c.is_ascii_digit());
        input[..input.len() - rest.len()].parse::<i64>().ok()?
    };
    loop {
        *rest = rest.trim_start();
        let Some(op) = rest.chars().next() else {
            break;
        };
        let priority = match op {
            '+' | '＋' | '-' | '－' | '−' => 1,
            '*' | '×' | '/' | '÷' => 2,
            _ => break,
        };
        if priority < min_priority {
            break;
        }
        *rest = &rest[op.len_utf8()..];
        let right = expression(rest, priority + 1, operated)?;
        value = match op {
            '+' | '＋' => value.checked_add(right)?,
            '-' | '－' | '−' => value.checked_sub(right)?,
            '*' | '×' => value.checked_mul(right)?,
            '/' | '÷' if value.checked_rem(right)? == 0 => value.checked_div(right)?,
            _ => return None,
        };
        *operated = true;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(bank: &Bank, stem: &str, kind: &str, options: &[&str], expected: &[&str]) {
        let question = json!({"stem": stem, "kind": kind, "options": options});
        let expected = (!expected.is_empty())
            .then(|| expected.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(bank.solve(&[question]), [expected]);
    }

    #[test]
    fn parses_both_formats_and_limits_local_search() {
        assert_eq!(Bank::parse(" \r\n").unwrap().len(), 0);
        let mut text = String::from("\u{feff} 例一\t 甲 | 乙 \r\n\r\n例二 => 丙\n");
        text.push_str(&"例三=>丁\n".repeat(21));
        let bank = Bank::parse(&text).unwrap();
        assert_eq!(bank.len(), 23);
        assert_eq!(bank.search("例").len(), 20);
        assert_eq!(bank.search(" 乙 "), ["例一 => 甲 | 乙"]);
        assert_eq!(bank.search("例二"), ["例二 => 丙"]);
        assert!(bank.search("未收录").is_empty());
    }

    #[test]
    fn rejects_malformed_or_oversized_banks_without_echoing_input() {
        for line in [
            "样例",
            "=>样例",
            "样例\t ",
            "样例=>甲||乙",
            "样例\t甲=>乙",
            "样例=>甲=>乙",
            "样例=>[填空]",
            "样例=>[填空] 甲",
            "样例=>[填空] |乙",
            "样例=>[填空] 甲|  |乙",
            "样例=>[填空] 甲|乙|",
        ] {
            assert!(Bank::parse(line).is_err_and(|error| !error.contains("样例")));
        }
        let too_many = ["甲"; 13].join("|");
        assert!(Bank::parse(&format!("题=>[填空] {too_many}")).is_err());
        assert!(Bank::parse(&format!("题=>{too_many}")).is_ok());
        assert!(Bank::parse(&" ".repeat(MAX_BYTES + 1)).is_err());
        assert!(Bank::parse(&"题=>值\n".repeat(MAX_ROWS + 1)).is_err());
        assert!(Bank::parse(&format!("题=>{}", "a".repeat(MAX_LINE_BYTES))).is_err());
    }

    #[test]
    fn blanks_preserve_order_repeats_and_search_format() {
        let bank = Bank::parse("题\t [填空] 乙| Ab  C |乙 \n题 => [填空]乙 | Ab  C | 乙").unwrap();
        let row = "题 => [填空] 乙 | Ab  C | 乙";
        assert_eq!(bank.search("[填空]"), [row, row]);
        let question = json!({
            "stem":" 题 ", "kind":"blanks", "options":[], "slots":["第1空","第2空","第3空"]
        });
        let expected = Some(vec!["乙".to_owned(), "Ab  C".to_owned(), "乙".to_owned()]);
        assert_eq!(bank.solve(&[question]), [expected]);

        let values = ["甲"; 12].join(" | ");
        let bank = Bank::parse(&format!("题=>[填空] {values}")).unwrap();
        let slots: Vec<_> = (1..=12).map(|i| format!("第{i}空")).collect();
        let question = json!({"stem":"题","kind":"blanks","options":[],"slots":slots});
        assert_eq!(bank.solve(&[question]), [Some(vec!["甲".to_owned(); 12])]);
    }

    #[test]
    fn blanks_require_exact_slots_and_empty_options() {
        let bank = Bank::parse("题=>[填空] 乙|甲").unwrap();
        let mut question = json!({"stem":"题","kind":"blanks","options":[]});
        assert_eq!(bank.solve(&[question.clone()]), [None]);
        for slots in [
            json!(null),
            json!("第1空"),
            json!([]),
            json!(["第1空"]),
            json!(["第2空", "第1空"]),
            json!(["第1空", "第1空"]),
            json!(["第1空", "第3空"]),
            json!(["第1空", 2]),
            json!(["第1空", "第 2 空"]),
            json!(["第1空", "第2空", "第3空"]),
        ] {
            question["slots"] = slots;
            assert_eq!(bank.solve(&[question.clone()]), [None]);
        }
        question["slots"] = json!(["第1空", "第2空"]);
        let hit = Some(vec!["乙".to_owned(), "甲".to_owned()]);
        assert_eq!(bank.solve(&[question.clone()]), [hit]);
        question["options"] = json!(["甲", "乙"]);
        assert_eq!(bank.solve(&[question]), [None]);
    }

    #[test]
    fn blanks_reject_order_conflicts_and_never_share_multi_answers() {
        let bank = Bank::parse(
            "乱序=>[填空] 乙|甲\n乱序=>[填空] 甲|乙\n\
             混用=>甲|乙\n混用=>[填空] 甲|乙\n多选=>乙|甲\n填空=>[填空] 乙|甲\n\
             1+2=>[填空] 3|3\n大小写=>[填空] True|B\n大小写=>[填空] true|B",
        )
        .unwrap();
        for stem in ["乱序", "混用", "多选", "1+2", "2+2", "大小写"] {
            let question = json!({
                "stem":stem, "kind":"blanks", "options":[], "slots":["第1空","第2空"]
            });
            assert_eq!(bank.solve(&[question]), [None]);
        }
        for stem in ["乱序", "混用", "填空"] {
            check(&bank, stem, "multi", &["甲", "乙"], &[]);
        }
        check(&bank, "填空", "multi", &["[填空] 乙", "甲"], &[]);
        check(&bank, "多选", "multi", &["甲", "乙"], &["甲", "乙"]);
        check(&bank, "2+2", "text", &[], &["4"]);
    }

    #[test]
    fn exact_match_preserves_case_sign_spaces_and_page_order() {
        let bank = Bank::parse("X -1=>Ab\n多选\t乙|甲\n多选=>甲|乙\n字母=>A").unwrap();
        check(&bank, " X -1 ", "single", &["ab", " Ab "], &[" Ab "]);
        check(&bank, "X -1", "text", &[], &["Ab"]);
        for stem in ["x -1", "X 1", "X  -1", "X -10"] {
            check(&bank, stem, "text", &[], &[]);
        }
        check(&bank, "字母", "single", &["A. 甲", "B. 乙"], &[]);
        check(&bank, "多选", "multi", &["甲", "丙", "乙"], &["甲", "乙"]);
        check(&bank, "多选", "multi", &["乙", "甲", "丙"], &["乙", "甲"]);
        check(&bank, "多选", "multi", &["甲", "丙"], &[]);
    }

    #[test]
    fn normalizes_only_unambiguous_judgments() {
        let bank = Bank::parse("判断=>是\n判断=>对\n反例=>非\n词=>错").unwrap();
        check(&bank, "判断", "single", &["错误", " 正确 "], &[" 正确 "]);
        check(&bank, "反例", "single", &["对", "错"], &["错"]);
        check(&bank, "词", "single", &["否", "是"], &["否"]);
        check(&bank, "词", "single", &["否", "其他"], &[]);
        check(&bank, "判断", "single", &["对", "是", "非"], &[]);
        check(&bank, "判断", "text", &[], &[]);
        check(&bank, "词", "text", &[], &["错"]);
    }

    #[test]
    fn judgment_pairs_accept_aliases_and_return_original_options() {
        let bank = Bank::parse(
            "正=>正确\n正=>√\n正=>✓\n正=>TrUe\n反=>非\n反=>×\n反=>✗\n反=>FALSE\n冲突=>√\n冲突=>✗",
        )
        .unwrap();
        for (yes, no) in [(" √ ", "×"), ("✓", "✗"), ("TRUE", " fAlSe "), ("是", "否")] {
            check(&bank, "正", "single", &[no, yes], &[yes]);
            check(&bank, "反", "single", &[yes, no], &[no]);
            check(&bank, "冲突", "single", &[yes, no], &[]);
        }
    }

    #[test]
    fn ambiguous_or_ordinary_options_do_not_gain_judgment_aliases() {
        let bank = Bank::parse("正=>是\n符号=>×\n词=>true\n多=>是|否").unwrap();
        for options in [
            &["√", "✗"][..],
            &["✓", "×"],
            &["true", "否"],
            &["true", "TRUE"],
            &["√", "×", "正确"],
            &["✓", "其他"],
        ] {
            check(&bank, "正", "single", options, &[]);
        }
        check(&bank, "词", "single", &["true", "TRUE"], &[]);
        check(&bank, "词", "single", &["TRUE", "其他"], &[]);
        check(&bank, "词", "single", &["true", "其他"], &["true"]);
        check(&bank, "符号", "single", &["×", "÷"], &["×"]);
        check(&bank, "词", "text", &[], &["true"]);
        check(&bank, "多", "multi", &["√", "×"], &[]);
    }

    #[test]
    fn rejects_conflicts_duplicates_and_kind_mismatches() {
        let bank = Bank::parse("甲=>红\n甲=>蓝\n乙=>红\n丙=>红|蓝\n丁=>红|红").unwrap();
        assert_eq!(bank.search("甲").len(), 2);
        check(&bank, "甲", "single", &["红", "白"], &[]);
        check(&bank, "乙", "single", &["红", "白", " 白 "], &[]);
        check(&bank, "乙", "single", &["红", ""], &[]);
        check(&bank, "乙", "single", &["红"], &[]);
        check(&bank, "乙", "multi", &["红", "蓝"], &[]);
        check(&bank, "乙", "text", &["红"], &[]);
        check(&bank, "丙", "text", &[], &[]);
        check(&bank, "丙", "single", &["蓝", "红"], &[]);
        check(&bank, "丁", "multi", &["红", "蓝"], &[]);
    }

    #[test]
    fn malformed_questions_keep_their_positions() {
        let bank = Bank::parse("").unwrap();
        let questions = [
            json!(null),
            json!({"stem":"1+1","kind":"text","options":[]}),
            json!({"stem":"1+1","kind":"text"}),
            json!({"stem":"1+1","kind":"single","options":["2", 3]}),
            json!({"stem":"1+1","kind":"other","options":["2", "3"]}),
            json!({"stem":"1+1","kind":"single","options":["3", "2"]}),
        ];
        let hit = Some(vec!["2".to_owned()]);
        assert_eq!(
            bank.solve(&questions),
            [None, hit.clone(), None, None, None, hit]
        );
    }

    #[test]
    fn checked_integer_arithmetic_requires_a_complete_exact_expression() {
        for (stem, expected) in [
            ("-3 + 2 × 5 = ？", Some(7)),
            ("(2-8)÷3", Some(-2)),
            ("18/3/2", Some(3)),
            ("0-4*2=?", Some(-8)),
            ("42", None),
            ("题号1+2", None),
            ("1+2=3", None),
            ("(1+2", None),
            ("1 2+3", None),
            ("1.0+2", None),
            ("5/2*2", None),
            ("1/0", None),
            ("9223372036854775807+1", None),
            ("-9223372036854775808-1", None),
            ("9223372036854775807*2", None),
            ("-9223372036854775808/-1", None),
        ] {
            assert_eq!(arithmetic(stem), expected);
        }
        assert_eq!(arithmetic(&"(".repeat(129)), None);
    }

    #[test]
    fn arithmetic_cannot_override_a_disagreement() {
        let bank = Bank::parse("2-5=>3\n2*3=>6\n3+4=>7\n3+4=>8").unwrap();
        check(&bank, "2-5", "single", &["3", "-3"], &[]);
        check(&bank, "2*3", "single", &[" 6 ", "5"], &[" 6 "]);
        check(&bank, "3+4", "text", &[], &[]);
        check(&bank, "2-4", "single", &["2", "-2"], &["-2"]);
        check(&bank, "2-4", "single", &["2", "A. -2"], &[]);
    }
}
