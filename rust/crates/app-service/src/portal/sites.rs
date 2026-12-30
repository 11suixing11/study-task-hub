//! 同步只访问目录和列表。具体任务链接只供用户从清单打开。
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use url::{Url, form_urlencoded};

pub fn home(id: &str) -> Option<&'static str> {
    Some(match id {
        "chaoxing" => "https://i.chaoxing.com/",
        "yuketang" => "https://www.yuketang.cn/v2/web/index",
        "changjiang" => "https://changjiang.yuketang.cn/v2/web/index",
        "mooc" => "https://www.icourse163.org/home.htm",
        "xuetang" => "https://www.xuetangx.com/my-courses/current",
        "zhihuishu" => "https://onlineweb.zhihuishu.com/onlinestuh5",
        "ucampus" => "https://u.unipus.cn/user/student/index",
        _ => return None,
    })
}

pub fn allowed(id: &str, url: &str) -> bool {
    check(id, url, false)
}

pub fn browse(id: &str, url: &str) -> bool {
    check(id, url, true)
}

fn check(id: &str, address: &str, listing: bool) -> bool {
    if home(id).is_none() || crate::official(id, address).is_err() {
        return false;
    }
    // 用原文检查 URL 解析器会消去的点段和默认端口。
    let rest = &address["https://".len()..];
    let (host, route) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = host.to_ascii_lowercase();
    if !host.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    }) {
        return false;
    }
    let trusted = match id {
        "yuketang" => matches!(host.as_str(), "www.yuketang.cn" | "pro.yuketang.cn"),
        "changjiang" => host == "changjiang.yuketang.cn",
        "ucampus" => host == "u.unipus.cn",
        _ => !matches!(
            host.split('.').next(),
            Some("api" | "auth" | "login" | "passport" | "sso")
        ),
    };
    let (page, hash) = route.split_once('#').unwrap_or((route, ""));
    let hash = hash.strip_prefix('!').unwrap_or(hash);
    trusted
        && (!listing
            || host == "i.chaoxing.com"
            || [page, hash].iter().any(|part| {
                let path = part.split('?').next().unwrap_or_default();
                !path.trim_matches('/').is_empty()
            }))
        && valid_route(id, page, listing)
        && valid_route(id, hash, listing)
}

fn valid_route(id: &str, route: &str, listing: bool) -> bool {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    if path.contains("//") || !parameters(query, listing) {
        return false;
    }
    let path = path.trim_matches('/').to_ascii_lowercase();
    if path.is_empty() {
        return true;
    }
    // Course slugs in XuetangX precede a numeric class id, unlike the single-id form.
    let parts: Vec<_> = path.split('/').collect();
    if id == "xuetang"
        && let ["learn" | "course", slug, class, rest @ ..] = parts.as_slice()
        && !slug.is_empty()
        && slug.len() <= 96
        && slug
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        && !matches!(
            *slug,
            "start"
                | "submit"
                | "delete"
                | "logout"
                | "login"
                | "answer"
                | "join"
                | "enroll"
                | "withdraw"
                | "quit"
                | "drop"
                | "remove"
                | "redirect"
        )
        && !class.is_empty()
        && class.bytes().all(|c| c.is_ascii_digit())
    {
        return matches!(
            rest,
            [] | ["chapter" | "chapters" | "tasks" | "homework" | "exam"]
        ) || (!listing
            && matches!(rest,["exercise"|"exam"|"homework"|"quiz"|"problem",n] if identifier(n)));
    }
    let mut parts = path.split('/').peekable();
    let mut accepts_id = false;
    let mut page = false;
    while let Some(part) = parts.next() {
        let name = part
            .strip_suffix(".html")
            .or_else(|| part.strip_suffix(".htm"))
            .unwrap_or(part);
        accepts_id = match name {
            "mooc2" | "exam-ans" if id == "chaoxing" && !page => continue,
            "viewwork" | "viewexam" if id == "chaoxing" && !listing => true,
            "coursehome" | "coursedetail" | "onlineweb" | "homeworkexam" if id == "zhihuishu" => {
                true
            }
            "coursecatalog" if id == "ucampus" => true,
            "homeworkdetail" | "quizdetail" | "testdetail" | "examdetail"
                if matches!(id, "ucampus" | "zhihuishu") && !listing =>
            {
                true
            }
            "announce" if id == "mooc" && page => false,
            "v2" | "web" | "user" | "student" | "visit" | "mooc-ans" | "spoc" | "lms" if !page => {
                continue;
            }
            "course" | "courses" | "class" | "classroom" | "learn" | "mycourse" | "my-courses"
            | "studentcourse" | "stucoursemiddle" | "studentlog" | "section" | "sections"
            | "chapter" | "chapters" | "page" => true,
            "index" | "home" | "onlinestuh5" | "studentindex" | "current" | "catalog" | "list"
            | "tasks" | "assignments" | "tasklist" | "worklist" | "homeworklist" | "examlist"
            | "testlist" | "content" | "overview" => false,
            "task" | "assignment" | "work" | "homework" | "exam" | "test" | "quiz"
                if parts.peek() == Some(&"list") =>
            {
                false
            }
            "work" | "homework" | "exam"
                if page && parts.peek().is_none() && paging_only(query) =>
            {
                false
            }
            "task" | "assignment" | "work" | "homework" | "exam" | "test" | "quiz" | "exercise"
            | "studenthomework" | "studentexercise" | "lesson" | "video" | "view" | "detail"
                if !listing =>
            {
                true
            }
            _ if accepts_id && identifier(part) => false,
            _ => return false,
        };
        page = true;
    }
    page
}

fn identifier(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && (value.len() == 1 || value.bytes().any(|c| c.is_ascii_digit()))
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        && ![
            "submit", "answer", "login", "logout", "delete", "redirect", "start", "play", "save",
        ]
        .iter()
        .any(|word| value.contains(*word))
}

fn tracking(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "utm_source"
            | "utm_medium"
            | "utm_campaign"
            | "utm_term"
            | "utm_content"
            | "utm_id"
            | "spm"
            | "gclid"
            | "fbclid"
            | "_"
    )
}

fn paging(name: &str) -> bool {
    matches!(
        name,
        "p" | "page"
            | "pageno"
            | "pagenum"
            | "pageindex"
            | "pagesize"
            | "limit"
            | "offset"
            | "cursor"
    )
}

// 课程下的 work 等可作为列表尾段。带具体条目标识时只允许手动打开。
fn paging_only(query: &str) -> bool {
    form_urlencoded::parse(query.as_bytes()).all(|(name, _)| {
        tracking(&name) || paging(&name.to_ascii_lowercase().replace(['_', '-'], ""))
    })
}

fn parameters(query: &str, listing: bool) -> bool {
    if query.is_empty() {
        return true;
    }
    let mut seen = BTreeSet::new();
    for pair in query.split('&') {
        let Some((name, value)) = form_urlencoded::parse(pair.as_bytes()).next() else {
            return false;
        };
        if value.is_empty()
            || !value
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
        {
            return false;
        }
        let field = name.to_ascii_lowercase().replace(['_', '-'], "");
        // 只接受列表定位字段和业务标识。未知动作、回跳和认证参数一律拒绝。
        match field.as_str() {
            _ if tracking(&name) || paging(&field) => (),
            "id" | "cid" | "tid" | "fid" | "course" | "courseid" | "coursekey" | "class"
            | "classid" | "clazzid" | "classroomid" | "term" | "termid" | "schoolid"
            | "chapter" | "chapterid" | "section" | "sectionid" | "recruitid" => (),
            "type" | "tab" | "view" => match value.to_ascii_lowercase().as_str() {
                "course" | "courses" | "list" | "tasks" | "work" | "homework" | "exam"
                | "chapters" | "sections" | "current" | "all" => (),
                _ if value.bytes().all(|c| c.is_ascii_digit()) => (),
                _ => return false,
            },
            "taskid" | "workid" | "assignmentid" | "homeworkid" | "examid" | "quizid"
            | "testid" | "exerciseid" | "lessonid" | "unitid" | "activityid" | "paperid"
                if !listing => {}
            _ => return false,
        }
        if !seen.insert(field) {
            return false;
        }
    }
    true
}

fn identity(route: &str) -> serde_json::Value {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let mut pairs: Vec<_> = form_urlencoded::parse(query.as_bytes())
        .filter(|(name, _)| !tracking(name))
        .collect();
    pairs.sort_unstable();
    serde_json::json!([path.trim_end_matches('/'), pairs])
}

pub fn key(id: &str, scope: &str, url: &str) -> String {
    let parsed = Url::parse(url).ok();
    let address = parsed.as_ref().map_or(url, Url::as_str);
    let (page, hash) = address.split_once('#').unwrap_or((address, ""));
    let fields = serde_json::json!([id, scope, identity(page), identity(hash)]);
    format!("{:x}", Sha256::digest(fields.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{allowed, browse, home, key};

    #[test]
    fn only_the_seven_catalogs_are_entry_points() {
        let ids = [
            "chaoxing",
            "yuketang",
            "changjiang",
            "mooc",
            "xuetang",
            "zhihuishu",
            "ucampus",
        ];
        for id in ids {
            let address = home(id).unwrap();
            assert!(browse(id, address));
            for other in ids {
                assert_eq!(allowed(other, address), id == other);
            }
        }
        assert!(home("uai").is_none());
        assert!(!allowed("pta", "https://pintia.cn/course/1"));
    }

    #[test]
    fn shared_parent_domains_do_not_mix_portals() {
        for host in ["www", "pro", "changjiang", "other", "other.pro"] {
            let url = format!("https://{host}.yuketang.cn/v2/web/course/42");
            assert_eq!(browse("yuketang", &url), matches!(host, "www" | "pro"));
            assert_eq!(allowed("changjiang", &url), host == "changjiang");
        }
        assert!(!allowed("ucampus", "https://uai.unipus.cn/course/42"));
        assert!(!browse("ucampus", "https://other.u.unipus.cn/course/42"));
    }

    #[test]
    fn lists_and_user_opened_tasks_have_different_permissions() {
        for route in [
            "/course/101/tasks?page=2",
            "/course/101/work?page=2",
            "/course/101/section/7",
            "/mooc-ans/mycourse/studentcourse?courseId=10&clazzid=9",
            "/work/list?classId=1",
            "/#/course/101/assignments?pageIndex=2",
            "/course/101?classId=9#/course/101/section/3?term=6&page=2",
        ] {
            let url = format!("https://mooc1.chaoxing.com{route}");
            assert!(allowed("chaoxing", &url) && browse("chaoxing", &url));
        }
        for route in [
            "/task/1",
            "/work/view?id=6",
            "/course/101/quiz/2",
            "/course/101/work?id=8",
            "/course/101?workId=1",
            "/course/101#/exam/3",
            "/course/101#!/task/detail?taskId=2",
        ] {
            let url = format!("https://mooc1.chaoxing.com{route}");
            assert!(allowed("chaoxing", &url) && !browse("chaoxing", &url));
        }
    }

    #[test]
    fn invalid_or_ambiguous_navigation_is_rejected_before_browsing() {
        for url in [
            "http://i.chaoxing.com/course/1",
            "https://i.chaoxing.com.invalid/course/1",
            "https://example.invalid@i.chaoxing.com/course/1",
            "https://i.chaoxing.com:443/course/1",
            "https://api.chaoxing.com/course/1",
            "https://i.chaoxing.com/logout/../course/1",
            "https://i.chaoxing.com/course/%2e%2e/list",
            "https://i.chaoxing.com/course//list",
            "https://i.chaoxing.com/work/submit",
            "https://i.chaoxing.com/course/answer/1",
            "https://i.chaoxing.com/course/1#/%73ubmit",
            "https://i.chaoxing.com/course/1#//example.invalid",
            "https://i.chaoxing.com/course/1?redirect=https%3A%2F%2Fexample.invalid",
            "https://i.chaoxing.com/course/1?tab=submit",
            "https://i.chaoxing.com/course/1?iD=1&%69d=2",
            "https://i.chaoxing.com/course/1?id=1%2526action%253Dsave",
            "https://i.chaoxing.com/course/1?utm_source=%2F%2Fexample.invalid",
            "https://i.chaoxing.com/#/course/1?access_token=x",
            "https://i.chaoxing.com/course/1?userId=2",
        ] {
            assert!(!allowed("chaoxing", url) && !browse("chaoxing", url));
        }
    }

    #[test]
    fn keys_ignore_tracking_but_preserve_business_scope_and_spa_routes() {
        let url = "https://i.chaoxing.com/course?courseId=1&classId=2#/task/3?id=4&term=5";
        let equivalent = "https://I.CHAOXING.COM/course/?classId=2&utm_source=x&courseId=%31#/task/3?term=5&spm=x&id=4";
        let digest = key("chaoxing", "course", url);
        assert_eq!(digest.len(), 64);
        assert!(
            digest
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        );
        assert_eq!(digest, key("chaoxing", "course", equivalent));
        assert_ne!(digest, key("mooc", "course", url));
        assert_ne!(digest, key("chaoxing", &digest, url));
        for digit in ['1', '2', '3', '4', '5'] {
            assert_ne!(digest, key("chaoxing", "course", &url.replace(digit, "9")));
        }
    }
}
