"""在全新、离线的 Chrome 空白页上逐文件验收门户脚本。"""

import json
import re
from pathlib import Path


PORTAL = Path(__file__).resolve().parents[1] / "rust/crates/desktop/src/browser/portal"
TEST = re.compile(r"(?:^|[;}])[ \t]*(?:async\s+)?function\s+(test[\w$]+)\s*\(\s*\)\s*\{", re.M)
RUN = """async names => {
    const counts = [];
    for (const name of names) {
        const test = window[name];
        if (typeof test !== 'function' || test.length !== 0) break;
        const count = await test();
        counts.push(Number.isSafeInteger(count) && count > 0 ? count : 0);
    }
    await new Promise(resolve => setTimeout(resolve, 0));
    return counts;
}"""


def run_spec(browser, library, spec, report):
    report["file"] = f"spec/{spec.name}"
    source = spec.read_text(encoding="utf-8-sig")
    names = TEST.findall(source)
    if not names or len(names) != len(set(names)):
        return "无参测试函数缺失或重名"

    errors = []

    def block_socket(socket):
        errors.append("检测到网络请求")
        socket.close()

    context = browser.new_context(offline=True, service_workers="block")
    try:
        context.on("request", lambda _: errors.append("检测到网络请求"))
        context.route("**/*", lambda route: route.abort())
        context.route_web_socket("**/*", block_socket)
        page = context.new_page()
        page.on("pageerror", lambda _: errors.append("页面脚本异常"))
        for filename, script in library.items():
            report["file"] = filename
            page.add_script_tag(content=script)
            if errors:
                return errors[0]
        report["file"] = f"spec/{spec.name}"
        page.add_script_tag(content=source)
        counts = page.evaluate(RUN, names)
    except Exception:
        errors.append("页面脚本异常")
    finally:
        context.close()

    if errors:
        return errors[0]
    if len(counts) != len(names):
        return "测试函数未全部执行"
    if 0 in counts:
        return "测试返回值必须为正整数"
    report["tests"] += len(counts)
    report["checks"] += sum(counts)
    report["specs"] += 1


def run(report):
    scripts = sorted(PORTAL.glob("*.js"))
    specs = sorted((PORTAL / "spec").glob("*.js"))
    if not scripts:
        return "未找到门户脚本"
    if len(specs) < 16:
        return "测试文件不足十六个"
    library = {}
    for path in scripts:
        report["file"] = path.name
        library[path.name] = path.read_text(encoding="utf-8-sig")
    del report["file"]

    from playwright.sync_api import sync_playwright

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome", headless=True)
        try:
            for spec in specs:
                error = run_spec(browser, library, spec, report)
                if error:
                    return error
                del report["file"]
        finally:
            browser.close()
    if report["specs"] != len(specs):
        return "测试文件未全部执行"


def main():
    report = {"specs": 0, "tests": 0, "checks": 0}
    try:
        error = run(report)
    except Exception:
        error = "离线验收执行失败"
    report["ok"] = error is None
    if error:
        report["error"] = error
    print(json.dumps(report))
    return int(not report["ok"])


if __name__ == "__main__":
    raise SystemExit(main())
