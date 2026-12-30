function runStudy(docs, p, cmd) {
    const stopped = () => blocked(docs, p) || hasReceipt(docs, p);
    const nonempty = s => typeof s === "string" && s.trim().length > 0;

    function snapshot({questions, rows, complete}, previous) {
        const {expected, answers} = cmd;
        if (cmd.op === "fill" && cmd.requireComplete === true && complete !== true) return "incomplete";
        if (!Array.isArray(expected) || questions.length !== expected.length) return "changed";
        for (const [i, q] of questions.entries()) {
            const e = expected[i];
            if (!e || q.stem !== e.stem || q.kind !== e.kind || !Array.isArray(q.options) || !Array.isArray(e.options)
                || q.options.length !== e.options.length
                || q.options.some((option, j) => option !== e.options[j])) return "changed";
            if (q.kind === "blanks") {
                if (q.options.length || !Array.isArray(q.slots) || !Array.isArray(e.slots)
                    || q.slots.length < 2 || q.slots.length > 12 || q.slots.length !== e.slots.length)
                    return "changed";
                for (const [j, slot] of q.slots.entries()) {
                    if (slot !== `第${j + 1}空` || slot !== e.slots[j]) return "changed";
                }
            } else if ("slots" in q || "slots" in e) return "changed";
        }
        if (!questions.length || !Array.isArray(answers) || answers.length !== questions.length)
            return "incomplete";
        if (rows.length !== questions.length) return "unsupported";
        if (previous && (complete !== previous.complete || changedRows(rows, previous.rows))) return "changed";
    }

    function changedRows(rows, previous) {
        return rows.some(({root, controls}, i) => {
            const row = previous[i];
            return row.root !== root || controls.length !== row.controls.length
                || controls.some((el, j) => el !== row.controls[j]);
        });
    }

    function fits(el, value) {
        return nonempty(value) && !/\r/.test(value) && (el.tagName !== "INPUT" || !/\n/.test(value))
            && (el.maxLength < 0 || value.length <= el.maxLength) && value.length >= el.minLength;
    }

    // 使用控件所在窗口的原型 setter，让 React 在 input 时观察到值的变化。
    function setText(el, value) {
        const view = el.ownerDocument.defaultView;
        const ctor = el.tagName === "INPUT" ? view.HTMLInputElement : view.HTMLTextAreaElement;
        Object.getOwnPropertyDescriptor(ctor.prototype, "value").set.call(el, value);
        return view;
    }

    function checkBlanks(q, controls, answer, inside, afterWrite) {
        if (controls.length !== q.slots.length) return "unsupported";
        if (answer.length !== controls.length) return "incomplete";
        const values = controls.map(el => el.value);

        // 初次检查整组，之后每次事件都核对全部值，防止联动清空或改写手填项。
        function verify() {
            for (const [i, el] of controls.entries()) {
                if (!inside(el) || el.tagName !== "INPUT" || el.type !== "text" || el.readOnly
                    || (i && !(controls[i - 1].compareDocumentPosition(el) & 4))) return "unsupported";
                const numbers = [el.getAttribute("aria-label"), el.placeholder]
                    .map(label => /^\s*第\s*(\d+)\s*空\s*$/.exec(label)?.[1]).filter(Boolean);
                if (!numbers.length || numbers.some(n => n !== String(i + 1))) return "unsupported";
                const value = answer[i];
                if (!fits(el, value) || el.value !== values[i] || el.validity.customError) return "incomplete";
                if (!afterWrite || el.value !== "") {
                    if (el.value !== value || !el.validity.valid) return "incomplete";
                } else if (el.hasAttribute("pattern")) {
                    // 在脱离页面的副本上按浏览器的 pattern 规则预检，避免试写真实控件。
                    const probe = el.cloneNode(false);
                    probe.value = value;
                    if (!probe.validity.valid) return "incomplete";
                }
            }
        }

        let failure = verify();
        if (failure || !afterWrite) return failure;
        if (stopped()) return "blocked";
        for (const [i, el] of controls.entries()) {
            if (values[i] !== "") continue;
            values[i] = answer[i];
            const view = setText(el, values[i]);
            for (const type of ["input", "change"]) {
                el.dispatchEvent(new view.Event(type, {bubbles: true}));
                if (afterWrite()) return;
                failure = verify();
                if (failure) return failure;
            }
        }
    }

    function choiceState(el, type) {
        if (el.tagName === "INPUT") {
            if (el.type !== type || el.indeterminate) return null;
            return el.checked;
        }
        if (el.getAttribute("role") !== type || el.closest("a[href]")
            || (el.tagName === "BUTTON" && el.type !== "button")) return null;
        const value = el.getAttribute("aria-checked");
        return value === "true" ? true : value === "false" ? false : null;
    }

    // 仅传入 afterWrite 时补空缺。最终计数和提交都走同一个只读核对分支。
    function check(q, row, answer, afterWrite) {
        if (!Array.isArray(answer) || !answer.length || !answer.every(nonempty)) return "incomplete";
        const {root, controls} = row;
        const inside = el => el && el.isConnected && root.contains(el) && usable(el)
            && el.getAttribute("aria-readonly") !== "true";
        if (!nonempty(q.stem) || !docs.includes(root.ownerDocument) || !visible(root))
            return "unsupported";

        if (q.kind === "blanks") return checkBlanks(q, controls, answer, inside, afterWrite);
        if (q.kind === "text") {
            const [el] = controls;
            if (controls.length !== 1 || q.options.length || !inside(el) || el.readOnly
                || !(el.tagName === "TEXTAREA" || (el.tagName === "INPUT" && el.type === "text")))
                return "unsupported";
            const [value] = answer;
            if (answer.length !== 1 || !fits(el, value)) return "incomplete";
            if (afterWrite && el.value === "") {
                if (stopped()) return "blocked";
                const view = setText(el, value);
                el.dispatchEvent(new view.Event("input", {bubbles: true}));
                if (afterWrite()) return;
                if (inside(el) && el.value === value) {
                    el.dispatchEvent(new view.Event("change", {bubbles: true}));
                    if (afterWrite()) return;
                }
            }
            return el.value === value && el.validity.valid ? null : "incomplete";
        }

        if (q.kind !== "single" && q.kind !== "multi") return "unsupported";
        const {options} = q;
        const wanted = new Set(answer);
        if (controls.length !== options.length || !options.every(nonempty)
            || new Set(options).size !== options.length || wanted.size !== answer.length)
            return "ambiguous";
        if ((q.kind === "single" && answer.length !== 1)
            || answer.some(text => !options.includes(text))) return "incomplete";

        const type = q.kind === "single" ? "radio" : "checkbox";
        const inputs = controls.map(el => el.tagName === "LABEL" ? el.control : el);
        if (new Set(inputs).size !== inputs.length) return "ambiguous";
        function clickTarget(el) {
            if (inside(el)) return el;
            if (!el || el.tagName !== "INPUT" || visible(el) || el.matches(":disabled")
                || el.getAttribute("aria-disabled") === "true" || el.getAttribute("aria-readonly") === "true")
                return null;
            const label = el.closest("label");
            return inside(label) && label.control === el ? label : null;
        }
        // 先检查整组，已有额外选项时不能点单选或补多选。点击可能同步改变其他选项。
        function safeGroup() {
            return inputs.every((el, i) => {
                if (!clickTarget(el) || (controls[i] !== el && !inside(controls[i]))) return false;
                const state = choiceState(el, type);
                return state === false || (state === true && wanted.has(options[i]));
            });
        }
        if (!safeGroup()) return "incomplete";
        for (const [i, el] of inputs.entries()) {
            if (!wanted.has(options[i]) || choiceState(el, type)) continue;
            if (!afterWrite) return "incomplete";
            // 同表单同名的单选可能跨题，避免浏览器顺带清除其他已选值。
            if (type === "radio" && el.tagName === "INPUT" && el.name
                && [...el.getRootNode().querySelectorAll('input[type="radio"]:checked')]
                    .some(other => other.name === el.name && other.form === el.form)) return "ambiguous";
            if (stopped()) return "blocked";
            clickTarget(el).click();
            if (afterWrite()) return;
            if (!safeGroup() || !choiceState(el, type)) return "incomplete";
        }
    }

    function submit(rows) {
        const candidates = selector => docs.flatMap(d => [...d.querySelectorAll(selector)]).filter(visible);
        if (candidates(p.next).length) return {status: "incomplete"};
        // 原生控件的 form 属性可指向祖先以外的表单。无表单时也必须同一文档。
        function formOf(el) {
            if (el.tagName === "LABEL") el = el.control;
            if (!("form" in el)) return el.closest("form");
            return el.form || (el.hasAttribute("form") ? undefined : null);
        }
        const doc = rows[0].root.ownerDocument;
        const form = formOf(rows[0].controls[0]);
        const related = el => el.ownerDocument === doc && formOf(el) === form;
        if (form === undefined || !rows.every(({root, controls}) => {
            const parent = root.closest("form");
            return (!parent || parent === form) && controls.every(related);
        })) return {status: "ambiguous"};
        const buttons = candidates(p.submit).filter(related);
        if (buttons.length !== 1) return {status: "ambiguous"};
        const [button] = buttons;
        const native = button.tagName === "BUTTON" || button.tagName === "INPUT";
        const role = button.getAttribute("role") ?? (native ? "button" : null);
        if (!usable(button) || !button.isConnected
            || (native && button.type !== "submit" && button.type !== "button")
            || role !== "button"
            || button.closest('dialog,[role="dialog"],[role="alertdialog"],[aria-modal="true"],a[href]'))
            return {status: "unsupported"};
        const label = (button.tagName === "INPUT" ? button.value : button.innerText).replace(/\s/g, "");
        const aria = button.getAttribute("aria-label");
        if ((aria && aria.replace(/\s/g, "") !== label)
            || !/^(交卷|提交(作业|试卷|答卷|答案|测验|测试|考试|练习))$/.test(label))
            return {status: "ambiguous"};
        if (stopped()) return {status: "blocked"};
        button.click();
        return {status: "sent", count: rows.length};
    }

    let observer;
    try {
        if (!docs.length || blocked(docs, p)) return {status: "blocked"};
        if (cmd.op === "receipt") return {status: hasReceipt(docs, p) ? "confirmed" : "pending"};
        if (cmd.op === "scan") {
            const {questions, complete} = scanStudy(docs, p);
            return {status: "scanned", questions, complete: complete === true};
        }
        if (cmd.op !== "fill" && cmd.op !== "submit") return {status: "unsupported"};
        if (hasReceipt(docs, p)) return {status: "blocked"};

        let scan = scanStudy(docs, p);
        let failure = snapshot(scan);
        if (failure) return {status: failure};
        if (cmd.op === "fill") {
            // 同步事件可能替换下一题。普通 value/checked 写入没有 DOM 记录，无需逐题重扫。
            if (typeof MutationObserver !== "undefined") {
                observer = new MutationObserver(() => {});
                for (const doc of docs) observer.observe(doc, {
                    subtree: true, childList: true, attributes: true, characterData: true
                });
            }
            // 整页异常必须中止，不能和单题未匹配一样跳过。
            function afterWrite() {
                if (stopped()) failure = "blocked";
                else if (!observer || observer.takeRecords().length)
                    failure = snapshot(scanStudy(docs, p), scan);
                return failure;
            }
            for (const [i, q] of scan.questions.entries()) {
                const reason = check(q, scan.rows[i], cmd.answers[i], afterWrite);
                if (failure) return {status: failure};
                if (reason === "blocked") return {status: reason};
            }
            if (stopped()) return {status: "blocked"};
            const current = scanStudy(docs, p);
            failure = snapshot(current, scan);
            if (failure) return {status: failure};
            scan = current;
        } else if (scan.complete !== true) return {status: "incomplete"};

        let count = 0;
        for (const [i, q] of scan.questions.entries()) {
            const reason = check(q, scan.rows[i], cmd.answers[i]);
            if (!reason) count++;
            else if (cmd.op === "submit") return {status: reason};
        }
        return cmd.op === "fill" ? {status: "filled", count} : submit(scan.rows);
    } catch {
        return {status: "unsupported"};
    } finally {
        observer?.disconnect();
    }
}
