function portalZhihuishuTasks(doc, env) {
    const rows = [];
    const sections = new Set();
    const lists = '.homework-list,.homeworkList,.homeWorkList,.work-list,.workList,.exam-list,.examList,' +
        '.homework-exam-list,.work-exam-list,.quiz-list,.quizList,.test-list';
    const items = '.homework-item,.homeworkItem,.homeWorkItem,.work-item,.workItem,.exam-item,.examItem,' +
        '.exam-list-item,.examListItem,.exam-card,.quiz-item,.test-item';
    const rowSelector = items + ',li,tr,article,[role="listitem"],.list-item,.task-item,.item,.el-card';
    const menu = '.course-menu,.courseMenu,.course-nav,.courseNav,.course-tabs,.course-sidebar';
    const navSelector = menu + ',nav,[role="navigation"],[role="tablist"],.el-menu';
    const courseCards = '.course-list,.courseList,.course-card,.course-item,.courseItem';
    const ignore = navSelector + ',' + courseCards + ',.el-pagination,.pagination,' +
        '.notice,.announcement,.advertisement,.recommend,.banner,thead,tfoot';
    const label = /^(?:(?:共享课|校内课)[·\-]?)?(?:课程|章节|在线)?(?:作业(?:[与和及/、]?考试)?|考试|测验|测试)(?:列表)?$/;
    const empty = /^(?:暂无|还没有|没有)(?:任何|相关|待完成的?)?(?:课程)?(?:作业(?:[与和或及/、]?考试)?|考试|测验|测试|数据|记录)[。！!]?$/;
    const action = /^(?:开始|去完成|(?:去|进入|开始|继续|立即)?(?:作答|答题|提交|考试|测验|做作业))$/;
    const status = /^(?:未完成|待完成|已完成|未提交|已提交|待提交|未开始|进行中|已结束|已截止|已过期|待批阅|已批阅)$/;
    const visible = (root, selector) => Array.from(root.querySelectorAll(selector)).filter(el => portalVisible(el));
    const compact = el => portalText(el).replace(/\s+/g, '');

    // 只分类 H5 路由，保留 portalHref 返回的完整原链接。
    function route(url) {
        const u = new URL(url);
        const [hash, query = ''] = u.hash.slice(1).split('?');
        const path = (hash || u.pathname).replace(/^!/, '').replace(/\/$/, '').replace(/\.html?$/i, '');
        const params = u.search + '&' + query;
        const course = /[?&]courseId=([^&]+)/i.exec(params)?.[1] ||
            /(?:^|\/)course(?:Home|Detail|Info)?\/([\w-]*\d[\w-]*)/i.exec(path)?.[1];
        const recruit = /[?&]recruitId=([^&]+)/i.exec(params)?.[1];
        const inCourse = course || recruit || /(?:^|\/)course(?:Home|Detail|Info|Index|Study)?$/i.test(path);
        const dest = /(?:^|\/)(?:web|stu(?:dent)?|course)?(?:homeworkexam|workexam|examhomework|homeworks?|works?|exams?|quiz(?:zes)?|tests?|assignments?|tasks?)(?:\/?(list|details?|info|view))?(?:\/(\w*\d\w*))?$/i
            .exec(path.replace(/[-_]/g, ''));
        let kind = '';
        if (dest && !/[?&](?:action|mode|type)=(?:start|submit|answer|do|take|enter)/i.test(params)) {
            const [, view, pathId] = dest;
            const taskId = /[?&](?:homework|work|exam|quiz|test|assignment|task|paper)?id=[^&]+/i.test(params);
            if (/^list$/i.test(view)) kind = taskId ? '' : 'list';
            else if (taskId || pathId) kind = 'task';
            else if (!view) kind = 'list';
        }
        return { course, recruit, inCourse, kind };
    }

    const current = route(env.url);
    function target(link) {
        const url = portalHref(link, env);
        if (!url || url === env.url) return null;
        const page = route(url);
        if ((current.course && page.course && current.course !== page.course) ||
            (current.recruit && page.recruit && current.recruit !== page.recruit)) return null;
        return { url, kind: page.kind };
    }

    // 只认课内导航，不把首页的考试总入口或课程选择卡当作作业。
    for (const nav of visible(doc, navSelector)) {
        if (!nav.matches(menu) && (!current.inCourse || nav.closest('header'))) continue;
        if (nav.closest(courseCards + ',footer')) continue;
        for (const link of visible(nav, 'a[href]')) {
            if (link.closest(courseCards) || !label.test(compact(link))) continue;
            const dest = target(link);
            if (dest?.kind === 'list') sections.add(dest.url);
        }
    }

    const roots = new Set(visible(doc, lists));
    for (const head of visible(doc, 'h1,h2,h3,h4,.page-title,.list-title,caption,th')) {
        const title = compact(head);
        if (head.matches('th')) {
            if (/^(?:作业|考试|测验|测试)(?:名称|标题)$/.test(title)) roots.add(head.closest('table'));
        } else if (label.test(title)) {
            const parent = head.parentElement;
            roots.add(parent.matches('header') ? parent.parentElement : parent);
        }
    }
    if (current.kind === 'list') {
        for (const root of visible(doc, 'main > ul,main > table,main > .el-table,main > [role="list"]')) roots.add(root);
    }

    const candidates = new Set();
    let hasEmpty = false;
    for (const root of roots) {
        if (!root || root.matches('body,html') || root.closest(ignore)) continue;
        const found = visible(root, rowSelector);
        for (const row of found) {
            if (row.matches('article,.el-card') && visible(row, lists + ',table').length) continue;
            candidates.add(row);
        }
        if (root.matches(lists)) {
            for (const child of root.children) {
                if (child.matches('a') && portalVisible(child)) candidates.add(child);
            }
        }
        for (const el of visible(root, '.empty,.no-data,.el-empty,.el-table__empty-text,p')) {
            if (!el.closest(ignore) && empty.test(compact(el))) hasEmpty = true;
        }
        if (!found.length && root.matches(lists) && empty.test(compact(root))) hasEmpty = true;
    }

    for (const row of visible(doc, items)) candidates.add(row);
    for (const row of candidates) {
        if (row.closest(ignore) || (row.matches('tr') && !row.querySelector('td'))) continue;
        if (candidates.has(row.parentElement.closest(rowSelector))) continue;
        const links = row.matches('a') ? [row] : visible(row, 'a[href]');
        if (!links.length && empty.test(compact(row))) {
            hasEmpty = true;
            continue;
        }
        const details = new Map();
        let directory = false;
        for (const link of links) {
            const dest = target(link);
            const text = compact(link);
            if (dest?.kind === 'list' && current.inCourse && links.length === 1 &&
                label.test(text) && compact(row) === text) {
                sections.add(dest.url);
                directory = true;
            } else if (dest?.kind === 'task' && !action.test(text)) {
                if (!details.has(dest.url)) details.set(dest.url, link);
            }
        }
        if (!details.size && !row.matches(items) &&
            (directory || /^(?:课程公告|通知公告|课程资料|学习资料|返回课程|我的考试|考试入口)$/.test(compact(row)))) continue;
        if (details.size !== 1) return null;
        const [[url, link]] = details;
        const table = row.closest('table');
        const heads = table ? visible(table, 'th').map(compact) : [];
        const cells = table ? visible(row, 'td') : [];
        function field(selector, heading, prefix) {
            const value = portalField(row, selector);
            if (value) return value;
            const cell = cells.length === heads.length && cells[heads.findIndex(text => heading.test(text))];
            if (cell) return portalText(cell);
            const el = prefix && visible(row, 'p,span,time').find(node => prefix.test(compact(node)));
            return el ? portalText(el) : '';
        }
        const title = field('.homework-name,.work-name,.exam-name,.examName,.work-title,.homework-title,' +
            '.exam-title,.examTitle,.task-title,.quiz-title,.title,.name,h3,h4',
            /^(?:作业|考试|测验|测试)?(?:名称|标题)$/) || portalText(link);
        const name = title.replace(/\s+/g, '');
        if (!name || action.test(name) || status.test(name) ||
            /^(?:查看(?:详情|作业|考试|测验)?|详情|进入|作业考试|考试列表|作业列表)$/.test(name)) return null;
        rows.push({
            title, url,
            state: field('.status,.state,.exam-status,.examStatus,.exam-state,.work-status,.homework-status', /状态$/, status),
            deadline: field('.deadline,.end-time,.endTime,.exam-end-time,.due-time',
                /(?:截止|结束)(?:日期|时间)?$/, /^(?:截止|结束)(?:日期|时间)?[：:]/),
            begin: field('.start-time,.startTime,.begin-time,.beginTime,.exam-start-time',
                /(?:开始|起始)(?:日期|时间)?$/, /^(?:开始|起始)(?:日期|时间)?[：:]/)
        });
    }
    return rows.length || sections.size || hasEmpty ? { rows, sections: Array.from(sections) } : null;
}
