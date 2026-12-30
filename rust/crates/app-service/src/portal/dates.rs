use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, Timelike, Utc};
use study_task_domain::DeadlineKind;

pub fn times(
    begin: &str,
    deadline: &str,
) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>, DeadlineKind) {
    let start = instant(&field(begin, &["开始", "开放", "起始"]));
    let end = field(
        deadline,
        &[
            "提交截止",
            "作业截止",
            "截止至",
            "截止",
            "截至",
            "结束",
            "到期",
        ],
    );
    if matches!(
        end.as_str(),
        "无" | "不限"
            | "无期限"
            | "无限期"
            | "永久有效"
            | "无截止"
            | "无截止时间"
            | "无截止日期"
            | "不设截止时间"
            | "没有截止时间"
    ) {
        return (start, None, DeadlineKind::None);
    }
    match instant(&end) {
        // 两个明确时刻互相矛盾时，不能判断哪一个可信。
        Some(due) if start.is_some_and(|at| at > due) => (None, None, DeadlineKind::Unknown),
        Some(due) => (start, Some(due), DeadlineKind::Known),
        None => (start, None, DeadlineKind::Unknown),
    }
}

// 只剥离本字段的标签，避免从范围、倒计时或其他说明中截取日期。
fn field(raw: &str, labels: &[&str]) -> String {
    let text: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '−' => '-',
            _ => c,
        })
        .collect();
    let Some(rest) = labels.iter().find_map(|&label| text.strip_prefix(label)) else {
        return text;
    };
    let rest = rest.trim_start();
    let value = rest
        .strip_prefix("时间")
        .or_else(|| rest.strip_prefix("日期"))
        .unwrap_or(rest)
        .trim_start();
    value
        .strip_prefix(':')
        .unwrap_or(value)
        .trim_start()
        .to_owned()
}

fn instant(raw: &str) -> Option<DateTime<Utc>> {
    let beijing = raw.strip_prefix("北京时间");
    let raw = beijing.unwrap_or(raw).trim_start();
    let (year, rest) = raw.split_at_checked(4)?;
    if !year.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let separator = rest.trim_start().chars().next()?;
    let format = match separator {
        '年' => "%Y 年 %m 月 %d 日",
        '-' => "%Y-%m-%d",
        '/' => "%Y/%m/%d",
        '.' => "%Y.%m.%d",
        _ => return None,
    };
    let (date, tail) = NaiveDate::parse_and_remainder(raw, format).ok()?;
    let clock = match tail.strip_prefix(['T', 't']) {
        Some(clock) => clock,
        None if separator == '年' || tail.starts_with(char::is_whitespace) => tail.trim_start(),
        None => return None,
    };
    let (time, suffix) = [
        "%H:%M:%S%.f",
        "%H:%M",
        "%H 时 %M 分 %S 秒",
        "%H 时 %M 分",
        "%H 点 %M 分 %S 秒",
        "%H 点 %M 分",
    ]
    .iter()
    .find_map(|fmt| NaiveTime::parse_and_remainder(clock, fmt).ok())?;
    let zone = offset(suffix.trim())?;
    if beijing.is_some() && zone.local_minus_utc() != 8 * 3600 {
        return None;
    }
    let utc = date
        .and_time(time)
        .and_local_timezone(zone)
        .single()?
        .to_utc();
    // 与任务校验和时间线一致，排除越界日期及 chrono 允许的闰秒。
    (time.nanosecond() < 1_000_000_000
        && (-62_135_510_400_000..253_402_214_400_000).contains(&utc.timestamp_millis()))
    .then_some(utc)
}

fn offset(zone: &str) -> Option<FixedOffset> {
    let sign = match zone {
        "" | "北京时间" | "(北京时间)" => return FixedOffset::east_opt(8 * 3600),
        "Z" | "z" | "UTC" => return FixedOffset::east_opt(0),
        s if s.starts_with('+') => 1,
        s if s.starts_with('-') => -1,
        _ => return None,
    };
    // ISO ±HH:MM 或 ±HHMM。不能把无效的偏移量当成本地时间。
    let (hours, rest) = zone[1..].split_at_checked(2)?;
    let minutes = rest.strip_prefix(':').unwrap_or(rest);
    if minutes.len() != 2
        || !hours
            .bytes()
            .chain(minutes.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let minutes = minutes.parse::<i32>().ok()?;
    let total = hours.parse::<i32>().ok()? * 60 + minutes;
    if minutes >= 60 || total > 14 * 60 {
        return None;
    }
    FixedOffset::east_opt(sign * total * 60)
}

#[cfg(test)]
mod tests {
    use super::{DateTime, DeadlineKind, Utc, times};

    fn utc(value: &str) -> DateTime<Utc> {
        value.parse().unwrap()
    }

    #[test]
    fn visible_dates_use_china_time_unless_offset_is_given() {
        for (raw, expected) in [
            (
                "截止时间：２０２８年２月２９日　８：０５",
                "2028-02-29T00:05:00Z",
            ),
            ("结束日期: 2027年1月1日0时03分09秒", "2026-12-31T16:03:09Z"),
            ("提交截止：2026年 6 月 1 日 9点05分", "2026-06-01T01:05:00Z"),
            ("2026/6/1 08:00（北京时间）", "2026-06-01T00:00:00Z"),
            ("北京时间 2026.6.1 09:00:03", "2026-06-01T01:00:03Z"),
            ("2026-06-01 00:00", "2026-05-31T16:00:00Z"),
            ("2026-06-01T00:00:01.123Z", "2026-06-01T00:00:01.123Z"),
            ("2026-06-01T08:15:00+05:30", "2026-06-01T02:45:00Z"),
            (
                "２０２６－０６－０１Ｔ２３：００－０４００",
                "2026-06-02T03:00:00Z",
            ),
        ] {
            assert_eq!(
                times("", raw),
                (None, Some(utc(expected)), DeadlineKind::Known)
            );
        }
    }

    #[test]
    fn no_deadline_requires_an_explicit_statement() {
        let begin = "开放时间：2026年6月1日8时00分";
        let start = Some(utc("2026-06-01T00:00:00Z"));
        for raw in ["无截止时间", "截止时间：无", "截止日期: 不限", "永久有效"]
        {
            assert_eq!(times(begin, raw), (start, None, DeadlineKind::None));
        }
        for raw in ["", "--", "暂无", "待定", "无截止时间（待确认）", "剩余2天"] {
            assert_eq!(times(begin, raw), (start, None, DeadlineKind::Unknown));
        }
    }

    #[test]
    fn incomplete_invalid_or_mixed_fields_do_not_create_deadlines() {
        for raw in [
            "明天 09:30",
            "6月1日 09:30",
            "26-06-01 09:30",
            "2026-06-01",
            "2026年6月1日",
            "2026-02-29 10:00",
            "2026-04-31 10:00",
            "2026-06-01 24:00",
            "2026-06-01 10:60",
            "2026-06-01 23:59:60",
            "2026-06-01T08:00:00+08:60",
            "2026-06-01T08:00:00+25:00",
            "2026-06-01T08:00:00+08:",
            "2026-06-01 08:00 PST",
            "北京时间 2026-06-01 08:00Z",
            "开始时间：2026-06-01 10:00",
            "2026-06-01 10:00 至 2026-06-02 10:00",
        ] {
            assert_eq!(times("", raw), (None, None, DeadlineKind::Unknown));
        }
    }

    #[test]
    fn compare_instants_after_applying_each_offset() {
        let start = "开始时间：2026-06-01 08:00";
        let at = utc("2026-06-01T00:00:00Z");
        let end = "2026-05-31T20:00:00-04:00";
        assert_eq!(times(start, end), (Some(at), Some(at), DeadlineKind::Known));
        assert_eq!(times("昨天", end), (None, Some(at), DeadlineKind::Known));
        assert_eq!(
            times(start, "2026-06-01T09:00:00+10:00"),
            (None, None, DeadlineKind::Unknown)
        );
    }
}
