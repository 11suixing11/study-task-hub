function mediaStudy(docs, p, cmd) {
    // A chapter click may have completed even if WebView2 lost the reply.
    // Only recover that click in this document, until the worker acknowledges it.
    if (document.__studyMediaAdvanced === true) {
        if (cmd.op === "tick" && cmd.recover && cmd.next && !cmd.suppressAdvance)
            return { status: "next" };
        delete document.__studyMediaAdvanced;
    }
    const all = selector => [...new Set(docs.flatMap(d => [...d.querySelectorAll(selector)]))];
    const media = all("video,audio").filter(el =>
        el.ownerDocument.defaultView && el instanceof el.ownerDocument.defaultView.HTMLMediaElement && visible(el));
    const m = media.length === 1 ? media[0] : null;
    const seconds = n => Number.isFinite(n) && n >= 0 ? n : 0;
    const result = status => ({
        status, position: seconds(m?.currentTime), duration: seconds(m?.duration)
    });
    if (!m) return result(media.length ? "ambiguous" : "missing");
    if (!usable(m)) return result("blocked");

    function nextControl(el) {
        if (!usable(el) || !el.matches('button,a,input[type="button"],[role="button"],[role="link"]'))
            return false;
        if (el.type === "reset" || (el.type === "submit" && el.form)) return false;
        const text = el.tagName === "INPUT" ? el.value : el.innerText;
        const label = text?.trim() || el.getAttribute("aria-label") || el.title || "";
        return /^下一(?:章节?|节)[›»→>]?$/.test(label.replace(/\s/g, ""));
    }

    // 每次注入都复用节点上的记录。换源后，旧播放请求只能修改旧记录。
    let track = m.__studyMediaPlayback;
    if (!track) {
        track = {};
        Object.defineProperty(m, "__studyMediaPlayback", { value: track, configurable: true });
        m.addEventListener("emptied", () => { track.current = null; });
        m.addEventListener("seeking", () => {
            if (track.current) track.current.played = false;
        });
        m.addEventListener("pause", () => {
            if (track.current && m.paused && !m.ended) {
                track.intent = "pause";
                track.current.played = false;
                track.current.pending = null;
            }
        });
    }
    if (track.busy) return result("starting");
    const source = m.srcObject || m.currentSrc || m.src || m.querySelector("source[src]")?.src || "";
    const fresh = track.current?.source !== source;
    // Do not bind the replacement even if the host loses this rejection.
    if (cmd.op === "tick" && fresh && !cmd.suppressAdvance && track.intent !== "play" && !m.ended) {
        if (m.paused && (track.intent === "pause" || !cmd.next)) return result("paused");
        return result("changed");
    }
    if (fresh) track.current = { source };
    const state = track.current;
    function fail() {
        state.pending = null;
        state.played = false;
        state.failed = true;
        return result("blocked");
    }
    function observe() {
        if (m.paused || m.ended || m.seeking || m.error || m.readyState < 3) return false;
        state.played = true;
        return true;
    }

    track.busy = true;
    try {
        if (cmd.op === "pause") {
            track.intent = "pause";
            state.pending = null;
            state.played = state.failed = false;
            m.pause();
            return result("paused");
        }
        if (cmd.op !== "play" && cmd.op !== "tick") return result("blocked");
        if (m.error) {
            track.intent = null;
            return fail();
        }
        if (m.seeking) state.played = false;
        if (m.ended) {
            track.intent = null;
            if (cmd.op !== "tick" || !cmd.next) state.played = false;
            if (!state.played || state.pending || !p.next || cmd.suppressAdvance) return result("ended");
            const buttons = all(p.next).filter(nextControl);
            if (buttons.length !== 1) return result(buttons.length ? "ambiguous" : "ended");
            state.played = false;
            buttons[0].click();
            Object.defineProperty(document, "__studyMediaAdvanced", { value: true, configurable: true });
            return result("next");
        }

        // 跨页连播仅启动尚未播放的新媒体，轮询不恢复用户暂停的内容。
        if (cmd.op === "play") {
            state.failed = false;
            track.intent = "play";
        }
        if (state.failed) return result("blocked");
        const empty = !source && !m.readyState;
        if (m.paused && !state.pending) {
            state.played = false;
            const auto = cmd.suppressAdvance && !track.intent && (fresh || empty) && cmd.next &&
                m.currentTime === 0 && !m.played.length;
            if (track.intent !== "play" && !auto) return result("paused");
            if (empty) return result("starting");
        }
        track.intent = null;
        if (!Number.isFinite(cmd.rate) || cmd.rate <= 0) return fail();
        if (cmd.op === "play" || state.rate !== cmd.rate) {
            if (m.playbackRate !== cmd.rate) m.playbackRate = cmd.rate;
            if (m.playbackRate !== cmd.rate) return fail();
            state.rate = cmd.rate;
        }
        if (state.pending) return result("starting");
        if (!m.paused) return result(observe() ? "playing" : "starting");

        const request = m.play();
        if (request?.then) {
            state.pending = request;
            request.then(() => {
                if (state.pending !== request) return;
                state.pending = null;
                observe();
            }, () => {
                if (state.pending === request) fail();
            });
            return result(state.failed ? "blocked" : "starting");
        }
        return result(observe() ? "playing" : "starting");
    } catch {
        return fail();
    } finally {
        track.busy = false;
    }
}
