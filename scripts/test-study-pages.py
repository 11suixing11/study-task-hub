"""Run the embedded study scripts on local fixtures in an offline Chrome context."""
import json
import time
from pathlib import Path

from playwright.sync_api import sync_playwright


ROOT = Path(__file__).resolve().parents[1] / "rust"
STUDY = ROOT / "crates/desktop/src/study"
OUTPUT = ROOT / "target/assistant-check"
SOURCE = "\n".join((STUDY / name).read_text(encoding="utf-8") for name in (
    "profiles.js", "scan.js", "act.js", "media.js",
))


def require(condition, step):
    if not condition:
        raise AssertionError(step)


def specs(context):
    counts = {}
    for name in ("act", "blanks", "media", "platforms", "profiles", "scan"):
        page = context.new_page()
        code = (STUDY / "spec" / f"{name}.js").read_text(encoding="utf-8")
        count = page.evaluate("() => {\n" + SOURCE + "\n" + code +
                              f"\nreturn test{name.capitalize()}();" + "}")
        require(isinstance(count, int) and count > 0, name)
        counts[name] = count
        page.close()
    require(counts["profiles"] == 4 and counts["platforms"] >= 40, "platform coverage")
    return counts


def lesson(page):
    errors = []
    page.on("pageerror", lambda _: errors.append(True))
    page.set_content((STUDY / "demo.html").read_text(encoding="utf-8"))

    # Poll the element directly. The demo CSP forbids eval in injected waiters.
    def wait_video(condition):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            if page.evaluate(condition):
                return
            page.wait_for_timeout(50)
        raise AssertionError("video not ready")

    wait_video("document.querySelector('video')?.videoWidth > 0")
    require(page.locator("form small").all_inner_texts() == ["共 4 题", "每题 1 分，共 4 分"], "totals")
    require(page.evaluate("""() => [...document.querySelectorAll('form input, [data-study-submit]')].every(el => {
        const {x, y, width, height} = el.getBoundingClientRect();
        return el.contains(document.elementFromPoint(x + width / 2, y + height / 2));
    })"""), "quiz controls unobstructed")
    page.screenshot(path=OUTPUT / "lesson.png", full_page=True)
    runner = "cmd => {\n" + SOURCE + """
        const p = profile('demo'), docs = documentsForStudy();
        if (blocked(docs, p)) return {status: 'blocked'};
        if (['play','pause','tick'].includes(cmd.op))
            return mediaStudy(docs, {...p, next: p.chapter}, cmd);
        return runStudy(docs, p, cmd);
    }"""

    def command(op, **args):
        return page.evaluate(runner, dict(op=op, **args))

    scan = command("scan")
    require(scan.get("complete") and len(scan["questions"]) == 4, "scan")
    questions = scan["questions"]
    require([q["kind"] for q in questions[:3]] == ["single", "multi", "text"], "question types")
    blanks = dict(stem="按顺序填写一周的第一天和第二天（从周一开始）", kind="blanks",
                  options=[], slots=["第1空", "第2空"])
    require(questions[3] == blanks, "blanks metadata")
    days = ["周一", "周二"]
    plan = dict(expected=questions, answers=[["5"], ["2", "4"], ["Cargo"], days])
    require(command("fill", **plan) == {"status": "filled", "count": 4}, "fill")
    fields = page.locator("[data-study-question]").nth(3).locator("input[type=text]")
    filled = fields.evaluate_all("""inputs => inputs.map(input => [
        input.getAttribute('aria-label'), input.placeholder, input.value
    ])""")
    require(filled == [[slot, slot, day] for slot, day in zip(blanks["slots"], days)], "blanks order")
    require(command("receipt")["status"] == "pending", "premature receipt")
    require(command("submit", **plan) == {"status": "sent", "count": 4}, "submit")
    require(command("receipt")["status"] == "confirmed", "confirmation")
    require(page.locator("[data-study-receipt]").inner_text().endswith("4/4"), "score")
    require(command("submit", **plan)["status"] == "blocked", "duplicate submit")

    config = dict(rate=2, next=True)
    require(command("play", **config)["status"] in ("starting", "playing"), "play")
    wait_video("document.querySelector('video').currentTime > 0.4")
    require(command("pause", **config)["status"] == "paused", "pause")
    require(page.evaluate("document.querySelector('video').paused"), "paused video")
    command("play", **config)
    states = []
    switching = False
    deadline = time.monotonic() + 22
    while time.monotonic() < deadline:
        page.wait_for_timeout(250)
        state = command("tick", suppressAdvance=switching, **config)["status"]
        if state == "next":
            switching = True
        elif state == "playing":
            switching = False
        if state == "playing":
            require(page.evaluate("document.querySelector('video').playbackRate === 2"), "speed")
        if state != "starting" and (not states or states[-1] != state):
            states.append(state)
        if state == "ended":
            break
    require(states == ["playing", "next", "playing", "ended"], "two chapters")
    require(page.evaluate("document.querySelector('video')?.ended"), "final frame")
    require(not errors, "page errors")
    page.screenshot(path=OUTPUT / "lesson-finished.png", full_page=True)
    return dict(score="4/4", duplicate_blocked=True, paused=True, rate=2, media=states)


def main():
    OUTPUT.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="chrome", headless=True)
        context = browser.new_context(offline=True, service_workers="block",
                                      viewport={"width": 930, "height": 640})
        requests = []

        def reject(route):
            requests.append(route.request.resource_type)
            route.abort()

        for scheme in ("http", "https"):
            context.route(f"{scheme}://**/*", reject)
        report = dict(specs=specs(context), demo=lesson(context.new_page()))
        context.close()
        browser.close()
        require(not requests, "unexpected external request")
        report["http_requests"] = len(requests)
        print(json.dumps(report))


if __name__ == "__main__":
    main()
