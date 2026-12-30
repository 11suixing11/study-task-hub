function portalChaoxingTasks(doc, env) {
    const visible = (root, selector) => Array.from(root.querySelectorAll(selector)).filter(portalVisible);
    const ignore = '.course-list,.courseList,#courseList,.course-cover,.course-item,.notice,.notice-item,.announcement,.advert,.ad,.pagination,.pager';
    const listSelector = '#workList,.work-list,.workList,.task-list,#examList,.exam-list,.examList,.quiz-list';
    const rowSelector = 'li,article,tr,[role="listitem"],.work-item,.workItem,.work-row,.exam-item,.examItem,.exam-row,.task-item,.task-row,.quiz-item,.item';
    const titleSelector = '.work-name,.workName,.work-title,.workTitle,.exam-name,.examName,.exam-title,.examTitle,.task-name,.task-title,.quiz-title,.title,.name,h2,h3,h4';
    const emptySelector = '.null-data,.no-data,.empty,.empty-state';
    const empty = /^(?:当前|本课程)?(?:暂无|尚无|还没有|没有|无)(?:相关|任何)?(?:作业|考试|测验|任务)(?:记录|数据)?[！!。~～]*$/;
    const label = /^(?:课程|我的|全部|在线|章节)?(作业|考试|测验)(?:列表)?(?:\s*[（(]\d+[）)])?$/;
    const directory = /\/(work|homework|task|exam|test|quiz)(?:\/(list|index|getAllWork|(?:work|exam|test|quiz|task)[-_]?list))?(?:\.html?|\.do)?\/?$/i;
    const hasDetail = url => ['id','workId','workid','examId','examid','testId','testid','quizId','taskId','paperId','examRelationId']
        .some(key => url.searchParams.has(key));
    const actionPath = /(?:do|take)[_-]?(?:homework|work|exam|quiz|test)|start|begin|attempt|answer|submit|delete|remove/i;
    const actionLabel = /^(?:去|立即|继续|重新)?(?:开始|作答|答题|提交|交卷)(?:作业|考试|测验|作答|答题)?$/;
    const rows = [];
    const sections = new Set();

    // 目录必须来自课程导航，且文字、路径和已有的课程标识一致。
    const current = new URL(env.url);
    const course = url => url.searchParams.get('courseId') || url.searchParams.get('courseid') ||
        url.pathname.match(/\/course\/(\d+)(?:\/|$)/i)?.[1];
    const group = url => url.searchParams.get('classId') || url.searchParams.get('classid');
    const menu = '.course-menu,.courseMenu,#courseMenu,.course-nav,.courseNav,#courseNav,.course-tabs,.course-sidebar';
    for (const nav of visible(doc, menu + ',nav,[role="navigation"]')) {
        if (nav.closest(ignore) || (!nav.matches(menu) && !course(current) && !/\/(?:my)?course\//i.test(current.pathname))) continue;
        for (const link of visible(nav, 'a[href]')) {
            const kind = label.exec(portalText(link));
            if (!kind || link.closest(ignore)) continue;
            const href = portalHref(link, env);
            if (!href || href === env.url) continue;
            const target = new URL(href);
            const path = directory.exec(target.pathname);
            if (!path || target.hash || hasDetail(target) || actionPath.test(target.pathname) || /detail|enter/i.test(target.pathname)) continue;
            if (['action','start','submit','doWork'].some(key => target.searchParams.has(key))) continue;
            if ((kind[1] === '作业') !== /^(work|homework|task)$/i.test(path[1])) continue;
            if ([course, group].some(id => id(current) && id(target) && id(current) !== id(target))) continue;
            sections.add(href);
        }
    }

    // 语义列表需要相邻的专属标题或表头，不能仅凭全页链接推断。
    const outside = ignore + ',nav,[role="navigation"],' + menu;
    const lists = new Set(visible(doc, listSelector).filter(el => !el.closest(outside)));
    for (const block of visible(doc, 'section,ul,ol,table,[role="list"]')) {
        if (block.closest(outside)) continue;
        const before = block.previousElementSibling;
        const heading = before && before.matches('h1,h2,h3,h4,[role="heading"]') && portalVisible(before)
            ? portalText(before) : '';
        if (label.test(heading) || label.test(portalField(block, ':scope > h1,:scope > h2,:scope > h3,:scope > h4,:scope > caption')) ||
            (block.matches('table') && visible(block, 'th').some(th => /^(作业|考试|测验)(名称|标题)$/.test(portalText(th))))) lists.add(block);
    }

    function readRow(row) {
        const links = new Map();
        for (const link of row.matches('a') ? [row] : visible(row, 'a[href]')) {
            if (link.closest(ignore)) continue;
            const href = portalHref(link, env);
            if (!href) continue;
            const url = new URL(href);
            if (!/\/(?:work|homework|task|exam|exam-ans|test|quiz)(?:[./_-]|$)/i.test(url.pathname)) continue;
            const path = directory.exec(url.pathname);
            if ((path && (path[2] || !hasDetail(url))) || actionPath.test(url.pathname)) continue;
            const caption = portalText(link);
            if (!actionLabel.test(caption) && !links.has(href)) links.set(href, caption);
        }
        if (links.size !== 1) return null;
        const [[url, text]] = links;
        const table = row.matches('tr') && row.closest('table');
        const columns = table ? visible(table, 'th').map(portalText) : [];
        const cells = table ? visible(row, 'td') : [];
        const parts = visible(row, 'span,time,p,td,dd,.time,.work-time').map(portalText);
        function field(selector, header, prefix) {
            const cell = cells[columns.findIndex(name => header.test(name))];
            return portalField(row, selector) || (cell && portalText(cell)) || (prefix && parts.find(value => prefix.test(value))) || '';
        }
        const title = field(titleSelector, /^(?:作业|考试|测验)?(?:名称|标题)$/) || text;
        if (!title || label.test(title) || actionLabel.test(title) || /^(?:去|立即)?(?:查看|进入|完成|详情)(?:考试|测验|作业|详情|作答|答题)?$/.test(title)) return null;
        const state = field('.status,.state,.work-status,.workStatus,.work-state,.workState,.exam-status,.task-status',
            /状态$/, /^(?:未开始|进行中|未完成|已完成|未提交|已提交|待批阅|已批阅|已截止|已结束|已过期)$/);
        const deadline = field('.deadline,.end,.end-time,.endTime,.work-end,.due-time', /截止|结束/, /^(?:截止|结束)(?:时间|日期)?\s*[:：]/);
        const begin = field('.begin,.begin-time,.beginTime,.start,.start-time,.startTime', /开始|起始/, /^(?:开始|起始)(?:时间|日期)?\s*[:：]/);
        return {title, url, state, deadline, begin};
    }

    const containers = Array.from(lists);
    for (const list of containers) {
        if (containers.some(other => other !== list && other.contains(list))) continue;
        const entries = visible(list, rowSelector + ',:scope > a,:scope > div').filter(row => {
            if (row.closest(outside + ',thead,tfoot,' + emptySelector) || list.contains(row.parentElement.closest(rowSelector))) return false;
            if (row.matches('tr')) return !!row.querySelector('td');
            if (row.matches(rowSelector + ',a')) return true;
            return !row.querySelector(rowSelector) && row.querySelector('a,' + titleSelector);
        });
        if (!entries.length) {
            const blank = visible(list, emptySelector).some(el => empty.test(portalText(el)) || portalText(el) === '暂无数据');
            if (!blank && !empty.test(portalText(list))) return null;
            continue;
        }
        for (const entry of entries) {
            const row = readRow(entry);
            if (!row) return null;
            rows.push(row);
        }
    }
    if (!containers.length && !sections.size &&
        !visible(doc, '.null-data').some(el => !el.closest(outside) && empty.test(portalText(el)))) return null;
    return {rows, sections: Array.from(sections)};
}
