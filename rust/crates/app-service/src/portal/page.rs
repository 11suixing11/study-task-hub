use super::{Course, Page, Row};
use serde_json::Value;
use std::collections::BTreeSet;
use url::Url;

const INVALID: &str = "页面结构未知或列表不完整";
const LIMIT: &str = "页面列表超过上限";
const CONFLICT: &str = "页面链接重复或列表信息冲突";

fn list(value: &Value, max: usize) -> Result<&[Value], &'static str> {
    let items = value.as_array().ok_or(INVALID)?;
    // 重复行也占用页面配额，先检查原始长度。
    if items.len() > max {
        return Err(LIMIT);
    }
    Ok(items)
}

fn text(value: &Value, max: usize) -> Result<&str, &'static str> {
    let s = value.as_str().ok_or(INVALID)?;
    if s.encode_utf16().nth(max).is_some() || s.chars().any(char::is_control) {
        return Err(INVALID);
    }
    Ok(s)
}

fn label(value: &Value, max: usize) -> Result<String, &'static str> {
    let s = text(value, max)?.trim();
    if s.is_empty() {
        return Err(INVALID);
    }
    Ok(s.to_owned())
}

fn link(
    id: &str,
    value: &Value,
    browse: bool,
    seen: &mut BTreeSet<Url>,
) -> Result<String, &'static str> {
    let url = value.as_str().ok_or(INVALID)?;
    if url.len() > 4096 || !super::allowed(id, url) || (browse && !super::browse(id, url)) {
        return Err("页面链接无效或超出平台范围");
    }
    // 与扫描端一致，同一地址不能重复出现或兼作翻页、分区和列表项。
    if !seen.insert(Url::parse(url).map_err(|_| INVALID)?) {
        return Err(CONFLICT);
    }
    Ok(url.to_owned())
}

pub fn decode(id: &str, mode: &str, raw: Value) -> Result<Page, &'static str> {
    super::home(id).ok_or("未知平台")?;
    let (courses, field_count) = match mode {
        "courses" => (true, 2),
        "tasks" => (false, 5),
        _ => return Err("未知列表类型"),
    };
    match raw["status"].as_str() {
        Some("ok") => {}
        Some("login") => return Err("需要重新登录"),
        Some("blocked") => return Err("页面访问受限"),
        Some("pending") => return Err("页面仍在加载"),
        Some("limit") => return Err(LIMIT),
        _ => return Err(INVALID),
    }
    if raw
        .as_object()
        .ok_or(INVALID)?
        .keys()
        .any(|k| !matches!(k.as_str(), "status" | "rows" | "next" | "sections"))
    {
        return Err(INVALID);
    }

    let rows = list(&raw["rows"], 500)?;
    let mut page = Page::default();
    let mut seen = BTreeSet::new();
    if let Some(next) = raw.get("next").filter(|v| v.as_str() != Some("")) {
        page.next = link(id, next, true, &mut seen)?;
    }
    if let Some(sections) = raw.get("sections") {
        let sections = list(sections, 12)?;
        if courses && !sections.is_empty() {
            return Err(INVALID);
        }
        for section in sections {
            page.sections.push(link(id, section, true, &mut seen)?);
        }
    }
    if rows.is_empty() && page.sections.is_empty() && !page.next.is_empty() {
        return Err(INVALID);
    }

    for item in rows {
        if item.as_object().ok_or(INVALID)?.len() != field_count {
            return Err(INVALID);
        }
        let url = link(id, &item["url"], courses, &mut seen)?;
        if courses {
            page.courses.push(Course {
                key: super::key(id, "course", &url),
                name: label(&item["name"], 200)?,
                url,
            });
        } else {
            page.rows.push(Row {
                title: label(&item["title"], 300)?,
                url,
                state: text(&item["state"], 128)?.to_owned(),
                begin: text(&item["begin"], 128)?.to_owned(),
                deadline: text(&item["deadline"], 128)?.to_owned(),
            });
        }
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::super::{home, key};
    use super::{CONFLICT, INVALID, LIMIT, decode};
    use serde_json::{Value, json};

    const ID: &str = "chaoxing";

    fn course() -> Value {
        json!({"name": "示例课程", "url": home(ID).unwrap()})
    }

    fn task() -> Value {
        json!({
            "title": "示例任务", "url": home(ID).unwrap(), "state": "未完成",
            "begin": "", "deadline": "2030-01-02 10:00"
        })
    }

    fn page(rows: Vec<Value>) -> Value {
        json!({"status": "ok", "rows": rows, "next": "", "sections": []})
    }

    #[test]
    fn only_explicit_success_with_an_array_can_be_empty() {
        let empty = page(vec![]);
        assert!(decode(ID, "courses", empty.clone()).is_ok());
        assert!(decode(ID, "tasks", json!({"status":"ok","rows":[]})).is_ok());
        assert!(decode("missing", "tasks", empty.clone()).is_err());
        assert!(decode(ID, "other", empty).is_err());
        for raw in [
            Value::Null,
            json!([]),
            json!({"rows":[]}),
            json!({"status":"ok"}),
            json!({"status":"ok","rows":null}),
            json!({"status":"ok","rows":{}}),
            json!({"status":"ok","rows":[],"partial":true}),
            json!({"status":"ok","rows":[],"next":null}),
            json!({"status":"ok","rows":[],"sections":""}),
        ] {
            assert_eq!(decode(ID, "tasks", raw).err(), Some(INVALID));
        }
        for (status, error) in [
            ("login", "需要重新登录"),
            ("blocked", "页面访问受限"),
            ("pending", "页面仍在加载"),
            ("limit", LIMIT),
            ("unknown", INVALID),
            ("other", INVALID),
        ] {
            let raw = json!({"status":status,"rows":[]});
            assert_eq!(decode(ID, "courses", raw).err(), Some(error));
        }
    }

    #[test]
    fn course_key_and_raw_row_limit() {
        let result = decode(ID, "courses", page(vec![course()])).unwrap();
        assert_eq!(result.courses.len(), 1);
        assert!(result.rows.is_empty());
        let first = &result.courses[0];
        assert!(first.url == home(ID).unwrap());
        assert!(first.key == key(ID, "course", &first.url));
        let repeated = page(vec![course(); 500]);
        assert_eq!(decode(ID, "courses", repeated).err(), Some(CONFLICT));
        let too_many = page(vec![course(); 501]);
        assert_eq!(decode(ID, "courses", too_many).err(), Some(LIMIT));
        let mut changed = course();
        changed["name"] = json!("另一个名称");
        let conflict = page(vec![course(), changed]);
        assert_eq!(decode(ID, "courses", conflict).err(), Some(CONFLICT));
    }

    #[test]
    fn tasks_preserve_metadata_and_reject_duplicates_and_conflicts() {
        let result = decode(ID, "tasks", page(vec![task()])).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert!(result.courses.is_empty());
        let row = &result.rows[0];
        assert_eq!(row.state, "未完成");
        assert!(row.begin.is_empty());
        assert_eq!(row.deadline, "2030-01-02 10:00");
        let repeated = page(vec![task(), task()]);
        assert_eq!(decode(ID, "tasks", repeated).err(), Some(CONFLICT));
        for field in ["title", "state", "begin", "deadline"] {
            let mut changed = task();
            changed[field] = json!("变更");
            let raw = page(vec![task(), changed]);
            assert_eq!(decode(ID, "tasks", raw).err(), Some(CONFLICT));
        }
    }

    #[test]
    fn malformed_rows_fail_the_whole_page() {
        assert!(decode(ID, "courses", page(vec![task()])).is_err());
        assert!(decode(ID, "tasks", page(vec![course()])).is_err());
        for (mode, valid) in [("courses", course()), ("tasks", task())] {
            for field in valid.as_object().unwrap().keys() {
                let mut broken = valid.clone();
                broken.as_object_mut().unwrap().remove(field).unwrap();
                assert!(decode(ID, mode, page(vec![valid.clone(), broken.clone()])).is_err());
                broken[field.as_str()] = json!(123);
                assert!(decode(ID, mode, page(vec![broken])).is_err());
            }
            let mut extra = valid;
            extra["unexpected"] = json!("");
            assert!(decode(ID, mode, page(vec![extra])).is_err());
        }
    }

    #[test]
    fn text_limits_count_utf16_units_and_reject_controls() {
        let mut row = task();
        row["title"] = json!("𠀀".repeat(150));
        assert!(decode(ID, "tasks", page(vec![row])).is_ok());
        let limits = [
            ("title", 301),
            ("state", 129),
            ("begin", 129),
            ("deadline", 129),
        ];
        for (field, size) in limits {
            let mut row = task();
            row[field] = json!("字".repeat(size));
            assert!(decode(ID, "tasks", page(vec![row])).is_err());
        }
        for name in ["　".to_owned(), "示\n例".to_owned(), "𠀀".repeat(101)] {
            let mut row = course();
            row["name"] = json!(name);
            assert!(decode(ID, "courses", page(vec![row])).is_err());
        }
    }

    #[test]
    fn navigation_and_rows_must_stay_on_the_selected_site() {
        let url = home(ID).unwrap();
        let mut raw = page(vec![]);
        raw["sections"] = json!([url]);
        assert!(decode(ID, "courses", raw.clone()).is_err());
        let result = decode(ID, "tasks", raw.clone()).unwrap();
        assert_eq!(result.sections.len(), 1);
        assert!(result.sections[0] == url);
        raw["sections"] = json!([url, url]);
        assert_eq!(decode(ID, "tasks", raw.clone()).err(), Some(CONFLICT));
        raw["sections"] = json!(vec![url; 13]);
        assert_eq!(decode(ID, "tasks", raw).err(), Some(LIMIT));

        let mut empty = page(vec![]);
        empty["next"] = json!(url);
        assert_eq!(decode(ID, "tasks", empty).err(), Some(INVALID));
        let mut overlap = page(vec![task()]);
        overlap["next"] = json!(url);
        assert_eq!(decode(ID, "tasks", overlap).err(), Some(CONFLICT));

        let long = format!("{url}{}", "a".repeat(4096));
        for bad in [home("mooc").unwrap(), "/relative", long.as_str()] {
            for (mode, mut row) in [("courses", course()), ("tasks", task())] {
                row["url"] = json!(bad);
                assert!(decode(ID, mode, page(vec![row])).is_err());
            }
            let mut raw = page(vec![task()]);
            raw["next"] = json!(bad);
            assert!(decode(ID, "tasks", raw).is_err());
            let mut raw = page(vec![]);
            raw["sections"] = json!([url, bad]);
            assert!(decode(ID, "tasks", raw).is_err());
        }
    }
}
