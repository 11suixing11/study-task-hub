use super::bank::Bank;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, PartialEq)]
pub(super) struct Gap {
    pub number: usize,
    pub question: Value,
}

// 在拼接前限制分配，最终的字节数、行数和格式仍由 Bank::parse 校验。
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 8192;
const BLANKS: &str = "[填空]";

fn unsafe_field(text: &str) -> bool {
    text.contains("=>")
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'))
}

fn answer(question: &Value, raw: &str) -> Result<String, &'static str> {
    let parts: Vec<_> = raw.split('|').map(str::trim).collect();
    if parts.iter().any(|s| s.is_empty() || s.starts_with(BLANKS)) {
        return Err("请逐项填写纯答案，不要留空或添加题型前缀");
    }
    if question["kind"] == "blanks" {
        // 空位数量和次序由 Bank::solve 对照原题复核。
        return Ok(format!("{BLANKS} {}", parts.join(" | ")));
    }

    // 选项本身带竖线时，无法确定用户输入的是一个选项还是多个选项。
    if question["kind"] == "multi"
        && question["options"].as_array().is_some_and(|options| {
            options
                .iter()
                .filter_map(Value::as_str)
                .any(|s| s.contains('|'))
        })
    {
        return Err("选项含有答案分隔符，无法补充");
    }
    Ok(parts.join(" | "))
}

// search 是有上限的子串搜索，solve 未命中也可能源于原答案冲突。
// 按 parse 的两种行格式一次检查全部待补题干，包括旧答案不匹配的行。
fn contains_stem(draft: &str, stems: &HashSet<&str>) -> bool {
    draft
        .strip_prefix('\u{feff}')
        .unwrap_or(draft)
        .lines()
        .filter_map(|line| line.split_once('\t').or_else(|| line.split_once("=>")))
        .any(|(stem, _)| stems.contains(stem.trim()))
}

pub(super) fn extend_draft(
    draft: &str,
    gaps: &[Gap],
    typed: &[String],
) -> Result<String, &'static str> {
    if gaps.len() != typed.len() {
        return Err("补充行数与缺题列表不符，请重新预览");
    }
    if draft.len() > MAX_BYTES {
        return Err("题库超过 2 MiB");
    }

    let mut added = String::new();
    let mut numbers = HashSet::new();
    let mut stems = HashSet::new();
    let mut questions = Vec::new();
    for (gap, raw) in gaps.iter().zip(typed) {
        // 先检查再 trim，不能把换行或制表符当作未填写。
        if raw.len() > MAX_LINE_BYTES || unsafe_field(raw) {
            return Err("补充答案过长或含有非法分隔符");
        }
        if raw.trim().is_empty() {
            continue;
        }
        let stem = gap.question["stem"].as_str().ok_or("题干缺失")?;
        if stem.len() > MAX_LINE_BYTES || unsafe_field(stem) || stem.contains('|') {
            return Err("题干过长或含有非法分隔符");
        }
        let stem = stem.trim();
        if gap.number == 0 || !numbers.insert(gap.number) {
            return Err("题号无效或重复，请重新预览");
        }
        if stem.is_empty() || !stems.insert(stem) {
            return Err("题干缺失或重复，请重新预览");
        }
        let value = answer(&gap.question, raw)?;
        if !added.is_empty() || (!draft.is_empty() && !draft.ends_with('\n')) {
            added.push('\n');
        }
        added.push_str(stem);
        added.push_str(" => ");
        added.push_str(&value);
        if draft.len() + added.len() > MAX_BYTES {
            return Err("补充后题库超过 2 MiB");
        }
        questions.push(gap.question.clone());
    }
    if questions.is_empty() {
        return Err("请至少补充一道题");
    }
    // 即使题库为空，算式也可能已经命中。
    if contains_stem(draft, &stems)
        || Bank::default()
            .solve(&questions)
            .iter()
            .any(Option::is_some)
    {
        return Err("题库已含相同题干或题目已有匹配，请核对后重新预览");
    }
    let candidate = [draft, added.as_str()].concat();
    let bank = Bank::parse(&candidate)?;
    if bank.solve(&questions).iter().any(Option::is_none) {
        return Err("补充答案与题型或选项不符，请核对");
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(number: usize, stem: &str) -> Gap {
        Gap {
            number,
            question: json!({"stem":stem,"kind":"text","options":[]}),
        }
    }

    fn blanks(number: usize, count: usize) -> Gap {
        let slots: Vec<_> = (1..=count).map(|i| format!("第{i}空")).collect();
        Gap {
            number,
            question: json!({"stem":"顺序题","kind":"blanks","options":[],"slots":slots}),
        }
    }

    fn extend(draft: &str, gaps: &[Gap], answers: &[&str]) -> Result<String, &'static str> {
        let typed: Vec<_> = answers.iter().map(|s| s.to_string()).collect();
        extend_draft(draft, gaps, &typed)
    }

    #[test]
    fn preserves_draft_and_appends_only_filled_rows_in_order() {
        let draft = "\u{feff}短题的干扰项\t旧值\r\n另一题 => 旧值  ";
        let gaps = [
            text(2, " 短题 "),
            text(4, "略过"),
            Gap {
                number: 6,
                question: json!({"stem":"多选","kind":"multi","options":["甲","乙","丙"]}),
            },
            blanks(8, 2),
        ];
        let result = extend(draft, &gaps, &[" 新值 ", "　 ", "丙| 甲 ", " 乙|甲 "]).unwrap();
        let added = "短题 => 新值\n多选 => 丙 | 甲\n顺序题 => [填空] 乙 | 甲";
        assert!(result == format!("{draft}\n{added}"));
        let bank = Bank::parse(&result).unwrap();
        let solved = bank.solve(&gaps.map(|gap| gap.question));
        assert!(solved[1].is_none());
        assert!(solved[2].as_deref().unwrap() == ["甲", "丙"]);
        assert!(solved[3].as_deref().unwrap() == ["乙", "甲"]);
    }

    #[test]
    fn blanks_allow_repeats_but_require_exact_numbered_slots() {
        let repeated = ["同"; 12].join("|");
        assert!(extend("", &[blanks(1, 12)], &[&repeated]).is_ok());
        for n in [1, 13] {
            let raw = vec!["值"; n].join("|");
            assert!(extend("", &[blanks(1, n)], &[&raw]).is_err());
        }
        let mut gaps = [blanks(1, 2)];
        for raw in ["一", "一|二|三", "[填空] 一|二", "一|[填空] 二"] {
            assert!(extend("", &gaps, &[raw]).is_err());
        }
        gaps[0].question["slots"] = json!(["第2空", "第1空"]);
        assert!(extend("", &gaps, &["一|二"]).is_err());
    }

    #[test]
    fn existing_stem_always_blocks_even_beyond_search_limit() {
        let gaps = [Gap {
            number: 3,
            question: json!({"stem":"题","kind":"single","options":["甲","乙"]}),
        }];
        // 相同答案仍能被 solve 命中，必须靠完整题干检查拒绝重复追加。
        let late = format!("{} 题 => 甲", "题外=>甲\n".repeat(21));
        for draft in [
            "题=>甲",
            "题=>乙",
            "\u{feff} 题 \t甲\r\n",
            "\u{feff} 题 \t无此选项\r\n",
            "题=>甲\n题=>乙",
            "题=>[填空] 甲 | 乙",
            &late,
        ] {
            assert!(extend(draft, &gaps, &["甲"]).is_err());
        }
        assert!(extend("其他=>题\n", &gaps, &["甲"]).unwrap() == "其他=>题\n题 => 甲");
        assert!(extend("", &gaps, &["丙"]).is_err());
    }

    #[test]
    fn refuses_injected_rows_and_ambiguous_separators_before_trimming() {
        for value in [
            "\n",
            "\t",
            "\r值",
            "值\n",
            "值\t",
            "值=>值",
            "值\u{2028}值",
            "\u{feff}值",
        ] {
            assert!(extend("", &[text(1, value)], &["答案"]).is_err());
            assert!(extend("", &[text(1, "题")], &[value]).is_err());
        }
        for value in ["值|值", "[填空] 值", "[填空] 甲|乙"] {
            assert!(extend("", &[text(1, "题")], &[value]).is_err());
        }
        assert!(extend("", &[text(1, "题|题")], &["值"]).is_err());
        for value in ["|甲", "甲|", "甲||乙", "甲|　|乙"] {
            assert!(extend("", &[blanks(1, 2)], &[value]).is_err());
        }
    }

    #[test]
    fn fails_whole_batch_on_mismatch_duplicate_or_missing_entries() {
        let mut gaps = [
            text(1, "第一题"),
            Gap {
                number: 2,
                question: json!({"stem":"第二题","kind":"multi","options":["甲","乙","丙"]}),
            },
        ];
        for answers in [
            &["值"][..],
            &["", " "],
            &["值", "\t"],
            &["值", "\n"],
            &["值", "甲|乙", "多余"],
            &["值", "甲|丁"],
            &["值", "甲|甲"],
            &["值", "甲"],
            &["值", "[填空] 甲|乙"],
        ] {
            assert!(extend("", &gaps, answers).is_err());
        }
        gaps[1].question["options"] = json!(["甲|乙", "甲", "乙"]);
        assert!(extend("", &gaps, &["值", "甲|乙"]).is_err());
        for other in [text(2, " 第一题 "), text(1, "另一题"), text(0, "另一题")] {
            gaps[1] = other;
            assert!(extend("", &gaps, &["值", "值"]).is_err());
        }
        assert!(extend("", &[], &[]).is_err());
        assert!(extend("坏行", &[text(1, "题")], &["值"]).is_err());
        assert!(extend("", &[text(1, "2+3")], &["5"]).is_err());
        assert!(extend("", &[text(1, "2+3")], &["6"]).is_err());
    }

    #[test]
    fn enforces_limits_on_the_combined_utf8_draft() {
        let gaps = [text(1, "s")];
        let mut draft = format!("{}\n", " ".repeat(4095)).repeat(512);
        draft.truncate(MAX_BYTES - "\ns => 值".len());
        assert_eq!(extend(&draft, &gaps, &["值"]).unwrap().len(), MAX_BYTES);
        assert!(extend(&draft, &gaps, &["值a"]).is_err());
        let line = "a".repeat(MAX_LINE_BYTES - "s => ".len());
        assert!(extend("", &gaps, &[&line]).is_ok());
        assert!(extend("", &gaps, &[&format!("{line}a")]).is_err());
        assert!(extend(&"x=>y\n".repeat(20_000), &gaps, &["值"]).is_err());
    }
}
