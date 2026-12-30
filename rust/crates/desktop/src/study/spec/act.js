function testAct() {
    const saved = {scanStudy, blocked, hasReceipt};
    const host = document.createElement("section");
    const p = {submit: "[data-act-submit]", next: "[data-act-next]"};
    let passed = 0, clicks = 0, sends = 0;
    function verify(ok) {
        if (!ok) throw new Error("作答测试未通过 " + (passed + 1));
        passed++;
    }
    function add(tag, parent = host, type) {
        const el = document.createElement(tag);
        if (type) el.type = type;
        parent.append(el);
        return el;
    }
    function action(text, attribute = "data-act-submit") {
        const button = add("button", host, "button");
        button.setAttribute(attribute, "");
        button.textContent = text;
        button.addEventListener("click", () => sends++);
        return button;
    }

    document.body.append(host);
    try {
        // 仅替换本次同步测试的扫描结果和页面状态，控件、事件和可见性走实际 DOM。
        const questions = [
            {stem: "甲", kind: "single", options: ["东", "西"]},
            {stem: "乙", kind: "multi", options: ["春", "夏", "秋"]},
            {stem: "丙", kind: "text", options: []},
            {stem: "丁", kind: "text", options: []}
        ];
        const expected = JSON.parse(JSON.stringify(questions));
        const answers = [["西"], ["秋", "春"], ["合成 <b>"], ["上\n下"]];
        const rows = questions.map(q => {
            const root = add("div");
            const controls = q.options.map(() => {
                const el = add("input", root, q.kind === "single" ? "radio" : "checkbox");
                el.addEventListener("click", () => clicks++);
                return el;
            });
            return {root, controls};
        });
        const [east, west] = rows[0].controls;
        east.name = west.name = "act-spec";
        const [spring, summer, autumn] = rows[1].controls;
        spring.checked = true;
        const line = add("input", rows[2].root, "text");
        const area = add("textarea", rows[3].root);
        rows[2].controls.push(line);
        rows[3].controls.push(area);
        // 模拟受控输入对实例 value 的跟踪，直接给实例赋值会让 input 看不到变化。
        let updates = 0;
        for (const el of [line, area]) {
            const native = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value");
            let tracked = el.value;
            Object.defineProperty(el, "value", {
                configurable: true, get: native.get,
                set(value) { native.set.call(this, value); tracked = this.value; }
            });
            el.addEventListener("input", () => {
                if (tracked !== el.value) updates++;
                tracked = el.value;
            });
        }
        const events = [];
        for (const type of ["input", "change"]) {
            host.addEventListener(type, e => {
                if (e.target === line || e.target === area) events.push(type);
            });
        }
        const send = action("提交作业");
        let complete = false, locked = false, received = false;
        scanStudy = () => ({questions, rows, complete});
        blocked = () => locked;
        hasReceipt = () => received;
        const run = (op, extra) => runStudy([document], p, {op, expected, answers, ...extra});
        function refuse(status, extra) {
            const before = sends;
            const result = run("submit", extra);
            verify(result.status === status && sends === before && Object.keys(result).length === 1);
        }

        const scan = run("scan");
        verify(scan.status === "scanned" && !scan.complete && !("rows" in scan)
            && JSON.stringify(scan.questions) === JSON.stringify(expected));
        verify(run("receipt").status === "pending");
        verify(run("fill", {expected: [...expected].reverse()}).status === "changed" && !clicks);
        const strict = {requireComplete: true};
        for (const state of [false, undefined, 1]) {
            complete = state;
            verify(run("fill", strict).status === "incomplete" && !clicks && !events.length && !line.value && !area.value);
        }
        complete = false;
        const partial = run("fill", {answers: [...answers.slice(0, 3), null]});
        verify(partial.status === "filled" && partial.count === 3 && area.value === "");
        verify(west.checked && !east.checked && spring.checked && !summer.checked && autumn.checked && clicks === 2);
        verify(line.value === answers[2][0] && events.join() === "input,change");
        verify(updates === 1);
        verify(run("fill").count === 4 && area.value === answers[3][0]);
        verify(updates === 2);
        verify(run("fill").count === 4 && clicks === 2 && events.join() === "input,change,input,change");
        refuse("incomplete");
        complete = true;

        questions[0].options.reverse();
        refuse("changed");
        questions[0].options.reverse();
        questions[0].kind = "multi";
        refuse("changed");
        questions[0].kind = "single";
        questions[2].stem += " ";
        refuse("changed");
        questions[2].stem = expected[2].stem;
        refuse("incomplete", {answers: [...answers.slice(0, 3), null]});
        refuse("ambiguous", {answers: [answers[0], ["春", "春"], ...answers.slice(2)]});
        refuse("incomplete", {answers: [answers[0], ["秋", "春 "], ...answers.slice(2)]});
        summer.checked = true;
        refuse("incomplete");
        autumn.checked = false;
        verify(run("fill").count === 3 && summer.checked && !autumn.checked && clicks === 2);
        summer.checked = false;
        refuse("incomplete");
        autumn.checked = true;
        east.checked = true;
        refuse("incomplete");
        verify(run("fill").count === 3 && east.checked && !west.checked && clicks === 2);
        west.checked = true;
        line.value += " ";
        refuse("incomplete");
        verify(run("fill").count === 3 && line.value === answers[2][0] + " ");
        line.value = answers[2][0];

        const next = action("下一页", "data-act-next");
        refuse("incomplete");
        next.hidden = true;
        const second = action("交卷");
        refuse("ambiguous");
        second.hidden = true;
        send.disabled = true;
        refuse("unsupported");
        send.disabled = false;
        send.textContent = "取消提交作业";
        refuse("ambiguous");
        send.textContent = "提交作业";
        send.type = "reset";
        send.setAttribute("role", "button");
        refuse("unsupported");
        send.type = "button";
        send.removeAttribute("role");
        send.setAttribute("aria-label", "取消提交作业");
        refuse("ambiguous");
        send.removeAttribute("aria-label");
        host.setAttribute("role", "dialog");
        refuse("unsupported");
        host.removeAttribute("role");
        locked = true;
        refuse("blocked");
        locked = false;
        const sent = run("submit");
        verify(sent.status === "sent" && sent.count === 4 && sends === 1 && clicks === 2);
        verify(run("receipt").status === "pending");
        received = true;
        verify(run("receipt").status === "confirmed" && run("fill").status === "blocked");
        refuse("blocked");
        received = false;

        const sheet = add("form");
        const other = add("form");
        sheet.id = "act-spec-sheet";
        other.id = "act-spec-other";
        other.append(send);
        refuse("ambiguous");
        for (const row of rows) sheet.append(row.root);
        refuse("ambiguous");
        host.append(send);
        refuse("ambiguous");
        sheet.append(send);
        send.setAttribute("form", other.id);
        refuse("ambiguous");
        send.removeAttribute("form");
        other.append(rows[3].root);
        refuse("ambiguous");
        sheet.append(rows[3].root);
        let unrelated = 0;
        other.append(second);
        second.hidden = false;
        second.addEventListener("click", () => unrelated++);
        verify(run("submit").status === "sent" && sends === 2 && unrelated === 0);

        west.checked = false;
        autumn.checked = false;
        line.value = "";
        area.value = "";
        west.disabled = true;
        autumn.hidden = true;
        line.readOnly = true;
        area.maxLength = 1;
        verify(run("fill").count === 0 && clicks === 2 && !line.value && !area.value);
        west.disabled = false;
        west.addEventListener("click", e => e.preventDefault(), {once: true});
        line.readOnly = false;
        line.addEventListener("change", () => { line.value = ""; }, {once: true});
        verify(run("fill").count === 0 && clicks === 3 && !west.checked && !line.value);
        autumn.hidden = false;
        west.addEventListener("click", () => { locked = true; }, {once: true});
        verify(run("fill").status === "blocked" && clicks === 4 && !autumn.checked && !line.value);
        locked = false;

        let labels = 0;
        function wrap(el, text) {
            const label = add("label", el.parentElement);
            label.textContent = text;
            label.append(el);
            el.hidden = true;
            label.addEventListener("click", e => { if (e.target === label) labels++; });
            return label;
        }
        const label = wrap(autumn, "秋");
        area.maxLength = 10;
        autumn.disabled = true;
        verify(run("fill").count === 3 && !autumn.checked && labels === 0);
        autumn.disabled = false;
        label.hidden = true;
        verify(run("fill").count === 3 && !autumn.checked && labels === 0);
        label.hidden = false;
        verify(run("fill").count === 4 && autumn.checked && labels === 1);
        rows[1].controls[2] = label;
        autumn.checked = false;
        verify(run("fill").count === 4 && autumn.checked && labels === 2);
        wrap(west, "西");
        west.checked = false;
        verify(run("fill").count === 4 && west.checked && labels === 3 && clicks === 7);
        host.append(send);
        send.setAttribute("form", sheet.id);
        verify(run("submit").status === "sent" && sends === 3 && unrelated === 0 && labels === 3);

        // 仅改变扫描结果，不产生 DOM 记录。末题写完后仍须重扫，不能返回已填数量。
        area.value = "";
        area.addEventListener("change", () => { complete = false; }, {once: true});
        const late = run("fill", strict);
        verify(late.status === "incomplete" && !("count" in late) && area.value === answers[3][0]);

        // 独立页面使用真实扫描器，检查事件中途变更时是否已停在下一次写入之前。
        const doc = add("iframe").contentDocument;
        const page = doc.body;
        let scans = 0;
        scanStudy = (...args) => {
            scans++;
            return saved.scanStudy(...args);
        };
        function paper(numbered = false) {
            page.innerHTML = `<form>
                <fieldset><legend>首题</legend><input></fieldset>
                <fieldset><legend>选择</legend><label><input type="checkbox">春</label><label><input type="checkbox">秋</label></fieldset>
                <fieldset><legend>末题</legend>${numbered
                    ? '<input placeholder="第1空"><input placeholder="第2空">' : '<input>'}</fieldset>
            </form>`;
            const {questions: expected, complete} = scanStudy([doc], p);
            verify(complete && expected.length === 3);
            const answers = [["甲"], ["春", "秋"], numbered ? ["乙", "丙"] : ["乙"]];
            const [first, left, right, last, end] = page.querySelectorAll("input");
            function fill(extra = strict) {
                scans = 0;
                return runStudy([doc], p, {op: "fill", expected, answers, ...extra});
            }
            return {first, left, right, last, end, fill};
        }
        const showPager = () => page.insertAdjacentHTML("beforeend", '<button data-act-next>下一页</button>');
        const plain = paper();
        verify(plain.fill().count === 3 && scans === 2);
        const stable = paper();
        stable.first.addEventListener("input", () => stable.first.setAttribute("aria-invalid", "false"));
        verify(stable.fill().count === 3);
        const paged = paper();
        showPager();
        verify(paged.fill().status === "incomplete" && !paged.first.value && !paged.left.checked && !paged.last.value);
        verify(paged.fill({}).count === 3);

        const paging = paper();
        paging.first.addEventListener("input", showPager);
        verify(paging.fill().status === "incomplete" && paging.first.value && !paging.left.checked && !paging.last.value);

        const options = paper();
        options.first.addEventListener("change", () => { options.right.nextSibling.data = "冬"; });
        verify(options.fill().status === "changed" && !options.left.checked && !options.right.checked && !options.last.value);

        const title = paper();
        title.left.addEventListener("click", () => { title.last.previousElementSibling.textContent = "新题"; });
        verify(title.fill({}).status === "changed" && title.left.checked && !title.right.checked && !title.last.value);

        const replaced = paper();
        const replacement = replaced.last.cloneNode();
        replaced.first.addEventListener("input", () => replaced.last.replaceWith(replacement));
        verify(replaced.fill().status === "changed" && replacement.isConnected && !replaced.left.checked
            && !replaced.last.value && !replacement.value);

        const slots = paper(true);
        slots.left.addEventListener("click", () => { slots.end.placeholder = "第3空"; });
        verify(slots.fill().status === "incomplete" && !slots.right.checked && !slots.last.value && !slots.end.value);
        const between = paper(true);
        between.last.addEventListener("input", showPager);
        verify(between.fill().status === "incomplete" && between.last.value && !between.end.value);

        scanStudy = () => { throw new Error("合成异常"); };
        refuse("unsupported");
        verify(sends === 3);
        return passed;
    } finally {
        scanStudy = saved.scanStudy;
        blocked = saved.blocked;
        hasReceipt = saved.hasReceipt;
        host.remove();
    }
}
