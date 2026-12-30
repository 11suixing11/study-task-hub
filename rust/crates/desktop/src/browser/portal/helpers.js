function portalVisible(el) {
    if (!el || el.nodeType !== 1 || !el.isConnected) return false;
    const view = el.ownerDocument.defaultView;
    if (!view) return false;
    for (let node = el; node; node = node.parentElement) {
        if (node.hasAttribute("hidden") || node.hasAttribute("inert") ||
            /^true$/i.test((node.getAttribute("aria-hidden") || "").trim())) return false;
        const css = view.getComputedStyle(node);
        if (css.display === "none" || css.visibility === "hidden" || css.visibility === "collapse" ||
            css.opacity === "0" || css.contentVisibility === "hidden") return false;
        if (css.clipPath === "inset(50%)" || css.clip === "rect(0px, 0px, 0px, 0px)") return false;
        if ((["hidden", "clip"].includes(css.overflowX) && !node.getBoundingClientRect().width) ||
            (["hidden", "clip"].includes(css.overflowY) && !node.getBoundingClientRect().height)) return false;
    }

    // 只检查实际布局尺寸，滚动容器中的行可能在视口之外。
    function rendered(target) {
        return Array.from(target.getClientRects()).some(r => r.height > 0 && (r.width > 0 || el.localName === "br"));
    }
    if (rendered(el)) return true;
    // display:contents 和包裹块级卡片的行内链接可能没有自己的可见框。
    const display = view.getComputedStyle(el).display;
    if (display !== "contents" && display !== "inline") return false;
    for (const child of el.childNodes) {
        if (child.nodeType === 1 && portalVisible(child)) return true;
        if (display === "contents" && child.nodeType === 3) {
            const range = el.ownerDocument.createRange();
            range.selectNodeContents(child);
            if (rendered(range)) return true;
        }
    }
    return false;
}

function portalText(el) {
    const skip = 'script,style,noscript,template,input,textarea,select,option,datalist,output,[role="textbox" i],[contenteditable]:not([contenteditable="false" i])';
    if (!el || el.nodeType !== 1 || el.closest(skip)) return "";
    const parts = [];
    function collect(node) {
        if (node.matches(skip) || !portalVisible(node)) return;
        const display = node.ownerDocument.defaultView.getComputedStyle(node).display;
        const separate = node.localName === "br" || (!display.startsWith("inline") && display !== "contents");
        if (separate) parts.push(" ");
        for (const child of node.childNodes) {
            if (child.nodeType === 3) parts.push(child.nodeValue);
            else if (child.nodeType === 1) collect(child);
        }
        if (separate) parts.push(" ");
    }
    collect(el);
    return parts.join("").replace(/\s+/g, " ").trim();
}

function portalHref(el, env) {
    if (!el || el.nodeType !== 1 || !env || typeof env.url !== "string") return "";

    function unsafeRoute(url) {
        const route = decodeURIComponent(url.pathname + url.search + url.hash);
        if (/%[\da-f]{2}|[\x00-\x1f\x7f\\]|(?:javascript|vbscript|data):/i.test(route)) return true;
        if (/[?&#;](?:[\w-]*token|password|passwd|cookie|session(?:id)?|api[_-]?key|authorization)=/i.test(route)) return true;

        // 数字起点用于分页，时间字段也不是操作指令。
        const path = route.replace(/([?&#])start=(?=\d+(?:[&#]|$))/gi, "$1")
            .replace(/([?&#])(?:start|begin|submit)[_-]?(?:time|date)=/gi, "$1")
            .replace(/([a-z])([A-Z])/g, "$1-$2");
        return /(?:^|[^a-z])(?:log[-_]?out|sign[-_]?out|hand[-_]?in|withdraw|enroll|quit|join|drop|upload|download|reset|cancel|destroy)(?![a-z])/i.test(path) ||
            /(?:^|[^a-z])(?:delete|remove|submit|commit|save|start|begin|attempt|answer|finish)(?:homework|work|course|task|exam|quiz|test|paper|answer)?(?![a-z])/i.test(path) ||
            /(?:^|[^a-z])(?:do|take)[-_]?(?:exam|work|quiz|test|homework)(?![a-z])/i.test(path) ||
            /(?:^|[/?&#=_-])(?:确认|立即|重新)?(?:提交|交卷|作答|答题|删除|退课|退出|注销|开始考试)/.test(route);
    }

    const links = el.matches("a") ? [el] : el.querySelectorAll("a[href]");
    let target = "";
    for (const link of links) {
        if (!portalVisible(link)) continue;
        if (link.isContentEditable || link.matches('[download],[disabled],[aria-disabled="true" i],[onclick]')) return "";
        const raw = (link.getAttribute("href") || "").trim();
        if (!raw || raw === "?" || /[\x00-\x1f\x7f\\]/.test(raw)) return "";
        if (raw.startsWith("#") && !/^#!?\/[^/?#]/.test(raw)) return "";
        if (/^(?:[a-z][\w+.-]*:|\/\/)/i.test(raw) && !/^(?:https:)?\/\/[^@/?#]+(?:[/?#]|$)/i.test(raw)) return "";
        let url;
        try {
            url = new URL(raw, env.url);
            if (url.protocol !== "https:" || url.username || url.password || unsafeRoute(url)) return "";
        } catch {
            return "";
        }
        const label = portalText(link).replace(/\s/g, "");
        if (/^(?:立即|确认|去|继续|重新|点击)?(?:提交|交卷|作答|答题|开始|删除|保存|退课|退出|注销|加入课程|报名|下载)(?:考试|作业|测验|测试|答题|作答|学习|课程|登录|答案|试卷|任务)?$/.test(label) ||
            /^(?:进入|参加|继续)(?:考试|测验|答题|作答)$/.test(label) ||
            /^(?:submit|start|delete|save|logout|signout|finish)(?:exam|quiz|test|assignment)?$/i.test(label)) return "";
        if (target && target !== url.href) return "";
        target = url.href;
    }
    return target;
}

function portalField(row, selectors) {
    if (!row || !selectors) return "";
    for (const field of row.querySelectorAll(selectors)) {
        if (portalVisible(field)) return portalText(field);
    }
    return "";
}
