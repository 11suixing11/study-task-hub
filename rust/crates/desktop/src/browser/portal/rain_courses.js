function portalRainCourses(doc, env) {
    if (!doc.body) return null;
    const lists = ".classroom-list, .classroomList, .class-list, .course-list, .courseList, .my-classrooms";
    const cards = ".classroom-card, .classroomCard, .classroom-item, .classroomItem, .class-card, .class-item, .course-card, .course-item";
    const ignored = "nav, aside, footer, [role=navigation], .recommend, .discussion-list, .activity-list, .pagination, .el-pagination";
    const headings = /^(?:我的课堂|我的课程|我听的课|我学的课|我加入的(?:课堂|课程)|课堂列表|课程列表|全部课堂|全部课程)(?:\s*[（(]\d+[）)])?$/;
    const groups = new Set(doc.querySelectorAll(lists));
    const excluded = [];
    for (const h of doc.querySelectorAll("h1, h2, h3, [role=heading]")) {
        if (h.closest(ignored) || !portalVisible(h)) continue;
        const title = portalText(h);
        const skip = /^(?:推荐课程|课程推荐|课堂活动|课堂讨论|讨论区|我教的课)$/.test(title);
        if (!skip && !headings.test(title)) continue;
        const heading = h.parentElement.matches("header") ? h.parentElement : h;
        const parent = heading.parentElement;
        const siblings = parent.querySelectorAll(":scope > h1, :scope > h2, :scope > h3, :scope > header, :scope > [role=heading]");
        const group = parent === doc.body || siblings.length > 1 ? heading.nextElementSibling : parent;
        if (!group) continue;
        if (skip) excluded.push(group);
        else if (!group.matches(cards)) groups.add(group);
    }

    const visible = el => !el.closest(ignored) && !excluded.some(area => area.contains(el)) && portalVisible(el);
    const rows = new Set();
    const emptyText = /^(?:您|你|当前)?(?:暂无|没有|还没有|还未|尚未)(?:加入|参加)?(?:任何)?(?:课堂|课程)[。！!~～]?$/;
    const emptyMarkers = ".classroom-empty, .course-empty, .empty, .el-empty, .empty-text, .no-data, [role=status]";
    let empty = false;
    // 无明确目录时只接受独立课堂卡片和专门的空态提示。
    const roots = Array.from(groups).filter(visible);
    if (!roots.length) roots.push(doc.body);
    const items = cards + ", li, article, [role=listitem], tbody tr, :scope > .classroom, :scope > .card, :scope > .item, :scope > a, :scope > div > a";
    for (const root of roots) {
        const scoped = root !== doc.body;
        const candidates = root.querySelectorAll(scoped ? items : cards);
        for (const row of candidates) {
            if (!visible(row)) continue;
            const wrapper = scoped && row.matches("a") && !row.matches(cards) && !groups.has(row.parentElement);
            rows.add(wrapper ? row.parentElement : row);
        }
        for (const el of root.querySelectorAll(scoped ? emptyMarkers + ", p" : emptyMarkers)) {
            if (visible(el) && emptyText.test(portalText(el))) empty = true;
        }
        if (scoped && !candidates.length && emptyText.test(portalText(root))) empty = true;
    }

    const other = /^(?:课堂讨论|讨论(?:区)?|课堂活动|作业(?:和测验)?|测验|考试|加入课堂|创建课堂|添加课程)$/;
    const action = /^(?:学习日志|查看(?:学习日志|详情)?|(?:点击)?进入(?:课堂|课程|学习)?|开始学习|课程详情|课堂详情)$/;
    const unrelated = /[/?#&=](?:discussion|discuss|activity|lesson|homework|exercise|exam|quiz|test|help)(?:[/?#&=]|$)/i;
    const result = [];
    for (const row of rows) {
        // 同一张卡片可能同时命中列表项和内层卡片。
        let parent = row.parentElement;
        while (parent && !rows.has(parent)) parent = parent.parentElement;
        if (parent) continue;
        const label = portalText(row);
        if (emptyText.test(label)) {
            empty = true;
            continue;
        }
        if (other.test(label)) continue;

        let url = "", key = "", linkName = "", otherLinkOnly = false;
        const links = row.matches("a") ? [row] : row.querySelectorAll("a");
        for (const link of links) {
            if (!visible(link)) continue;
            const href = portalHref(link, env);
            if (!href) continue;
            const target = new URL(href);
            if (unrelated.test(target.pathname + target.search + target.hash)) {
                otherLinkOnly = portalText(link) === label;
                continue;
            }
            const route = target.hash.startsWith("#/") ? target.hash.slice(1).split("?")[0] : target.pathname;
            const match = /^\/(?:v2\/web\/|web\/)?(?:studentLog|classroom|course)(?:\/([\w-]+))?(?:\/studentLog)?\/?$/i.exec(route);
            if (!match) continue;
            const id = match[1] || target.searchParams.get("classroom_id") || target.searchParams.get("classroomId");
            if (!id || !/^[\w-]+$/.test(id) || /^(?:index|list|join|create|studentLog)$/i.test(id)) continue;
            const text = portalText(link);
            if (other.test(text)) continue;
            const course = target.origin + "/" + id;
            if (key && key !== course) return null;
            key = course;
            // 同一课堂的卡片和学习日志并列时，优先保留现成的日志链接。
            if (!url || /\/studentLog\b/i.test(route)) url = href;
            if (text && !action.test(text)) linkName = text;
        }
        const title = portalField(row, ".classroom-name, .classroomName, .class-name, .course-name, .courseName, .classroom-title, .course-title")
            || portalField(row, "h2, h3, h4, :scope > .name, .title, .card-title, [role=heading]");
        if (!url && otherLinkOnly && !title && !row.matches(cards)) continue;
        const name = title || linkName;
        if (!url || !name || action.test(name) || other.test(name)) return null;
        result.push({ name, url });
    }
    if (empty) return result.length ? null : [];
    return result.length ? result : null;
}
