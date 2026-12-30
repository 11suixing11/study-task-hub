//! Serve fixed HTML entirely from a per-test WebView2 request handler. No real profile or account.
use super::*;
use chrono::{TimeZone, Utc};
use study_task_domain::{DeadlineKind, State};
use study_task_store::{PORTALS, Repository};
use windows::{Win32::UI::Shell::SHCreateMemStream, core::w};

// A course card, a task row and the expected official task link for each supported layout.
fn pages(id: &str) -> (&'static str, &'static str, String) {
    match id {
        "chaoxing" => (
            r#"<div id='courseList'><ul class='course-list'><li class='course'><h3 class='course-name'><a href='https://mooc1.chaoxing.com/visit/stucoursemiddle?courseid=11&amp;clazzid=22'>基础写作</a></h3></li></ul></div>"#,
            r#"<ul id='workList'><li class='work-item'><h3 class='work-name'><a href='/mooc2/work/viewWork?courseId=11&amp;workId=34'>单元练习</a></h3><span class='work-status'>待提交</span><span class='end-time'>2028-03-07 18:30</span></li></ul>"#,
            "https://mooc1.chaoxing.com/mooc2/work/viewWork?courseId=11&workId=34".into(),
        ),
        "yuketang" | "changjiang" => (
            r#"<div class='classroom-list'><div class='classroom-item'><h3 class='classroom-name'>基础力学</h3><a href='./studentLog/41'>学习日志</a></div></div>"#,
            r#"<div class='student-log'><div class='log-item'><span class='type'>课后作业</span><a class='title' href='/v2/web/homework/13'>单元练习</a><span class='status'>待提交</span><span class='deadline'>2028-03-07 18:30</span></div></div>"#,
            format!(
                "https://{}.yuketang.cn/v2/web/homework/13",
                if id == "yuketang" {
                    "www"
                } else {
                    "changjiang"
                }
            ),
        ),
        "mooc" => (
            r#"<div class='m-course-list'><div class='u-courseCard'><a href='/learn/TEST-101?tid=11'><span class='j-courseName'>基础数学</span></a></div></div>"#,
            r#"<div class='m-quizList'><div class='u-quizItem'><a class='j-title' href='#/learn/quiz?id=51'>单元练习</a><span class='j-status'>待提交</span><span class='j-deadline'>2028-03-07 18:30</span></div></div>"#,
            "https://www.icourse163.org/learn/TEST-101?tid=11#/learn/quiz?id=51".into(),
        ),
        "xuetang" => (
            r#"<div class='my-courses'><div class='course-list'><div class='course-card'><h3 class='course-name'>线性代数</h3><a href='/learn/demo/101?term=2'>线性代数</a></div></div></div>"#,
            r#"<div class='chapter-list'><div class='chapter-item'><h3>第一章</h3><ul class='leaf-list'><li class='leaf-item'><span class='leaf-type'>练习</span><a href='/learn/demo/101/exercise/12'><span class='leaf-name'>单元练习</span></a><span class='status'>待提交</span><time class='deadline'>2028-03-07 18:30</time></li></ul></div></div>"#,
            "https://www.xuetangx.com/learn/demo/101/exercise/12".into(),
        ),
        "zhihuishu" => (
            r#"<div class='course-list'><div class='course-card'><a href='#/courseHome/12'><span class='course-name'>基础绘画</span></a></div></div>"#,
            r#"<main><h2>共享课 · 作业考试</h2><ul class='homework-list'><li class='homework-item'><a class='title' href='#/homework/detail/21'>单元练习</a><span class='status'>待提交</span><time class='end-time'>2028-03-07 18:30</time></li></ul></main>"#,
            "https://onlineweb.zhihuishu.com/onlinestuh5#/homework/detail/21".into(),
        ),
        "ucampus" => (
            r#"<div class='my_course_box'><ul class='my_course_list'><li><a href='mycourse?course_id=11'>英语阅读</a></li></ul></div>"#,
            r#"<div class='homework_list'><div class='homework_item'><span class='homework_name'>单元练习</span><a href='homeworkDetail?homeworkId=17'>查看详情</a><span class='status'>待提交</span><span class='end_time'>2028-03-07 18:30</span></div></div>"#,
            "https://u.unipus.cn/user/student/homeworkDetail?homeworkId=17".into(),
        ),
        _ => unreachable!(),
    }
}

fn fixture(profile: &Path, id: &str, stop: &AtomicBool, html: &str) -> Browser {
    let browser = Browser::open(profile, id, stop).expect("isolated browser");
    let env = browser.view.env.clone();
    let page = format!(
        "<!doctype html><meta charset='UTF-8'><meta http-equiv='Content-Security-Policy' content=\"default-src 'none'\"><body>{html}</body>"
    );
    let mut token = 0;
    unsafe {
        let web = &browser.view.web;
        web.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
            .unwrap();
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let args = args.expect("resource request");
                let stream = SHCreateMemStream(Some(page.as_bytes())).expect("in-memory response");
                let response = env.CreateWebResourceResponse(
                    &stream,
                    200,
                    w!("OK"),
                    w!("Content-Type: text/html; charset=UTF-8\r\nCache-Control: no-store"),
                )?;
                args.SetResponse(&response)
            })),
            &mut token,
        )
        .unwrap();
    }
    browser
}

#[test]
fn seven_platforms_from_webview_to_encrypted_links() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("preview.db");
    let mut repo = Repository::open(&db).unwrap();
    let stop = AtomicBool::new(false);
    for &id in PORTALS {
        let (courses, tasks, expected) = pages(id);
        let home = portal::home(id).unwrap();
        let profile = dir.path().join(id);
        let catalog = fixture(&profile, id, &stop, courses);
        let first = catalog
            .fetch(home, "courses", &stop)
            .expect("catalog navigation");
        let list = portal::decode(id, "courses", first.clone())
            .unwrap_or_else(|e| panic!("{id} catalog {e}"));
        assert_eq!(list.courses.len(), 1, "{id} course count");
        let course = &list.courses[0];
        drop(catalog);
        let browser = fixture(&profile, id, &stop, tasks);
        let page = browser
            .fetch(&course.url, "tasks", &stop)
            .unwrap_or_else(|e| panic!("{id} tasks {e}"));
        let parsed = portal::decode(id, "tasks", page.clone())
            .unwrap_or_else(|e| panic!("{id} task list {e}"));
        assert_eq!(parsed.rows.len(), 1, "{id} row count");
        let mut selection = repo.portal_selection(id).unwrap();
        selection.keys.insert(course.key.clone());
        selection.automatic = true;
        let names = [(course.key.clone(), course.name.clone())].into();
        let sel = repo
            .select_portal(id, &selection, &names, Utc::now())
            .unwrap();
        for _ in 0..2 {
            let report = portal::run(id, Some(&sel), &Local, |url, mode| match mode {
                "courses" => {
                    assert_eq!(url, home);
                    Ok(first.clone())
                }
                "tasks" => {
                    assert_eq!(url, course.url);
                    Ok(page.clone())
                }
                _ => panic!("unexpected read"),
            })
            .unwrap();
            assert_eq!(report.batch.requests, 2);
            assert_eq!(
                repo.record_portal(id, &sel, &report.batch, Utc::now(), Utc::now())
                    .unwrap(),
                1,
                "{id}"
            );
        }
        let all = repo.list().unwrap();
        let task = all.iter().find(|t| t.platform_id == id).unwrap();
        assert_eq!(task.title, "单元练习", "{id}");
        assert_eq!(task.course_key(), format!("{id}:{}", course.key));
        assert_eq!(task.state, State::Pending, "{id}");
        assert_eq!(task.deadline_kind, DeadlineKind::Known, "{id}");
        assert_eq!(
            task.deadline_utc,
            Utc.with_ymd_and_hms(2028, 3, 7, 10, 30, 0).single(),
            "{id}"
        );
        assert_eq!(
            study_task_app::read_link(&repo, &Local, task)
                .unwrap()
                .as_deref(),
            Some(expected.as_str())
        );
        assert_ne!(repo.link(task).unwrap().unwrap(), expected.as_bytes());
        assert!(
            repo.portal_summary(id)
                .unwrap()
                .unwrap()
                .contains("同步完成")
        );
    }
    drop(repo);
    assert_eq!(
        Repository::open(db).unwrap().list().unwrap().len(),
        PORTALS.len()
    );
}
