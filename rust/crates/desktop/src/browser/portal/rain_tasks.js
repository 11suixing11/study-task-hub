function portalRainTasks(doc, env) {
    const rows = [];
    const sections = new Set();
    const taskLabel = /^(?:我的|课程|课后|课堂|随堂|在线|单元)?(?:作业|测验|测试|小测|考试|练习)(?:列表|与测验|与考试)?(?:\s*[（(]\d+[）)])?$/;
    const menus = "nav, [role=navigation], [role=tablist], .course-nav, .classroom-nav, .course-menu, .course-tabs, .el-tabs__nav";

    function route(url) {
        const page = new URL(url);
        return /^#\/(?![\/\\])/.test(page.hash) ? new URL(page.hash.slice(1), page) : page;
    }

    const coursePath = /^\/(?:v2\/web\/)?(?:studentLog|course|classroom|courseDetail|classroomDetail)\/([\w-]+)(?=\/|$)/i;
    function courseIds(page) {
        return [page.pathname.match(coursePath)?.[1], ...page.searchParams.getAll("classroomId"),
            ...page.searchParams.getAll("courseId")].filter(Boolean);
    }

    // 目录必须明确归属当前课堂，详情、操作链接和未知参数不参与分流。
    const [current] = courseIds(route(env.url));
    if (current) {
        for (const link of doc.querySelectorAll(":is(" + menus + ") a[href]")) {
            if (!portalVisible(link) || !taskLabel.test(portalText(link))) continue;
            const url = portalHref(link, env);
            if (!url || url === env.url) continue;
            const page = route(url);
            const ids = courseIds(page);
            if (!ids.length || ids.some(id => id !== current)) continue;
            if (Array.from(page.searchParams.keys()).some(key =>
                !["classroomId", "courseId", "tab", "type", "page"].includes(key))) continue;
            const path = page.pathname.replace(coursePath, "").replace(/^\/v2\/web\//i, "/").replace(/\/$/, "");
            const tab = page.searchParams.get("tab") || page.searchParams.get("type") || "";
            if (tab && !/^(?:homework|exercise|quiz|exam|test)$/i.test(tab)) continue;
            if (/^\/(?:homeworks?|exercises?|assignments?|quiz(?:zes)?|exams?|tests?)(?:[-_/]?list)?$/i.test(path) ||
                (!path && tab)) {
                sections.add(url);
            }
        }
    }

    const taskLists = ".homework-list, .homeworkList, .homework_list, .exercise-list, .assignment-list, .quiz-list, .exam-list, .test-list";
    const logs = ".student-log, .studentLog, .log-list, .logList, .learning-log, .student-log-list, .task-list, .activity-list";
    const taskItems = ".homework-item, .homeworkItem, .homework_item, .homework-card, .exercise-item, .assignment-item, .quiz-item, .exam-item, .test-item";
    const logItems = ".log-item, .logItem, .log_item, .student-log-item, .activity-item, .task-item";
    const items = taskItems + ", " + logItems + ", li, article, tbody tr, [role=listitem], .list-item, .item";
    const candidates = new Map();
    let empty = false;

    function emptyMessage(text, dedicated) {
        return /^(?:本课程|该课程)?(?:暂无|还没有|没有)(?:相关)?(?:作业|测验|考试|练习|测试)[！。!]?$/.test(text)
            || (dedicated && /^(?:暂无数据|暂无内容|没有数据)$/.test(text));
    }

    for (const list of doc.querySelectorAll(taskLists + ", " + logs + ", section, main, table, [role=region]")) {
        if (!portalVisible(list)) continue;
        const heading = portalField(list, ":scope > :is(caption,h1,h2,h3,h4), :scope > header > :is(h1,h2,h3,h4)");
        const dedicated = list.matches(taskLists) || taskLabel.test(heading);
        if (!dedicated && !list.matches(logs) && !/^(?:学习日志|课堂动态|课程任务)$/.test(heading)) continue;
        const markers = list.querySelectorAll(".empty, .no-data, .el-empty, .el-table__empty-text, :scope > p");
        if (!list.childElementCount && emptyMessage(portalText(list), dedicated)) empty = true;
        for (const marker of markers) {
            if (portalVisible(marker) && emptyMessage(portalText(marker), dedicated)) empty = true;
        }
        for (const row of list.querySelectorAll(items + ", :scope > a")) {
            if (!portalVisible(row) || row.closest(menus + ", .el-pagination, .pagination")) continue;
            const outer = row.parentElement.closest(items);
            if (outer && list.contains(outer)) continue;
            if (dedicated || !candidates.has(row)) candidates.set(row, dedicated);
        }
    }

    function isDetail(page, expected) {
        if (current && courseIds(page).some(id => id !== current)) return false;
        const path = page.pathname.replace(/\/$/, "");
        if (/\/(?:discussion|activity|start|submit|answer|list|create|edit)(?:\/|$)/i.test(path)
            || page.searchParams.has("action")) return false;
        const detail = /\/(?:student)?(?:homework|exercise|assignment|quiz|test|exam)(?:detail)?(?:\/detail)?$/i;
        if (detail.test(path)) {
            return /[?&](?:homework|exercise|assignment|quiz|test|exam|task)?id=[\w-]+(?:&|$)/i.test(page.search);
        }
        if (expected && /\/(?:task\/[\w-]+|studentLog\/[\w-]+\/\d+)$/i.test(path)) return true;
        return /\/[\w-]+$/.test(path) && !/\/(?:view|new|index)$/i.test(path)
            && detail.test(path.slice(0, path.lastIndexOf("/")));
    }

    // 学习日志混排讨论、课件和课堂活动，任务类型或详情路由须有明确依据。
    for (const [row, dedicated] of candidates) {
        const type = portalField(row, ".type, .log-type, .task-type, .activity-type, .category, .tag")
            || portalField(row, ":scope > span, :scope > strong") || portalText(row);
        if (/^(?:讨论|课堂活动|课堂互动|公告|课件|直播|签到)(?:$|[：:\s])/.test(type)
            || row.matches(".discussion-item, .class-activity, .lesson-item")) continue;
        const expected = dedicated || row.matches(taskItems) || taskLabel.test(type)
            || /^[【\[]?(?:作业|测验|考试|课后作业|随堂测验)[】\]：:\s]/.test(portalText(row));
        const links = row.matches("a") ? [row] : Array.from(row.querySelectorAll("a[href]")).filter(portalVisible);
        if (!links.length && emptyMessage(portalText(row), dedicated)) {
            empty = true;
            continue;
        }
        let url = "";
        let anchor;
        for (const link of links) {
            if (/^(?:开始|提交|去答题|去完成|去作答|重新作答)/.test(portalText(link))) continue;
            const href = portalHref(link, env);
            if (!href || href === env.url || !isDetail(route(href), expected)) continue;
            if (url && url !== href) return null;
            url = href;
            anchor = link;
        }
        if (!url && !expected) continue;
        if (!url) return null;
        const name = portalField(row, ".title, .name, .log-title, .task-title, .homework-title, .quiz-title, .item-title, h3, h4");
        const title = name || portalText(anchor);
        if (!title || (!name && taskLabel.test(title)) || /^(?:详情|(?:查看|进入)(?:详情|作业|测验|考试)?)$/.test(title)) return null;

        // 无字段样式的表格仅在可见列与表头一一对应时取值。
        const table = row.closest("table");
        const heads = table ? Array.from(table.querySelectorAll("thead th")).filter(portalVisible) : [];
        const cells = heads.length ? Array.from(row.querySelectorAll("td")).filter(portalVisible) : [];
        const labels = Array.from(row.querySelectorAll("time, span, p")).filter(portalVisible)
            .map(portalText).filter(text => /^[^：:]{2,6}[：:]\s*\S/.test(text));
        function field(selectors, label) {
            const value = portalField(row, selectors);
            if (value) return value;
            const labeled = labels.find(text => label.test(text.split(/[：:]/, 1)[0]));
            if (labeled || heads.length !== cells.length) return labeled || "";
            const index = heads.findIndex(head => label.test(portalText(head)));
            return index < 0 ? "" : portalText(cells[index]);
        }
        const state = field(".status, .state, .submit-status, .task-status, .homework-status", /^(?:提交|作业)?状态$/);
        const deadline = field(".deadline, .end-time, .endTime, .end_time, .due-time, .due-date", /^(?:截止|结束)(?:时间|日期)?$/);
        const begin = field(".begin, .begin-time, .beginTime, .start-time, .startTime, .start_time", /^(?:开始|开放)(?:时间|日期)?$/);
        if (!name && [state, deadline, begin].some(value => value && title.includes(value))) return null;
        rows.push({title, url, state, deadline, begin});
    }
    return rows.length || sections.size || empty ? {rows, sections: Array.from(sections)} : null;
}
