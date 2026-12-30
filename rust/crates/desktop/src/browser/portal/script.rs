// Only compiled site IDs and list types may be used in a script.
macro_rules! reader {
    ($($file:literal),+ $(,)?) => {
        concat!($(include_str!(concat!($file, ".js")), "\n"),+)
    };
}

const COMMON: &str = reader!("helpers", "guard", "pagination", "scan");

pub(super) fn script(id: &str, mode: &str) -> String {
    let profile = match id {
        "chaoxing" => reader!("chaoxing_courses", "chaoxing_tasks"),
        "yuketang" | "changjiang" => reader!("rain_courses", "rain_tasks"),
        "mooc" => reader!("mooc_courses", "mooc_tasks"),
        "xuetang" => reader!("xuetang_courses", "xuetang_tasks"),
        "zhihuishu" => reader!("zhihuishu_courses", "zhihuishu_tasks"),
        "ucampus" => reader!("ucampus_courses", "ucampus_tasks"),
        _ => return "null".into(),
    };
    if !matches!(mode, "courses" | "tasks") {
        return "null".into();
    }
    format!(
        "(() => {{ 'use strict';\n{COMMON}\n{profile}\nreturn scanPortal(document, {{platform:'{id}', mode:'{mode}', url:location.href}}); }})()"
    )
}

#[cfg(test)]
mod tests {
    use super::script;
    #[test]
    fn restricts_commands_to_compiled_profiles() {
        for id in study_task_store::PORTALS {
            for mode in ["courses", "tasks"] {
                let js = script(id, mode);
                assert!(
                    js.contains("function scanPortal(")
                        && js.contains("return scanPortal(document")
                );
                assert!(!js.contains(".click(") && !js.contains("document.cookie"));
            }
        }
        assert_eq!(script("pta", "tasks"), "null");
        assert_eq!(script("mooc", "submit"), "null");
    }
}
