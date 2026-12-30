// 空白页离线夹具。答案只使用本地匹配结果的形状，未命中为 null。
function testBlanks() {
    const p = profile("demo");
    const frame = document.createElement("iframe");
    frame.style.cssText = "width:800px;height:480px;border:0";
    const field = (stem, body) => `<fieldset><legend>${stem}</legend>${body}</fieldset>`;
    const slot = n => `<input type="text" aria-label="第 ${n} 空">`;
    const numbered = n => Array.from({length: n}, (_, i) => slot(i + 1)).join("");
    const pair = slot(1) + '<input type="text" placeholder="第　2 空">';
    const stem = "按顺序填写";
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    let passed = 0, clicks = 0, scenario;
    function check(ok, step) {
        if (!ok) throw new Error(`多空/${scenario}/${step}`);
        passed++;
    }

    document.body.append(frame);
    try {
        const page = frame.contentDocument.body;
        const docs = [frame.contentDocument];
        page.addEventListener("click", event => {
            if (event.target.closest("[data-study-submit]")) clicks++;
        }, true);
        function mount(name, html) {
            scenario = name;
            // 不创建表单，提交只会点击夹具中的普通按钮。
            page.innerHTML = html + '<button type="button" data-study-submit>提交作业</button>';
            return [...page.querySelectorAll("input")];
        }
        function run(op, status, args = {}) {
            const before = clicks;
            const result = runStudy(docs, p, {op, ...args});
            check(result.status === status, `${op} 应返回 ${status}`);
            check(clicks - before === (status === "sent" ? 1 : 0), `${op} 提交次数`);
            return result;
        }
        function open(name, answers = [["乙", "甲"]], html = field(stem, pair)) {
            const inputs = mount(name, html);
            const {questions: expected, complete} = run("scan", "scanned");
            check(complete === true && expected.length === answers.length, "完整读题");
            const act = (op, status, extra) => run(op, status, {expected, answers, ...extra});
            const fill = count => check(act("fill", "filled").count === count, "按题计数");
            const values = () => inputs.map(el => el.value);
            return {inputs, expected, act, fill, values};
        }

        const max = open("十二空", [Array.from({length: 12}, (_, i) => String(12 - i))], field(stem, numbered(12)));
        const scan = scanStudy(docs, p);
        const slots = Array.from({length: 12}, (_, i) => `第${i + 1}空`);
        check(scan.complete && scan.rows.length === 1 && same(scan.questions, max.expected), "两次扫描一致");
        check(same(max.expected[0].slots, slots), "连续编号上限");
        check(scan.rows[0].controls.length === 12 &&
            max.inputs.every((el, i) => scan.rows[0].controls[i] === el), "按 DOM 顺序绑定控件");
        max.fill(1);
        check(max.values().every((value, i) => value === String(12 - i)), "两位数空位顺序");

        for (const [name, body] of [
            ["十三空", numbered(13)], ["无编号", "<input><input>"], ["缺少编号", slot(1) + "<input>"],
            ["从零开始", slot(0) + slot(1)], ["倒序", slot(2) + slot(1)],
            ["重复编号", slot(1) + slot(1)], ["跳号", slot(1) + slot(3)],
            ["非完整标注", slot(1) + '<input type="text" placeholder="填写第2空">'],
            ["标注冲突", slot(1) + '<input type="text" aria-label="第2空" placeholder="第3空">'],
            ["隐藏末空", pair + '<input type="text" placeholder="第3空" hidden>'],
            ["只读", slot(1) + '<input type="text" placeholder="第2空" readonly>'],
            ["禁用", slot(1) + '<input type="text" placeholder="第2空" disabled>'],
            ["非文本输入", slot(1) + '<input type="number" placeholder="第2空">'],
            ["多行文本", slot(1) + '<textarea placeholder="第2空"></textarea>'],
            ["自定义控件", slot(1) + '<div role="textbox" contenteditable aria-label="第2空">待填</div>'],
        ]) {
            mount(name, field(stem, body));
            const invalid = scanStudy(docs, p);
            check(!invalid.complete && !invalid.questions.some(q => q.kind === "blanks"), "拒绝识别");
        }

        const mixed = field(stem, pair + slot(3)) + field("普通单空", '<input type="text">') + field("另一组", pair);
        const paper = open("混合题与重复值", [["乙", "甲", "乙"], ["丙"], ["同", "同"]], mixed);
        const [first, single, last] = paper.expected;
        check(first.stem === stem && first.kind === "blanks" && same(first.options, []) &&
            same(first.slots, ["第1空", "第2空", "第3空"]), "题型与标注规范化");
        check(single.kind === "text" && same(single.options, []) && !("slots" in single), "普通单空不变");
        check(last.kind === "blanks" && same(last.slots, ["第1空", "第2空"]), "每题独立编号");
        const edits = [], changes = [];
        paper.inputs.forEach((el, i) => {
            el.addEventListener("input", () => edits.push(i));
            el.addEventListener("change", () => changes.push(i));
        });
        paper.inputs[1].value = "甲";
        paper.fill(3);
        paper.fill(3);
        check(same(paper.values(), ["乙", "甲", "乙", "丙", "同", "同"]), "保序且不去重");
        check(same(edits, [0, 2, 3, 4, 5]) && same(changes, edits), "只为新填的空触发事件");
        check(clicks === 0, "反复填入不提交");
        check(paper.act("submit", "sent").count === 3, "显式提交整卷一次");
        run("receipt", "pending");
        page.insertAdjacentHTML("beforeend", "<output data-study-receipt>提交成功</output>");
        run("receipt", "confirmed");
        paper.act("submit", "blocked");
        const next = open("新一轮需单独提交");
        next.fill(1);
        check(clicks === 1, "新一轮不沿用提交");
        run("receipt", "pending");
        page.insertAdjacentHTML("beforeend", '<button type="button" class="next-question">下一题</button>');
        next.act("submit", "incomplete");

        // 同一题干和答案文字也不能跨题型复用旧快照。
        const choice = open("同题干改为多选", [["乙", "甲"]], field(stem,
            '<label><input type="checkbox">乙</label><label><input type="checkbox">甲</label>'));
        check(choice.expected[0].kind === "multi", "多选识别");
        choice.act("fill", "changed", {expected: next.expected});
        check(choice.inputs.every(el => !el.checked), "多空快照不能勾选");
        const blanks = open("同题干改为多空");
        blanks.act("fill", "changed", {expected: choice.expected});
        check(same(blanks.values(), ["", ""]), "多选快照不能填空");

        const partial = open("一题未匹配", [null, ["丙"], ["同", "同"]], mixed);
        partial.fill(2);
        partial.act("submit", "incomplete");
        check(same(partial.values(), ["", "", "", "丙", "同", "同"]), "未命中不影响其他题");
        for (const [name, answer] of [
            ["少一项", ["乙"]], ["多一项", ["乙", "甲", "丙"]],
            ["空白项", ["乙", "　"]], ["非字符串", ["乙", 2]], ["非数组", "乙|甲"],
        ]) {
            const q = open(name, [answer]);
            q.fill(0);
            q.act("submit", "incomplete");
            check(same(q.values(), ["", ""]), "无效答案不部分填入");
        }

        const manual = open("末空手动冲突");
        manual.inputs[1].value = "手写";
        manual.fill(0);
        manual.act("submit", "incomplete");
        check(same(manual.values(), ["", "手写"]), "保留手工值且不补前空");

        const order = open("顺序不同");
        order.fill(1);
        order.act("submit", "incomplete", {answers: [["甲", "乙"]]});
        check(same(order.values(), ["乙", "甲"]), "提交只读逐空核对");
        const swapped = [{...order.expected[0], slots: ["第2空", "第1空"]}];
        order.act("submit", "changed", {expected: swapped});
        order.inputs[0].value = "";
        order.act("fill", "changed", {expected: swapped});
        check(order.inputs[0].value === "", "旧编号快照不得填入");

        for (const [name, change] of [
            ["题干变化", () => { page.querySelector("legend").textContent = "更改后的题目"; }],
            ["编号变化", el => { el.placeholder = "第3空"; }],
            ["增加空位", el => el.insertAdjacentHTML("afterend", slot(3))],
            ["交换控件", el => el.parentElement.insertBefore(el, el.previousElementSibling)],
            ["控件变为只读", el => { el.readOnly = true; }],
        ]) {
            const q = open(name);
            q.fill(1);
            change(q.inputs[1]);
            q.act("submit", "changed");
        }

        const replaced = open("输入事件替换同编号控件");
        const [source, old] = replaced.inputs;
        const replacement = old.cloneNode(true);
        source.addEventListener("input", () => old.replaceWith(replacement));
        replaced.act("fill", "changed");
        check(replacement.isConnected && !old.value && !replacement.value, "停止写入新旧控件");
        replaced.act("submit", "incomplete");

        const reverted = open("页面回写");
        let reset = false;
        reverted.inputs[1].addEventListener("change", () => {
            reverted.inputs[0].value = "";
            reset = true;
        });
        reverted.fill(0);
        check(reset && reverted.inputs[0].value === "", "后空事件清除前空后整题回读失败");
        reverted.act("submit", "incomplete");
        check(reverted.inputs[0].value === "", "提交阶段不修补");

        const login = open("填入时需登录");
        login.inputs[0].addEventListener("input", () => {
            page.insertAdjacentHTML("beforeend", '<div class="login-dialog">请重新登录</div>');
        });
        login.act("fill", "blocked");
        check(login.inputs[1].value === "", "阻断后停止后续写入");
        run("scan", "blocked");
        login.act("submit", "blocked");
        const verify = open("提交前需验证");
        verify.fill(1);
        page.insertAdjacentHTML("beforeend", '<div class="geetest_panel">安全验证</div>');
        verify.act("submit", "blocked");
        return passed;
    } finally {
        frame.remove();
    }
}
