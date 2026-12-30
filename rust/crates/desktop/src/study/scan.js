function visible(el) {
    if (!el || el.nodeType !== 1 || !el.isConnected) return false;
    const win = el.ownerDocument.defaultView;
    if (!win || !Array.from(el.getClientRects()).some(r => r.width > 0 && r.height > 0)) return false;
    for (let node = el; node; node = node.parentElement) {
        const s = win.getComputedStyle(node);
        if (node.hidden || node.getAttribute("aria-hidden") === "true" || s.display === "none" ||
            s.visibility !== "visible" || s.opacity === "0" || s.contentVisibility === "hidden" ||
            /^rect\(0px,? 0px,? 0px,? 0px\)$/.test(s.clip) || s.clipPath === "inset(50%)") return false;
    }
    return true;
}

function usable(el) {
    if (!visible(el) || el.closest('[inert],[disabled],[aria-disabled="true" i],[aria-readonly="true" i]') ||
        el.matches(":disabled") || el.readOnly || el.ownerDocument.defaultView.getComputedStyle(el).pointerEvents === "none") return false;
    const input = el.control || (el.matches('[role="radio"],[role="checkbox"]') && el.querySelector("input"));
    return !input || !(input.matches(':disabled,[aria-disabled="true" i]') || input.readOnly || input.closest("[inert]"));
}

function documentsForStudy() {
    const docs = [document];
    for (const doc of docs) {
        for (const frame of doc.querySelectorAll("iframe,frame")) {
            if (docs.length >= 16) return docs;
            try {
                const child = visible(frame) && frame.contentDocument;
                if (child && child.body && !docs.includes(child)) docs.push(child);
            } catch {
                // scanStudy 会将无法覆盖的可见子页视为不完整。
            }
        }
    }
    return docs;
}

function blocked(docs, p) {
    try {
        if (!docs.length) return true;
        const gate = [p.block, 'input[type="password"],input[autocomplete="username"],input[autocomplete="one-time-code"]',
            '[id*="captcha" i],[class*="captcha" i],input[name*="verify" i],input[name*="captcha" i]',
            'input[placeholder*="验证码"],iframe[title*="验证"]'].filter(Boolean).join(",");
        const verification = /验证码|(?:人机|安全|确认|身份|滑块|登录)(?:验证|核验|认证)|请.{0,8}(?:验证|核验)|\bcaptcha\b/i;
        const login = /(?:请.{0,6}|重新|未|需要|扫码|账号)登[录陆]|登录.{0,4}(?:过期|失效|超时|后继续)|(?:^|\n)\s*(?:登\s*[录陆]|sign in|log in)\s*(?:\n|$)/i;
        for (const doc of docs) {
            if (!doc.body || Array.from(doc.querySelectorAll(gate)).some(visible)) return true;
            const text = doc.body.innerText;
            if (verification.test(text) || login.test(text) ||
                /(?:确认|确定)要?(?:提交|交卷).{0,4}[吗?？]|是否(?:确认)?(?:提交|交卷)/.test(text)) return true;
            for (const dialog of doc.querySelectorAll('dialog,[role="dialog"],[role="alertdialog"],[aria-modal="true"],.modal')) {
                if (visible(dialog) && !/(?:提交|交卷)成功/.test(dialog.innerText) &&
                    /确认|确定|验证|登录|提交|交卷|confirm|verif/i.test(dialog.innerText)) return true;
            }
        }
        return false;
    } catch {
        return true;
    }
}

function hasReceipt(docs, p) {
    try {
        const selector = [p.receipt, '[role="status"],[role="alert"],.submit-success,.submission-success'].filter(Boolean).join(",");
        for (const doc of docs) {
            for (const el of doc.querySelectorAll(selector)) {
                if (!visible(el) || el.closest('button,a,input,textarea,label,[role="button"],[contenteditable]')) continue;
                const text = el.innerText.trim().replace(/\s+/g, " ");
                const message = text.replace(/^(?:恭喜(?:您|你)?[，,！! ]*)?(?:您(?:的)?|你(?:的)?)?(?:本次)?(?:试卷|答案|答卷|作业|测验|考试|答题)?/, "");
                if (/^(?:已?成功(?:提交|交卷)|已(?:提交|交卷)|(?:提交|交卷)(?:成功|完成)|已完成提交|submitted successfully|submission successful)(?:[。！!.,，]|\s*·\s*得分\s*\d|$)/i.test(message) &&
                    !/失败|未提交|错误|是否|[?？]|请确认|取消|failed/i.test(text)) return !blocked(docs, p);
            }
        }
    } catch {
        return false;
    }
    return false;
}

function scanStudy(docs, p) {
    const questions = [], rows = [];
    const result = { questions, rows, complete: false };
    const stems = new Set(), radioNames = new Set(), totals = [];
    let complete = true, scope = null, size = 0, submit = false;
    const role = '[role="radio"],[role="checkbox"]';
    const choice = 'input[type="radio"],input[type="checkbox"]';
    const fields = 'input,textarea,select,[contenteditable]:not([contenteditable="false"]),[role="textbox"],[role="combobox"],[role="switch"],[role="listbox"],' + role;
    const roots = [p.root, "fieldset,[data-question],[data-question-id],.question,.question-item,.question-card"].filter(Boolean).join(",");
    const titles = [p.title, "legend,[data-stem],.question-title,.stem"].filter(Boolean).join(",");
    const options = [p.option, "label", role].filter(Boolean).join(",");
    const all = (node, selector) => Array.from(node.querySelectorAll(selector)).filter(visible);
    const clean = text => text.replace(/\s+/g, " ").trim();
    const contains = (a, b) => a.contains(b) || b.contains(a);

    function stemText(el) {
        if (el.querySelector("textarea,select," + options)) return "";
        return clean(el.innerText).replace(/^(?:第\s*\d+\s*题\s*[：:、.]?|\d+\s*[、．)）]|\d+\.(?!\d))\s*/, "")
            .replace(/^(?:【|\[|（|\()(?:单选题?|多选题?|判断题?|填空题?)(?:】|\]|）|\))\s*/, "");
    }

    function optionText(el) {
        // 只去掉明确的序号，保留小数、正负号、等号等题面符号。
        return clean(el.innerText || el.getAttribute("aria-label") || "")
            .replace(/^(?:[（(\[][A-Za-z0-9][)）\]]|[A-Za-z][、．.)）:：]|[0-9][、)）]|[0-9][.．](?!\d))\s*/, "");
    }

    function mentionsSlot(text) {
        return text?.includes("第") && text.includes("空");
    }

    function slotHints(field) {
        return [field.getAttribute("aria-label"), field.placeholder].filter(mentionsSlot);
    }

    function validSlot(field, number, labelText) {
        if (!field.matches("input") || field.type !== "text" || field.labels?.length > 1 ||
            field.matches('[type]:not([type="text" i]),[list],[role]:not([role="textbox" i])')) return false;
        // 关联标签只能用于排除冲突，不能代替输入框自身的明确编号。
        const hints = slotHints(field);
        if (!hints.length) return false;
        if (mentionsSlot(labelText)) hints.push(labelText);
        return hints.every(s => /^\s*第\s*(\d+)\s*空\s*$/.exec(s)?.[1] === String(number));
    }

    function readQuestion(root, title, items, fieldsInCard) {
        if (!items.length || items.length > 26 || all(root, "img,canvas,svg,video,audio,object,iframe").length) return false;
        const stem = stemText(title);
        if (!stem || stem.length > 2048) return false;
        const blanks = items.length > 1 && items.every(item => item.type === "text");
        // 隐藏或跳过的控件不能让多空题缩成单空，也不能截掉末尾的空。
        if (fieldsInCard.length !== items.length && (blanks || fieldsInCard.some(field => slotHints(field).length))) return false;
        if (blanks) {
            if (items.length > 12 || root.querySelector('button,[role="button"],[role="slider"],[role="spinbutton"],[role="searchbox"]')) return false;
        } else {
            // 选择题按关联标签排序，填空始终保留输入框在 DOM 中的顺序。
            items.sort((a, b) => {
                const order = (a.label || a.field).compareDocumentPosition(b.label || b.field);
                return (order & 4) ? -1 : (order & 2) ? 1 : 0;
            });
        }
        const controls = [], values = [], slots = [], names = new Set();
        let kind;
        for (const { field, control, label, type } of items) {
            if (!usable(control) || (field.form && field.form !== root.closest("form"))) return false;
            const next = type === "radio" ? "single" : type === "checkbox" ? "multi" : "text";
            if (kind && kind !== next) return false;
            kind = next;
            if (kind === "text") {
                const labelText = blanks ? field.labels?.[0]?.innerText || "" : "";
                const meta = [stem, field.name, field.id, field.placeholder, field.getAttribute("aria-label"), labelText].join(" ");
                if (blanks) {
                    const number = slots.length + 1;
                    if (control !== field || !validSlot(field, number, labelText)) return false;
                    if (field.id && controls.some(input => input.id === field.id)) return false;
                    if (/身份证|证件号|工号|考号|(?:user|student)[-_]?(?:id|name|no|num)|id[-_]?card|\buid\b/i.test(meta)) return false;
                    slots.push(`第${number}空`);
                } else if (items.length !== 1 || !field.matches("input,textarea") || !["text", "textarea"].includes(field.type)) return false;
                if ((field.autocomplete && !/^(on|off)$/.test(field.autocomplete)) ||
                    /账号|帐号|学号|姓名|用户|登录|密码|手机|邮箱|验证码|搜索|查询|(?:user|real|full)[-_]?name|account|student[-_]?(?:id|no)|password|captcha|email|phone|search|login/i.test(meta)) return false;
            } else {
                if (kind === "single" && field.name) names.add(field.name);
                const value = optionText(label || field);
                if (!value || value.length > 1024 || values.includes(value)) return false;
                values.push(value);
            }
            controls.push(control);
        }
        if (kind !== "text" && items.length < 2) return false;
        if (values.length && values.every((s, i) => s.charCodeAt(0) === 65 + i && /^[A-Z] [\p{L}\d]/u.test(s))) {
            for (let i = 0; i < values.length; i++) values[i] = values[i].slice(2);
            if (new Set(values).size !== values.length) return false;
        }
        if (names.size > 1 || new Set(controls).size !== items.length) return false;
        for (const name of names) {
            if (radioNames.has(name)) complete = false;
            radioNames.add(name);
        }
        size += stem.length + values.join("").length + slots.join("").length;
        if (size > 65536 || questions.length >= 200) return false;
        const owner = root.closest("form") || root.ownerDocument;
        if ((scope && owner !== scope) || stems.has(stem)) complete = false;
        scope = owner;
        stems.add(stem);
        questions.push(blanks ? { stem, kind: "blanks", options: values, slots } : { stem, kind, options: values });
        rows.push({ root, controls });
        return true;
    }

    try {
        if (blocked(docs, p) || hasReceipt(docs, p) || docs.length > 16) return result;
        for (const doc of docs) {
            for (const frame of all(doc, "iframe,frame")) {
                if (!docs.includes(frame.contentDocument)) complete = false;
            }
            const text = doc.body.innerText;
            if (text.length > 262144) return result;
            // p.chapter 包含普通按钮，不能据此判断题目是否分页。
            const paging = [p.next, '.pagination,.pager,[aria-label*="分页"],form [rel~="next"],form [rel~="prev"]'].filter(Boolean).join(",");
            if (all(doc, paging).length ||
                /[上下]一?[页题]|(?:第|共|[/／])\s*\d+\s*页|(?:next|previous) (?:page|question)/i.test(text) ||
                /(?:题目|试题|试卷).{0,4}加载(?:中|失败)|加载更多/.test(text)) complete = false;
            for (const m of text.matchAll(/(?:共(?:计|有)?|总计)\s*[:：]?\s*(\d+)\s*[道个]?[小试]?题|(?:题目总数|总题数|题量)\s*[:：]?\s*(\d+)|\d+\s*[/／]\s*(\d+)\s*题/g)) {
                totals.push(Number(m[1] || m[2] || m[3]));
            }
            for (const el of all(doc, "[data-total-questions],[data-question-count]")) {
                totals.push(Number(el.dataset.totalQuestions ?? el.dataset.questionCount));
            }
            const cards = all(doc, roots);
            if (cards.length > 400) return result;
            const groups = new Map(cards.map(root => [root, { heads: [], items: [], fieldsInCard: [] }]));
            for (const head of all(doc, titles)) {
                if (head.closest(options) || head.parentElement?.closest(titles)) continue;
                const group = groups.get(head.closest(roots));
                if (group) group.heads.push(head);
                else complete = false;
            }
            // 题卡和 fieldset 可嵌套。以题干所在层为准，每个控件仅归属一次。
            const active = cards.filter(root => groups.get(root).heads.length);
            for (const card of cards) {
                if (!active.some(root => contains(root, card))) complete = false;
            }
            const nodes = doc.querySelectorAll(fields);
            if (nodes.length > 4096) return result;
            for (const field of nodes) {
                const root = active.findLast(card => card.contains(field));
                const group = groups.get(root);
                if (group) group.fieldsInCard.push(field);
                if (field.matches("input") && ["hidden", "button", "reset", "submit", "image", "search", "password"].includes(field.type)) continue;
                const native = field.matches(choice);
                const custom = !native && field.matches(role);
                const labels = native ? Array.from(field.labels || []).filter(visible) : [];
                const wrapper = native && field.parentElement?.closest(role);
                const shown = visible(field);
                if (!shown && !labels.length && !visible(wrapper)) continue;
                if (!root) {
                    if (field.matches('input[name="search" i],input[role="searchbox"],input[placeholder*="搜索"]')) continue;
                    if (field.closest(".media-controls,.video-controls,[data-media-controls]") && field.matches('input[type="range"],select')) continue;
                    complete = false;
                    continue;
                }
                if ((native && field.matches(role) && field.getAttribute("role") !== field.type) ||
                    (custom && field.matches("input,textarea,select"))) complete = false;
                if (custom && (field.querySelector(choice) || field.closest("label")?.control?.matches(choice) ||
                    field.parentElement?.closest(role))) continue;
                const type = custom ? field.getAttribute("role") : field.type;
                let label = labels[0] || (custom ? field : field.parentElement?.closest(options));
                if (native && !label && visible(wrapper)) label = wrapper;
                if (labels.length > 1 || (label && !root.contains(label)) ||
                    (wrapper && wrapper.getAttribute("role") !== type)) complete = false;
                const control = shown ? field : labels[0] || wrapper;
                group.items.push({ field, control, label, type });
            }
            for (const root of active) {
                const { heads, items, fieldsInCard } = groups.get(root);
                if (heads.length !== 1 || !readQuestion(root, heads[0], items, fieldsInCard)) complete = false;
                for (const opt of all(root, options)) {
                    if (!items.some(({ field, label }) => opt.contains(field) || (label && contains(opt, label)))) complete = false;
                }
            }
            if (p.submit && all(doc, p.submit).some(el => (el.closest("form") || doc) === scope)) submit = true;
        }
        result.complete = complete && questions.length > 0 && totals.every(n => n === questions.length) &&
            (scope.nodeType === 1 || totals.length > 0 || submit);
    } catch {
        result.complete = false;
    }
    return result;
}
