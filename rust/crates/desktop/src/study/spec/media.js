function testMedia() {
    const host = document.createElement("div");
    host.style.cssText = "position:fixed;top:0;left:0;z-index:1";
    const run = (op = "tick", next = true, rate = 1.5, flags = {}) =>
        mediaStudy([document], { next: ".study-media-next" },
            { op, next, rate, suppressAdvance: false, ...flags });
    const switching = () => run("tick", true, 1.5, { suppressAdvance: true });
    const recover = () => run("tick", true, 1.5, { recover: true });
    let passed = 0, clicks = 0;
    function check(ok, name) {
        if (!ok) throw new Error("媒体测试失败 " + name);
        passed++;
    }
    function button(text) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "study-media-next";
        b.textContent = text;
        b.onclick = () => { clicks++; };
        host.appendChild(b);
        return b;
    }
    function mock(tag) {
        const m = document.createElement(tag);
        m.controls = true;
        m.style.cssText = "display:block;width:180px;height:64px";
        const props = {
            paused: true, ended: false, seeking: false, currentSrc: "A", readyState: 4,
            currentTime: 0, duration: 60, playbackRate: 1, error: null
        };
        for (const [key, value] of Object.entries(props))
            Object.defineProperty(m, key, { value, writable: true, configurable: true });
        // 同步测试中手动控制每个 play 请求的完成顺序。
        m.requests = [];
        m.play = () => {
            const request = { then(ok, fail) { this.ok = ok; this.fail = fail; } };
            m.requests.push(request);
            return request;
        };
        m.pause = () => { m.paused = true; };
        host.appendChild(m);
        return m;
    }
    function finish(m) {
        m.paused = m.ended = true;
        m.currentTime = m.duration;
    }

    document.body.appendChild(host);
    try {
        const next = button("下一章");
        const audio = mock("audio");
        audio.style.display = "none";
        check(run("play").status === "missing", "忽略隐藏媒体");
        const video = mock("video");
        audio.style.display = "block";
        check(run("play").status === "ambiguous" && !audio.requests.length && !video.requests.length,
            "多个可见媒体不操作");
        finish(video);
        audio.style.display = "none";
        check(run().status === "ended" && run("play").status === "ended" &&
            !video.requests.length && !clicks, "已结束页面不连播");
        video.remove();
        audio.style.display = "block";

        Object.assign(audio, { currentSrc: "", currentTime: NaN, duration: Infinity, readyState: 0 });
        const loading = run("play", false);
        check(loading.status === "starting" && !audio.requests.length &&
            loading.position === 0 && loading.duration === 0, "等待音源并清理非有限值");
        Object.assign(audio, { currentSrc: "A", currentTime: 0, duration: 60 });
        check(run("tick", false).status === "starting" && audio.requests.length === 1, "音源延迟就绪");
        check(run().status === "starting" && run("play").status === "starting" &&
            audio.requests.length === 1, "等待期间不重复播放");
        audio.requests[0].fail();
        check(run().status === "blocked" && audio.requests.length === 1, "拒绝后不自动重试");
        run("play");
        run("pause");
        audio.requests[1].fail();
        check(run().status === "paused" && audio.requests.length === 2, "暂停取消未完成请求");
        run("play");
        audio.paused = false;
        audio.requests[2].ok();
        check(run().status === "starting" && audio.playbackRate === 1.5, "缓冲等待");
        audio.readyState = 4;
        audio.currentTime = 12.5;
        const playing = run("tick", true, 2);
        check(playing.status === "playing" && playing.position === 12.5 &&
            playing.duration === 60 && audio.playbackRate === 2, "读取秒数并调整倍速");
        audio.paused = true;
        check(run().status === "paused" && audio.requests.length === 3, "尊重手动暂停");
        finish(audio);
        check(run().status === "ended" && !clicks, "暂停后到末尾不连播");
        audio.remove();

        const m = mock("video");
        const play = m.play;
        let nested;
        m.play = () => {
            m.play = play;
            nested = run().status;
            return play();
        };
        check(switching().status === "starting" && nested === "starting" && m.requests.length === 1,
            "跨页自动播放与重入保护");
        m.currentSrc = "B";
        switching();
        m.requests[0].fail();
        m.paused = false;
        m.requests[1].ok();
        check(run().status === "playing" && m.requests.length === 2, "换源忽略旧请求拒绝");
        m.currentSrc = "C";
        finish(m);
        check(run().status === "ended" && !clicks, "新源不能沿用播放记录");
        Object.assign(m, { paused: false, ended: false, currentTime: 3 });
        run();
        m.dispatchEvent(new Event("seeking"));
        finish(m);
        check(run().status === "ended" && !clicks, "拖至末尾不连播");
        Object.assign(m, { paused: false, ended: false, currentTime: 59.99 });
        check(run().status === "playing" && !clicks, "接近末尾不提前跳转");
        finish(m);
        next.disabled = true;
        button("下一题");
        button("下一节练习");
        const other = button("下一 节 ›");
        other.style.display = "none";
        check(run().status === "ended" && !clicks, "排除禁用隐藏和非章节控件");
        other.style.display = "inline-block";
        next.disabled = false;
        check(run().status === "ambiguous" && !clicks, "章节入口不唯一");
        next.remove();
        other.onclick = () => { if (++clicks === 1) nested = run().status; };
        nested = null;
        check(run().status === "next" && nested === "starting" && clicks === 1, "自然结束切换一次");
        check(recover().status === "next" && recover().status === "next" && clicks === 1,
            "切章回调丢失只重读点击结果");
        check(switching().status === "ended" && recover().status === "ended" && clicks === 1,
            "确认切章后不能重用点击结果");
        check(run().status === "ended" && clicks === 1, "结束后重复轮询不重切");
        Object.assign(m, { paused: false, ended: false, currentTime: 5 });
        run("play", false);
        finish(m);
        check(run("tick", false).status === "ended" && clicks === 1, "关闭连播");
        check(run("play").status === "ended" && run().status === "ended" && clicks === 1,
            "重新开启连播不消费旧结束记录");
        Object.assign(m, { ended: false, currentTime: 0, currentSrc: "", readyState: 0 });
        run();
        Object.assign(m, { currentSrc: "D", readyState: 4 });
        check(run("tick", false).status === "paused" && m.requests.length === 2, "加载时取消连播");
        Object.assign(m, { currentSrc: "", readyState: 0 });
        run("play");
        run("pause");
        Object.assign(m, { currentSrc: "E", readyState: 4 });
        check(run().status === "paused" && m.requests.length === 2, "加载时暂停后不自启");
        check(run("play", true, 0).status === "blocked" && m.requests.length === 2, "无效倍速");
        m.play = () => { throw new Error("模拟拒绝"); };
        check(run("play").status === "blocked" && run().status === "blocked", "同步拒绝");
        let writes = 0;
        m.paused = false;
        Object.defineProperty(m, "playbackRate", { get: () => 1, set() { writes++; } });
        check(run("play").status === "blocked" && run().status === "blocked" && writes === 1,
            "页面拒绝倍速时不反复设置");
        m.remove();
        const original = mock("video");
        original.paused = false;
        check(run("play").status === "playing", "绑定当前播放器");
        original.currentSrc = "another";
        original.paused = true;
        check(run().status === "changed" && recover().status === "changed" && !original.requests.length && clicks === 1,
            "非切章换源不能在恢复时自动播放");
        original.remove();
        const replacement = mock("video");
        check(recover().status === "changed" && !replacement.requests.length && clicks === 1,
            "非切章换节点不能在恢复时自动播放");
        replacement.paused = false;
        run("play");
        finish(replacement);
        check(switching().status === "ended" && clicks === 1, "切章等待不能重复点击");
        return passed;
    } finally {
        host.remove();
    }
}
