function portalXuetangCourses(doc, env) {
    const path = new URL(env.url).pathname;
    if (!/^\/(?:my-courses(?:\/(?:current|projects?))?|project\/[^/]+(?:\/courses)?)\/?$/.test(path)) return null;

    const lists = ".course-list,.courseList,.course_list,.my-course-list,.current-courses,.project-courses";
    const groups = ".my-courses,.project-list,[aria-label='当前课程'],[aria-label='我的课程'],[aria-label='多课程项目']";
    const cards = ".course-card,.courseCard,.course_card,.course-item,.courseItem,.course_item,.course-list-item";
    const items = "li,article,tr,[role='listitem'],.course,.item";
    const headings = "h1,h2,h3,h4,caption,[role='heading']";
    const hints = ".empty,.no-data,.empty-text,.el-empty__description";
    const excluded = "nav,aside,footer,thead,[role='tablist'],.tabs,.pagination,.video-item,.notice-item,"
        + ".recommend,.recommend-list,.recommend-courses,.course-recommend,[aria-label='推荐课程']";
    const ignored = [];
    const visible = el => !el.closest(excluded) && !ignored.some(box => box.contains(el)) && portalVisible(el);

    // 当前课程和推荐课程可能使用相同的卡片，先确定各栏的边界。
    const scopes = new Set();
    for (const el of doc.querySelectorAll([lists, groups, cards, headings, hints].join(","))) {
        if (!visible(el)) continue;
        if (!el.matches(headings)) {
            scopes.add(el);
            continue;
        }
        if (el.closest(cards)) continue;
        const title = portalText(el);
        const header = el.closest("header") || el;
        const next = header.nextElementSibling;
        const parent = header.parentElement;
        const scope = parent === doc.body || next?.matches("ul,ol,table," + lists) ? next : parent;
        if (!scope) continue;
        if (/^(?:推荐课程|课程推荐|猜你喜欢|往期课程|已结束课程)$/.test(title)) ignored.push(scope);
        if (/^(?:我的课程|当前课程|在学课程|多课程项目)$/.test(title)) scopes.add(scope);
    }

    const message = /^(?:暂无(?:当前|在学|正在学习的|学习中的)?课程|暂无多课程项目|(?:您|你)?还没有(?:加入|学习|选择)?(?:任何)?课程)[！。!]?$/;
    const candidates = new Set();
    let empty = false;
    for (const scope of scopes) {
        if (!visible(scope)) continue;
        if (scope.matches(cards)) {
            candidates.add(scope);
            continue;
        }
        if (scope.matches(hints) || !scope.childElementCount) {
            if (message.test(portalText(scope))) empty = true;
            continue;
        }
        const direct = scope.matches(lists) ? ",:scope > a,:scope > div" : "";
        for (const row of scope.querySelectorAll(cards + "," + items + ",p" + direct)) {
            if (!visible(row)) continue;
            if ((!row.childElementCount || row.matches("p," + hints)) && message.test(portalText(row))) empty = true;
            else if (!row.matches("p")) candidates.add(row);
        }
    }

    const courses = [];
    const titleFields = ".course-name,.courseName,.course-title,.courseTitle,.course_name,.course_title";
    const hasVisible = (row, selectors) => Array.from(row.querySelectorAll(selectors)).some(visible);
    const action = /^(?:进入课程|进入学习|继续学习|开始学习|立即学习|去学习|查看课程|查看详情|课程详情)$/;
    for (const row of candidates) {
        // 多课程项目只提取每门子课程，跳过外层分组。
        if (hasVisible(row, cards)) continue;
        if (!row.matches(cards) && (row.closest(cards) || hasVisible(row, items))) continue;
        if (row.matches("tr") && !row.querySelector("td")) continue;

        const links = new Map();
        let unrelated = false;
        for (const link of row.matches("a") ? [row] : row.querySelectorAll("a")) {
            if (!visible(link)) continue;
            const url = portalHref(link, env);
            if (!url) continue;
            const target = new URL(url).pathname;
            if (/\/(?:videos?|notices?|announcements?|chapters?|exams?|exercises?|homework|problem)(?:\/|$)/i.test(target)) {
                unrelated = true;
                continue;
            }
            if (!/^\/(?:learn|course)\/(?!list\/?$|search\/?$)[^/]+(?:\/[^/]+){0,2}\/?$/.test(target)) continue;
            const text = portalText(link);
            if (!links.get(url)) links.set(url, action.test(text) ? "" : text);
        }
        const title = portalField(row, titleFields);
        if (!links.size && unrelated && !title) continue;
        if (links.size !== 1) return null;
        const [[url, label]] = links;
        const name = title || portalField(row, "h2,h3,h4,h5,.title,.name") || label;
        if (!name || action.test(name)) return null;
        courses.push({name, url});
    }
    return courses.length || empty ? courses : null;
}
