function portalChaoxingCourses(doc, env) {
    const lists = '.course-list, .courseList, #courseList';
    const cards = '.course, .course-item, .courseItem, .course-card, .courseCard';
    const names = '.course-name, .courseName, .course-title';
    const titles = 'h2, h3, h4';
    const markers = `${cards}, ${names}, .course-cover`;
    const excluded = 'nav, aside, footer, #workList, .work-list, .workList, .task-list, #examList, .exam-list, .examList';
    const courseLink = 'a[href]';
    const action = /^(?:(?:进入|查看|学习|开始学习|进入学习)(?:课程)?|(?:课程)?封面|课程详情)$/;
    const noCourses = /^(?:(?:暂无|没有)(?:相关|任何)?课程|(?:您|你)?还没有(?:加入|添加)?(?:任何)?课程)[。！!~～]?$/;

    function visible(el) {
        return !el.closest(excluded) && portalVisible(el);
    }

    // 无关入口返回空串，课程专属入口缺少标识时整页不完整。
    function courseUrl(link) {
        const url = portalHref(link, env);
        if (!url) return '';
        const target = new URL(url);
        const path = target.pathname.replace(/^\/mooc-ans\//i, '/');
        if (/^\/(?:mooc2\/)?courses?\/[\w-]*\d[\w-]*(?:\/home)?\/?$/i.test(path)) return url;
        const detail = /^\/(?:visit\/stucoursemiddle|mycourse\/studentcourse|(?:mooc2\/)?courses?\/(?:study|detail|home|view))\/?$/i.test(path);
        if (!detail && !/^\/(?:mooc2\/)?courses?\/?$/i.test(path)) return '';
        if (/[?&](?:courseid|clazzid|id)=[^&]+/i.test(target.search)) return url;
        return detail ? null : '';
    }

    const roots = new Set(Array.from(doc.querySelectorAll(lists)).filter(visible));
    for (const heading of doc.querySelectorAll('h1, h2, h3, table > caption')) {
        const sibling = heading.nextElementSibling;
        const root = sibling && sibling.matches('ul, ol, table') ? sibling : heading.parentElement;
        if (!root.matches('main, section, ul, ol, table') || !visible(heading) || !visible(root)) continue;
        if (!/^(?:我的课程|课程列表|我学的课(?:程)?|已加入的课程)$/.test(portalText(heading))) continue;
        if (!root.querySelector(lists)) roots.add(root);
    }
    if (!roots.size) {
        for (const message of doc.querySelectorAll('.null-data')) {
            if (visible(message) && noCourses.test(portalText(message))) return [];
        }
        return null;
    }

    function courseRow(part) {
        let row;
        for (let node = part; !roots.has(node); node = node.parentElement) {
            if (node.matches(cards)) row = node;
            else if (!row && node.matches('li, article, tr')) row = node;
            if (!row && roots.has(node.parentElement) && node.parentElement.matches(lists)) row = node;
        }
        return row;
    }

    const entries = new Map();
    let empty = false;
    for (const root of roots) {
        if (!root.childElementCount && noCourses.test(portalText(root))) empty = true;
        for (const message of root.querySelectorAll('.null-data, .empty, p')) {
            if (!visible(message) || (message.matches('p') && message.parentElement !== root)) continue;
            const text = portalText(message);
            if (noCourses.test(text) || (message.matches('.null-data') && text === '暂无数据')) empty = true;
        }
        // 封面和名称常分属两个链接，先定位共同的课程条目。
        for (const part of root.querySelectorAll(`${markers}, ${courseLink}, ${titles}`)) {
            if (roots.has(part) || !visible(part)) continue;
            const row = courseRow(part);
            if (!row) continue;
            const url = part.matches(courseLink) ? courseUrl(part) : '';
            if (url === null) return null;
            if (!url && !part.matches(markers)) {
                if (part.matches(titles) && row.matches('li, article')
                    && !Array.from(row.querySelectorAll(courseLink)).some(visible)) return null;
                continue;
            }
            const entry = entries.get(row) || { url: '', links: [] };
            if (url && entry.url && entry.url !== url) return null;
            if (url) {
                entry.url = url;
                entry.links.push(part);
            }
            entries.set(row, entry);
        }
    }

    const courses = [];
    for (const [row, { url, links }] of entries) {
        if (!url) return null;
        const title = row.matches(names) ? portalText(row) : portalField(row, names);
        const name = title || portalField(row, titles) || links.map(portalText).find(text => text && !action.test(text));
        if (!name || action.test(name)) return null;
        courses.push({ name, url });
    }
    if (empty) return courses.length ? null : [];
    return courses.length ? courses : null;
}
