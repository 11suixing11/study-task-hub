function portalXuetangTasks(doc, env) {
    const page = new URL(env.url).pathname.replace(/\/$/, '');
    if (/^\/my-courses(?:\/|$)/.test(page)) return null;

    const kinds = ['homework', 'assignment', 'exercise', 'quiz', 'exam', 'test'];
    function classes(names, suffix) {
        const camel = suffix[0].toUpperCase() + suffix.slice(1);
        return names.flatMap(name => ['.' + name + '-' + suffix, '.' + name + '_' + suffix, '.' + name + camel]).join(',');
    }
    const lists = classes([...kinds, 'task'], 'list');
    const chapters = classes(['chapter', 'section', 'leaf'], 'list') +
        ',.course-chapter,.course-chapters,.course-outline,.course-catalog,.chapter,.chapter-content,.chapter-tree';
    const taskItems = classes(kinds, 'item') + ',' + classes([...kinds, 'task'], 'row');
    const items = taskItems + ',' + classes(['chapter', 'section', 'leaf', 'task'], 'item') +
        ',.leaf,.item,.list-item,li,article,tr,[role="listitem"],[role="row"]';
    const heading = /^(?:课程|我的|全部|在线|章节|随堂|课后|单元)?(?:作业|练习|考试|测验|测试|习题)(?:列表|目录)?(?:[（(]\d+[）)])?$/;
    const roots = new Map();
    for (const root of doc.querySelectorAll(lists + ',' + chapters)) {
        if (portalVisible(root)) roots.set(root, root.matches(lists));
    }
    for (const label of doc.querySelectorAll('caption,thead th,h1,h2,h3,h4,.panel-title,.list-title')) {
        if (!portalVisible(label)) continue;
        const text = portalText(label).replace(/\s/g, '');
        const parent = label.closest(items);
        if (parent && !parent.matches('article') && !label.matches('th')) continue;
        const tasks = heading.test(label.matches('th') ? text.replace(/(?:名称|标题)$/, '') : text);
        if (!tasks && !/^(?:课程章节|课程目录|章节目录|章节列表|课程大纲)$/.test(text)) continue;
        const root = label.closest('table,section,article') || label.parentElement;
        if (root && root !== doc.body) roots.set(root, tasks || roots.get(root) || false);
    }

    // 目录只接受本课程下明确的列表路径，排除具体任务、操作入口及当前页。
    const directory = /^(\/(?:learn|courses?|classroom)\/[^/]+(?:\/[^/]+)*)\/(?:homeworks?|assignments?|exercises?|quiz(?:zes)?|exams?|tests?)(?:[-_/]list)?\/?$/i;
    const menus = 'nav,aside,[role="navigation"],[role="tablist"],.course-menu,.course-nav,.course-tabs,.course-sidebar';
    const sections = new Set();
    const directoryLinks = new Set();
    for (const root of [...doc.querySelectorAll(menus), ...roots.keys()]) {
        for (const link of root.querySelectorAll('a')) {
            if (!portalVisible(link) || !heading.test(portalText(link).replace(/\s/g, ''))) continue;
            const href = portalHref(link, env);
            if (!href) continue;
            const url = new URL(href);
            const match = url.pathname.match(directory);
            if (!match) continue;
            directoryLinks.add(link);
            if (page !== match[1] && !page.startsWith(match[1] + '/')) continue;
            if (url.hash || [...url.searchParams.keys()].some(key => !['channel', 'from', 'source'].includes(key))) continue;
            if (page !== url.pathname.replace(/\/$/, '')) sections.add(href);
        }
    }

    const target = /\/(homeworks?|assignments?|exercises?|quiz(?:zes)?|exams?|tests?|problems?|leaf|unit)\/(?:detail\/)?([^/]+)(?:\/(?:detail|view))?\/?$/i;
    const reserved = /^(?:list|index|detail|view|start|submit|answer|create)$/i;
    const otherPath = /\/(?:videos?|notices?|announcements?|discuss(?:ion)?s?|live|courseware|reading)(?:\/|$)/i;
    const action = /^(?:开始|立即|继续|进入|提交|重新)(?:作答|答题|考试|测验|测试|练习|作业)?$/;
    const empty = /^(?:本课程|当前|目前)?(?:暂无|还没有|没有)(?:任何|相关)?(?:作业|练习|考试|测验|测试|习题)(?:和考试|记录|数据)?[。！!]?$/;
    const genericTitle = /^(?:查看|详情|查看详情)$/;
    const names = [...kinds, 'task', 'leaf'];
    const stateSelector = '.state,.status,.submit-status,' + classes(names, 'status') + ',' + classes(names, 'state');
    const titleSelector = '.title,.name,h3,h4,' + classes(names, 'title') + ',' + classes(names, 'name');

    function fields(row, link) {
        const values = {
            title: portalField(row, titleSelector),
            state: portalField(row, stateSelector),
            deadline: portalField(row, '.deadline,.end,.due,.due-date,.due-time,.end-time,.endTime,.end_time'),
            begin: portalField(row, '.begin,.start,.start-time,.startTime,.start_time,.begin-time,.beginTime,.begin_time')
        };
        const table = row.matches('tr') && row.closest('table');
        if (table) {
            const headers = table.querySelectorAll('thead th');
            const cells = row.querySelectorAll('td');
            if (headers.length === cells.length) headers.forEach((header, index) => {
                if (!portalVisible(header) || !portalVisible(cells[index])) return;
                const key = portalText(header);
                const value = portalText(cells[index]);
                if (/名称|标题/.test(key)) values.title ||= value;
                if (/状态/.test(key)) values.state ||= value;
                if (/截止|结束/.test(key)) values.deadline ||= value;
                if (/开始|开放/.test(key)) values.begin ||= value;
            });
        }
        for (const label of row.querySelectorAll('span,time')) {
            if (!portalVisible(label)) continue;
            const text = portalText(label);
            if (/^(?:未开始|进行中|待提交|未提交|已提交|已截止|已结束|未完成|已完成|已批改)$/.test(text)) values.state ||= text;
            values.begin ||= text.match(/^(?:开始|开放)(?:时间)?\s*[：:]\s*(.+)$/)?.[1] || '';
            values.deadline ||= text.match(/^(?:截止|结束)(?:时间)?\s*[：:]\s*(.+)$/)?.[1] || '';
        }
        values.title ||= portalText(link);
        return values;
    }

    const rows = [];
    const seen = new Set();
    let explicitEmpty = false;
    for (const [root, dedicated] of roots) {
        function emptyHint(el) {
            const text = portalText(el).replace(/\s/g, '');
            return empty.test(text) || (dedicated && text === '暂无数据');
        }
        // 章节可以多层嵌套，只解析最内层可见条目，保留无链接的条目以检查缺损。
        const candidates = new Set();
        for (const el of root.querySelectorAll(items + ',a')) {
            if (!portalVisible(el) || el.closest('.pagination,.pager,.el-pagination,.ant-pagination')) continue;
            if (el.matches('tr') && !el.querySelector('td')) continue;
            const parent = el.parentElement.closest(items);
            if (parent && parent !== root && root.contains(parent)) {
                if (el.matches('a') && !el.matches(items)) continue;
                candidates.delete(parent);
            }
            candidates.add(el);
        }
        let hasEmpty = !candidates.size && emptyHint(root);
        for (const hint of root.querySelectorAll('.empty,.empty-state,.no-data,.el-empty__description,p')) {
            if (portalVisible(hint) && emptyHint(hint)) hasEmpty = true;
        }
        for (const row of candidates) {
            if (seen.has(row)) continue;
            if (emptyHint(row)) {
                hasEmpty = true;
                continue;
            }
            const type = portalField(row, '.type,.leaf-type,.leafType,.leaf_type,.tag,.label,.task-type');
            const text = type || portalText(row);
            if (/^(?:视频|公告|讨论|直播|课件|阅读)/.test(type)) continue;
            const links = new Map();
            let other = false;
            let detail = false;
            for (const link of row.matches('a') ? [row] : row.querySelectorAll('a')) {
                if (!portalVisible(link)) continue;
                if (directoryLinks.has(link)) {
                    seen.add(row);
                    other = true;
                    continue;
                }
                const href = portalHref(link, env);
                if (!href) continue;
                const url = new URL(href);
                const path = url.pathname;
                if (otherPath.test(path)) {
                    other = true;
                    continue;
                }
                const match = path.match(target);
                if (!match || reserved.test(match[2]) || path.replace(/\/$/, '') === page) continue;
                if (action.test(portalText(link)) || url.searchParams.has('action')) continue;
                if (!/^(?:leaf|unit)$/i.test(match[1])) detail = true;
                if (!links.has(href) || genericTitle.test(portalText(links.get(href)))) links.set(href, link);
            }
            if (other && !links.size) continue;
            if (!detail && /^(?:视频|公告|讨论|直播|课件|阅读)/.test(text)) continue;
            if (!dedicated && !detail && !row.matches(taskItems) && !/作业|练习|考试|测验|测试|习题/.test(text)) continue;
            if (links.size !== 1) return null;
            const [[url, link]] = links;
            const data = fields(row, link);
            if (!data.title || action.test(data.title) || genericTitle.test(data.title)) return null;
            seen.add(row);
            rows.push({ ...data, url });
        }
        if (dedicated && !hasEmpty && ![...candidates].some(row => seen.has(row))) return null;
        explicitEmpty ||= hasEmpty;
    }
    return rows.length || sections.size || explicitEmpty ? { rows, sections: [...sections] } : null;
}
