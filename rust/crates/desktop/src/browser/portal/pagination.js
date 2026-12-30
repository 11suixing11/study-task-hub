function portalNext(doc, env) {
    const pager = [
        ".pagination, .pager, .paging, .pages, .pagebar, .page-bar, .page-nav, .page-list, .pageNav, .pageBox",
        "#pagination, #pager, #pages, .el-pagination, .el-pager, .ant-pagination, .rc-pagination, .ivu-page",
        ".layui-laypage, .van-pagination, .v-pagination, .MuiPagination-root, .ui-pagination, .paginationjs",
        '[aria-label*="分页"], [aria-label*="翻页"], [aria-label*="pagination" i], [aria-label*="page navigation" i]'
    ].join(",");
    const nextClass = ".ant-pagination-next, .rc-pagination-next, .ivu-page-next, .layui-laypage-next, " +
        ".van-pagination__next, .paginationjs-next, .pagination-next, .page-next, .next-page, .pageNext, .nextPage, " +
        ".page_next, .next_page, .nextpage, .btn-next";
    const disabled = '[disabled], [aria-disabled="true" i], .disabled, .disable, .is-disabled, .layui-disabled, ' +
        ".ant-pagination-disabled, .rc-pagination-disabled, .ivu-page-disabled, .van-pagination__item--disabled, .Mui-disabled";
    const current = '[aria-current="page" i], [aria-current="true" i], .current, .cur, .active, .on, .selected, ' +
        ".is-active, .page-current, .current-page, .ant-pagination-item-active, .rc-pagination-item-active, " +
        ".ivu-page-item-active, .layui-laypage-curr, .van-pagination__item--active, .Mui-selected";
    const loading = ".load-more, .loadMore, .loadmore, .load_more, .infinite-scroll, .infinite-scroll-component, " +
        ".infinite-loading-container, .scroll-loading, .van-list__loading";
    const controls = 'a, button, [role="button"], [role="link"]';
    const nextText = /^(?:(?:go to (?:the )?)?next(?:\s*page)?|下\s*一?\s*[页頁]|后一页)\s*[>›»→》]*$/i;
    const moreText = /^(?:(?:点击|继续)?(?:加载|查看)更多|(?:向下)?(?:滚动|滑动|上拉|下拉)(?:到底部)?加载(?:更多)?|(?:load|show) more)(?:课程|作业|数据|内容| results| items)?[.。…]*$/i;
    const endText = /^(?:没有更多(?:了|数据|内容)?|已加载全部|已全部加载|已到底|到底了|no more(?: results| items)?)[.。…]*$/i;
    const here = new URL(env.url);

    function destination(el) {
        if (el.closest("a[download]") || Array.from(el.querySelectorAll("a[download]")).some(portalVisible)) return null;
        const href = portalHref(el, env);
        if (!href) return null;
        const url = new URL(href);
        if (url.protocol !== "https:" || !url.href.startsWith(here.origin + "/") ||
            url.href.split("#")[0] === here.href.split("#")[0]) return null;
        const action = /[/?&=._-](?:api|login|logout|submit|delete|start(?!=\d+(?:&|$))|answer|save)(?:$|[/?&=._-])/i;
        if (action.test(url.pathname + url.search)) return null;
        return href;
    }

    // 外层组件和内层页码条同属一组，页面顶部和底部的分页分别判断。
    const groups = new Map([[doc, []]]);
    for (const el of doc.querySelectorAll(pager)) {
        if (!el.parentElement?.closest(pager) && portalVisible(el)) groups.set(el, []);
    }
    const pageItem = ".page-link, .page-num, .page-number, .page-numbers";
    for (const el of doc.querySelectorAll([current, pageItem, "strong, b, a, button"].join(","))) {
        const parent = (el.closest("li") || el).parentElement;
        if (!parent || groups.has(parent) || el.matches("input, select, textarea, option")) continue;
        if (!parent.matches(".page, #page") && !el.matches(pageItem + ', [aria-current="page" i]') &&
            !(parent.matches("nav") && el.matches(current + ", strong, b"))) continue;
        if (!el.closest(pager) && portalVisible(el) && /^\d+$/.test(portalText(el))) groups.set(parent, []);
    }
    const markers = [controls, nextClass, loading, "[rel]"].join(",");
    for (const el of doc.querySelectorAll(markers + ", [title], [aria-label], nav, li, span, div, p, strong, b, em")) {
        if (el.childElementCount && !el.matches(markers)) continue;
        if (el.matches("input, select, textarea, option") || !portalVisible(el)) continue;
        let root = el;
        while (root && !groups.has(root)) root = root.parentElement;
        groups.get(root || doc).push(el);
    }

    function read(root, elements) {
        const links = new Set();
        const numbers = new Map();
        let page = 0, total = 0, gap = false, ahead = false, end = false;
        let hasPager = root !== doc;
        for (const el of elements) {
            const text = portalText(el);
            const labels = [text, el.getAttribute("aria-label") || "", el.getAttribute("title") || ""];
            const control = el.closest(controls) || el;
            if (endText.test(text)) {
                end = true;
                continue;
            }
            if (el.matches(loading) || labels.some(s => moreText.test(s.trim()))) return null;
            const next = el.matches('[rel~="next" i]') || el.matches(nextClass) ||
                labels.some(s => nextText.test(s.trim())) ||
                (root !== doc && (el.closest(".next") || /^[>›→]$/.test(text))) ||
                (el.matches(".next") && /^[>›»→]$/.test(text));
            const previous = el.matches('[rel~="prev" i]') || /^(?:上一?[页頁]|prev(?:ious)?(?: page)?)$/i.test(text);
            if (next) {
                if (previous) return null;
                const off = el.closest(disabled) || Array.from(el.querySelectorAll(controls))
                    .some(child => portalVisible(child) && child.closest(disabled));
                if (off) end = true;
                else links.add(destination(control));
                continue;
            }
            if (previous) {
                hasPager = true;
                continue;
            }
            if (el.matches('[rel~="last" i]') || /^(?:末页|尾页|最后一页|last page)$/i.test(text)) {
                if (!el.closest(disabled)) ahead = true;
                continue;
            }
            if (root === doc && !/页|^page/i.test(text)) continue;
            const count = text.match(/^(?:第|page)?\s*(\d+)\s*页?\s*(?:\/\s*共?|of|[，,]?\s*共)\s*(\d+)\s*页?$/i);
            const pages = text.match(/^共\s*(\d+)\s*页$/);
            if (count || pages) {
                const n = count ? Number(count[1]) : page;
                const last = Number(count ? count[2] : pages[1]);
                if (!Number.isSafeInteger(last) || !last || (count && !n) || n > last ||
                    (page && page !== n) || (total && total !== last)) return null;
                page = n;
                total = last;
                hasPager = true;
                continue;
            }
            if (root === doc) continue;
            const number = text.match(/^(?:第\s*)?([1-9]\d*)\s*页?$/);
            if (number) {
                const n = Number(number[1]);
                if (!Number.isSafeInteger(n)) return null;
                if (root.contains(el.closest(current)) || (el.matches("strong, b") && !el.closest(controls))) {
                    if (page && page !== n) return null;
                    page = n;
                }
                if (!numbers.has(n)) numbers.set(n, new Set());
                numbers.get(n).add(control);
                gap = false;
            } else if (!el.closest(disabled) && (el.matches(controls) || /^(?:…+|\.{2,}|»|>>|▶|⏭)$/.test(text))) {
                gap = true;
            }
        }

        if (total === 1) end = true;
        for (const n of numbers.keys()) {
            if (total && n > total) return null;
            if (page && n > page) ahead = true;
        }
        if (page) {
            for (const el of numbers.get(page + 1) || []) {
                if (el.closest(disabled)) return null;
                if (el.matches(controls)) links.add(destination(el));
            }
            if (total === page) end = true;
            if (total > page) ahead = true;
        }
        // 页码缺口不可猜测。互相矛盾的信号不能解释为末页。
        if (links.has(null) || links.size > 1 || (end && (links.size || ahead || gap))) return null;
        if (links.size) return links.values().next().value;
        if (ahead || gap) return null;
        if (end || (page && numbers.has(page))) return "";
        return hasPager ? null : undefined;
    }

    const results = new Set();
    for (const [root, elements] of groups) {
        const result = read(root, elements);
        if (result === null) return null;
        if (result !== undefined) results.add(result);
    }
    return results.size > 1 ? null : results.values().next().value || "";
}
