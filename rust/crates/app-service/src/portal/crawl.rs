use super::{Course, Page, Row, browse, decode, home, key};
use serde_json::Value;
use std::collections::BTreeMap;
use url::{Position, Url, form_urlencoded};

const MAX_PAGES: usize = 30;
const INVALID: &str = "列表链接无效或归属不符";
const LIMIT: &str = "列表页数或条目数超过上限";
const CONFLICT: &str = "同一课程或任务的列表信息冲突";

// 翻页、分区和跟踪参数可变，其他字段（含课程、班级、学期）必须一致。
fn scope(part: &str, tasks: bool) -> (&str, Vec<(String, String)>) {
    let (path, query) = part.split_once('?').unwrap_or((part, ""));
    let mut fixed = Vec::new();
    let mut identified = false;
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        let field = name.to_ascii_lowercase().replace(['_', '-'], "");
        let paging = matches!(
            field.as_str(),
            "p" | "page"
                | "pageno"
                | "pagenum"
                | "pageindex"
                | "pagesize"
                | "offset"
                | "limit"
                | "cursor"
        );
        let section = matches!(
            field.as_str(),
            "section" | "sectionid" | "chapter" | "chapterid" | "tab" | "view" | "type"
        );
        let tracking =
            matches!(field.as_str(), "" | "spm" | "gclid" | "fbclid") || field.starts_with("utm");
        if paging || tracking || tasks && section {
            continue;
        }
        identified |= matches!(
            field.as_str(),
            "course" | "courseid" | "coursekey" | "class" | "classid" | "clazzid" | "classroomid"
        );
        fixed.push((name.into_owned(), value.into_owned()));
    }
    fixed.sort_unstable();
    let path = route(path, tasks);
    // 入口和列表路由可能不同。仅在查询参数明确标识课程或班级时合并通用入口。
    let entry = matches!(
        path,
        "/course"
            | "/class"
            | "/classroom"
            | "/visit/stucoursemiddle"
            | "/mooc-ans/mycourse/studentcourse"
    );
    let anchor = if tasks && identified && entry {
        ""
    } else {
        path
    };
    (anchor, fixed)
}

fn route(path: &str, tasks: bool) -> &str {
    let mut path = path.trim_end_matches('/');
    // 只剥离完整的列表后缀，避免把编号 1 与 10 当作同一门课。
    while let Some((base, last)) = path.rsplit_once('/') {
        if tasks
            && matches!(
                last,
                "tasks"
                    | "assignments"
                    | "section"
                    | "sections"
                    | "chapter"
                    | "chapters"
                    | "content"
                    | "overview"
                    | "tasklist"
                    | "worklist"
                    | "homeworklist"
                    | "examlist"
                    | "testlist"
                    | "list"
                    | "task"
                    | "assignment"
                    | "homework"
                    | "work"
                    | "exam"
                    | "test"
                    | "quiz"
            )
        {
            path = base;
            continue;
        }
        let Some((parent, kind)) = base.rsplit_once('/') else {
            break;
        };
        if (kind == "page" && last.parse::<usize>().is_ok())
            || (tasks && matches!(kind, "section" | "sections" | "chapter" | "chapters"))
        {
            path = parent;
        } else {
            break;
        }
    }
    path
}

fn same_list(root: &Url, link: &Url, tasks: bool) -> bool {
    let page = Position::BeforePath..Position::AfterQuery;
    root.origin() == link.origin()
        && scope(&root[page.clone()], tasks) == scope(&link[page], tasks)
        && scope(root.fragment().unwrap_or_default(), tasks)
            == scope(link.fragment().unwrap_or_default(), tasks)
}

fn list_url(id: &str, link: &str) -> Result<Url, &'static str> {
    if !browse(id, link) {
        return Err(INVALID);
    }
    Url::parse(link).map_err(|_| INVALID)
}

enum Visit {
    Reading,
    Complete,
}

// 所有分支共用页数上限。已完成的页面只读一次，指向遍历中祖先的链接视为循环。
fn visit(
    id: &str,
    url: &Url,
    visits: &mut BTreeMap<String, Visit>,
    read: &mut impl FnMut(&Url) -> Result<Vec<Url>, &'static str>,
) -> Result<(), &'static str> {
    let page_key = key(id, "course", url.as_str());
    match visits.get(&page_key) {
        Some(Visit::Complete) => return Ok(()),
        Some(Visit::Reading) => return Err("列表分页或章节循环"),
        None if visits.len() == MAX_PAGES => return Err(LIMIT),
        None => {}
    }
    visits.insert(page_key.clone(), Visit::Reading);
    for link in read(url)? {
        visit(id, &link, visits, read)?;
    }
    visits.insert(page_key, Visit::Complete);
    Ok(())
}

fn walk<T: Eq>(
    id: &str,
    start: &str,
    mode: &str,
    limit: usize,
    fetch: &mut impl FnMut(&str, &str) -> Result<Value, &'static str>,
    items: impl Fn(Page) -> Vec<T>,
    identity: impl Fn(&T) -> String,
) -> Result<Vec<T>, &'static str> {
    let root = list_url(id, start)?;
    let mut positions = BTreeMap::<String, usize>::new();
    let mut result = Vec::new();
    visit(id, &root, &mut BTreeMap::new(), &mut |url| {
        let page = decode(id, mode, fetch(url.as_str(), mode)?)?;
        let mut links = Vec::new();
        let next = (!page.next.is_empty()).then_some(&page.next);
        for link in next.into_iter().chain(&page.sections) {
            let target = list_url(id, link)?;
            if !same_list(&root, &target, mode == "tasks") {
                return Err(INVALID);
            }
            links.push(target);
        }
        for item in items(page) {
            let k = identity(&item);
            if let Some(&at) = positions.get(&k) {
                if result[at] != item {
                    return Err(CONFLICT);
                }
                continue;
            }
            if result.len() == limit {
                return Err(LIMIT);
            }
            positions.insert(k, result.len());
            result.push(item);
        }
        Ok(links)
    })?;
    Ok(result)
}

pub fn catalog(
    id: &str,
    fetch: &mut impl FnMut(&str, &str) -> Result<Value, &'static str>,
) -> Result<Vec<Course>, &'static str> {
    walk(
        id,
        home(id).ok_or("未知平台")?,
        "courses",
        500,
        fetch,
        |page| page.courses,
        |course| course.key.clone(),
    )
}

pub fn rows(
    id: &str,
    course: &Course,
    fetch: &mut impl FnMut(&str, &str) -> Result<Value, &'static str>,
) -> Result<Vec<Row>, &'static str> {
    if course.key != key(id, "course", &course.url) {
        return Err(INVALID);
    }
    walk(
        id,
        &course.url,
        "tasks",
        2000,
        fetch,
        |page| page.rows,
        |row| key(id, &course.key, &row.url),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "chaoxing";
    const COURSE: &str = "https://mooc1.chaoxing.com/course/101";

    fn course() -> Course {
        Course {
            key: key(ID, "course", COURSE),
            name: "示例课程".into(),
            url: COURSE.into(),
        }
    }

    fn task(n: usize) -> Value {
        json!({
            "title": format!("任务{n}"), "url": format!("https://mooc1.chaoxing.com/task/{n}"),
            "state": "未完成", "begin": "", "deadline": ""
        })
    }

    fn page_url(start: &str, n: usize) -> String {
        let mut url = Url::parse(start).unwrap();
        url.query_pairs_mut().append_pair("page", &n.to_string());
        url.into()
    }

    #[test]
    fn catalog_follows_next_once_and_rejects_changed_names() {
        let start = home(ID).unwrap();
        let next = page_url(start, 2);
        for changed in [false, true] {
            let mut calls = 0;
            let result = catalog(ID, &mut |url, mode| {
                calls += 1;
                assert_eq!(mode, "courses");
                let expected = if calls == 1 { start } else { next.as_str() };
                assert!(url == expected);
                let name = if changed && calls == 2 {
                    "另一课程"
                } else {
                    "示例课程"
                };
                Ok(json!({
                    "status": "ok", "rows": [{"name": name, "url": COURSE}],
                    "next": if calls == 1 { next.as_str() } else { "" }
                }))
            });
            assert_eq!(calls, 2);
            if changed {
                assert_eq!(result.err(), Some(CONFLICT));
            } else {
                assert!(result.unwrap() == [course()]);
            }
        }
    }

    #[test]
    fn shared_sections_and_rows_are_read_once_in_first_seen_order() {
        let section = format!("{COURSE}?section=1");
        let last = page_url(&section, 2);
        let alias = format!("{COURSE}?page=2&section=1");
        let mut calls = 0;
        let result = rows(ID, &course(), &mut |url, mode| {
            calls += 1;
            assert_eq!(mode, "tasks");
            if url == COURSE {
                Ok(json!({"status":"ok","rows":[],"sections":[section, alias]}))
            } else if url == section {
                Ok(json!({"status":"ok","rows":[task(2)],"next":last}))
            } else {
                assert!(url == last);
                Ok(json!({"status":"ok","rows":[task(2), task(1)]}))
            }
        })
        .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(result.len(), 2);
        assert!(result[0].title == "任务2" && result[1].title == "任务1");
    }

    #[test]
    fn failed_or_inconsistent_last_page_discards_earlier_rows() {
        let mut changed = task(1);
        changed["state"] = json!("已完成");
        for last in [
            json!({"status":"ok","rows":[changed]}),
            json!({"status":"ok","rows":[task(2)],"next":COURSE}),
            json!({"status":"ok","rows":[],"sections":[COURSE]}),
            json!({"status":"limit"}),
            json!({"status":"login"}),
        ] {
            let mut calls = 0;
            let result = rows(ID, &course(), &mut |_, _| {
                calls += 1;
                if calls == 1 {
                    Ok(json!({"status":"ok","rows":[task(1)],"next":page_url(COURSE, 2)}))
                } else {
                    Ok(last.clone())
                }
            });
            assert!(result.is_err());
            assert_eq!(calls, 2);
        }
    }

    #[test]
    fn foreign_links_and_mismatched_course_keys_never_reach_fetch() {
        let mut stale = course();
        stale.key.clear();
        assert!(rows(ID, &stale, &mut |_, _| unreachable!()).is_err());
        for target in [
            "https://mooc1.chaoxing.com/course/1010?page=2",
            "https://mooc1.chaoxing.com/course/101?courseId=102",
            "https://example.invalid/course/101",
        ] {
            for mut page in [json!({"next":target}), json!({"sections":[target]})] {
                page["status"] = json!("ok");
                page["rows"] = json!([task(1)]);
                let result = rows(ID, &course(), &mut |url, _| {
                    assert!(url == COURSE);
                    Ok(page.clone())
                });
                assert!(result.is_err());
            }
        }
    }

    #[test]
    fn course_scope_includes_query_and_fragment_routes() {
        let parse = |s: &str| Url::parse(&format!("{COURSE}{s}")).unwrap();
        let start = parse("?classId=9#/course/101?termId=6");
        let matches = |suffix: &str| same_list(&start, &parse(suffix), true);
        assert!(matches("?classId=9#/course/101/section/3?termId=6&page=2"));
        assert!(!matches("?classId=8#/course/101?termId=6"));
        assert!(!matches("?classId=9#/course/102?termId=6"));
        assert!(!matches("?classId=9#/course/101?termId=7"));
        assert!(!matches("?classId=9&classId=8#/course/101?termId=6"));
    }

    #[test]
    fn query_based_course_links_keep_both_course_and_class() {
        let address =
            |path: &str| Url::parse(&format!("https://mooc1.chaoxing.com{path}")).unwrap();
        let start = address("/visit/stucoursemiddle?courseId=1&clazzid=2");
        let matches = |path: &str| same_list(&start, &address(path), true);
        assert!(matches("/work/list?clazzid=2&courseId=1&page=2"));
        assert!(!matches("/work/list?courseId=1"));
        assert!(!matches("/work/list?clazzid=3&courseId=1"));
        assert!(!matches("/course/9/work/list?clazzid=2&courseId=1"));
    }

    #[test]
    fn branches_share_one_thirty_page_budget() {
        for count in [30, 31] {
            let mut calls = 0;
            let result = rows(ID, &course(), &mut |_, _| {
                calls += 1;
                let children: Vec<_> = (2 * calls..=2 * calls + 1)
                    .filter(|&n| n <= count)
                    .map(|n| format!("{COURSE}?section={n}"))
                    .collect();
                Ok(json!({"status":"ok","rows":[],"sections":children}))
            });
            assert_eq!(calls, 30);
            if count == 30 {
                assert!(result.unwrap().is_empty());
            } else {
                assert_eq!(result.err(), Some(LIMIT));
            }
        }
    }

    #[test]
    fn total_caps_count_distinct_items_across_pages() {
        for (start, cap) in [(home(ID).unwrap(), 500), (COURSE, 2000)] {
            for extra in [0, 1] {
                let mut offset = 0usize;
                let mut fetch = |_: &str, mode: &str| {
                    let end = (offset + 500).min(cap + extra);
                    let items: Vec<_> = (offset..end)
                        .map(|n| {
                            if mode == "tasks" {
                                task(n)
                            } else {
                                json!({"name":"课程", "url":format!("{COURSE}{n}")})
                            }
                        })
                        .collect();
                    offset = end;
                    let next = if end == cap + extra {
                        String::new()
                    } else {
                        page_url(start, end / 500 + 1)
                    };
                    Ok(json!({"status":"ok","rows":items,"next":next}))
                };
                let size = if cap == 500 {
                    catalog(ID, &mut fetch).map(|items| items.len())
                } else {
                    rows(ID, &course(), &mut fetch).map(|items| items.len())
                };
                assert_eq!(size, if extra == 0 { Ok(cap) } else { Err(LIMIT) });
            }
        }
    }
}
