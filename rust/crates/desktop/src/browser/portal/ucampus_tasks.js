function portalUcampusTasks(doc, env) {
    function classes(names, suffix) {
        return names.map(name => '.' + name + '_' + suffix + ',.' + name + '-' + suffix).join(',');
    }

    const kinds = ['homework', 'work', 'task', 'test', 'quiz', 'exam', 'assignment'];
    const lists = classes(kinds, 'list');
    const catalogs = '.course_catalog,.course-catalog,.courseCatalog,#courseCatalog,.catalog_list,.catalog-list,.courseware_list,.courseware-list';
    const menus = '.course_nav,.course-nav,.course_menu,.course-menu,.course_tabs,.course-tabs';
    const taskItems = classes(kinds, 'item');
    const items = 'li,article,tr,dl,.item,.row,.catalog_item,.catalog-item,.courseware_item,.courseware-item,' + taskItems;
    const titles = '.title,.name,h3,h4,' + classes(kinds, 'title') + ',' + classes(kinds, 'name');
    const statuses = '.state,.status,' + classes(kinds, 'status');
    const noise = '.ad,.advert,.banner,.promo,.promotion,.recommend,.uai,.u-campus-ai,.u_campus_ai,.my_course_list,.pagination,.pager,.page_list';
    const taskLabel = /^(?:我的|课程|单元|在线|全部)?(?:作业(?:[与和及/]?(?:测试|测验|考试))?|测试|测验|考试)(?:列表)?(?:[(（]\d+[)）])?$/;
    const emptyText = /^(?:暂无|没有|尚无|还没有|暂时没有|暂未布置)(?:任何)?(?:作业(?:[与和及/]?(?:测试|测验|考试))?|测试|测验|考试|任务|必学课件|数据|记录)[。！!]?$/;
    const action = /^(?:立即|马上|去|重新|继续|开始|进入|提交|作答|答题|做题|做|学习|完成|练习|考试|测验|测试|作业|播放|交卷)+$/;
    const generic = /^(?:查看(?:详情|作业|测试)?|详情|更多|必学|必修)$/;
    const rows = [], sections = new Set(), seen = new Set();
    let empty = false;

    function usable(el) {
        return portalVisible(el) && !el.closest(noise);
    }

    function routeId(url, name) {
        const query = url.searchParams;
        return query.get(name + 'Id') || query.get(name + 'id') || query.get(name + '_id');
    }

    function courseId(url) {
        return routeId(url, 'course') ||
            url.pathname.match(/\/(?:mycourse|course)\/(\d+)(?:\/|$)/i)?.[1];
    }

    const page = new URL(env.url);
    const course = courseId(page);
    const classId = routeId(page, 'class');
    const inCourse = course || /\/(?:mycourse|course)(?:\/|$)/i.test(page.pathname);

    // 目录仅允许课程定位参数，详情必须有具体条目标识。
    function destination(href, courseMenu) {
        if (!href || href === page.href) return '';
        const url = new URL(href);
        if (/^(?:uai|ai)\./i.test(url.hostname) || /\/(?:uai|ai|promo|recommend)\//i.test(url.pathname)) return 'skip';
        const target = courseId(url);
        const group = routeId(url, 'class');
        if ((course && target && course !== target) || (classId && group && classId !== group)) return 'skip';
        if (url.hash || /\/(?:start|submit|answer|attempt|do|play|take|enter)/i.test(url.pathname) ||
            /[?&](?:action|submit|start|answer|attempt|do)=|[?&](?:mode|type)=(?:do|start|answer|submit)/i.test(url.search)) return '';
        const match = url.pathname.match(/\/(?:my|course)?(homework|work|task|assignment|test|exam|quiz|courseware|ware|lesson|unit|content)(?:[\/_-]?(list|index|detail|info|view))?(?:\/([\w-]+))?\/?$/i);
        if (!match) return '';
        const ware = /^(?:courseware|ware|lesson|unit|content)$/i.test(match[1]);
        const list = /^(?:index|list)$/i.test(match[2]);
        const id = match[3];
        if (id && !/\d/.test(id) && !match[2]) return '';
        if (!id && (!match[2] || list) && !ware && inCourse &&
            (courseMenu || target || group || /\/(?:mycourse|course)\//i.test(url.pathname)) &&
            /^(?:\?(?:(?:course_?id|class_?id|termId)=[\w-]+&?)+)?$/i.test(url.search)) return 'list';
        const detailId = /[?&](?:id|(?:homework|work|assignment|test|exam|quiz|task|paper|courseware|ware|lesson|unit|content|chapter|section)_?id)=[\w-]+(?:&|$)/i;
        if (list || (!id && !detailId.test(url.search))) return '';
        return ware ? 'ware' : 'task';
    }

    function field(row, selector, label) {
        const value = portalField(row, selector);
        if (value) return value;
        const table = row.matches('tr') && row.closest('table');
        if (table) {
            const headers = [...table.querySelectorAll('tr:first-child th')].filter(usable);
            const index = headers.findIndex(el => label.test(portalText(el)));
            const cell = [...row.children].filter(usable)[index];
            if (cell) return portalText(cell);
        }
        for (const el of row.querySelectorAll('span,time,p,dd')) {
            if (usable(el) && label.test(portalText(el))) return portalText(el);
        }
        return '';
    }

    function isEmpty(text, kind) {
        return emptyText.test(text) && (kind !== 'catalog' || !/数据|记录/.test(text));
    }

    const scopes = new Map();
    for (const el of doc.querySelectorAll(lists)) scopes.set(el, 'tasks');
    for (const el of doc.querySelectorAll(catalogs)) scopes.set(el, 'catalog');
    for (const heading of doc.querySelectorAll('h1,h2,h3,h4,caption,th,.list_title,.list-title')) {
        if (!usable(heading)) continue;
        const label = portalText(heading).replace(/\s/g, '');
        const table = heading.matches('caption,th');
        let kind;
        if (taskLabel.test(label) || (table && /^(作业|测试|测验|考试)(名称|标题)$/.test(label))) kind = 'tasks';
        else if (label === '必学课件') kind = 'required';
        else if (/^(课程目录|课程课件)$/.test(label)) kind = 'catalog';
        else continue;
        const root = table ? heading.closest('table') :
            heading.parentElement.matches('section,article') ? heading.parentElement : heading.nextElementSibling;
        if (root && !root.matches('a') && (!scopes.has(root) || kind === 'required')) scopes.set(root, kind);
    }
    if (inCourse) {
        for (const el of doc.querySelectorAll(menus + ',nav')) {
            if (!scopes.has(el)) scopes.set(el, 'menu');
        }
    }

    // 只解析最内层列表。行内的链接由该行统一判断，避免将操作按钮当作另一条任务。
    function belongs(row, root, candidates) {
        for (let parent = row.parentElement; parent && parent !== root; parent = parent.parentElement) {
            if (scopes.has(parent) || (row.matches('a') && candidates.has(parent))) return false;
        }
        return true;
    }

    for (const [root, kind] of scopes) {
        // An unpopulated list may have zero height while another tab already says “暂无作业”.
        // Neither the adjacent message nor the lack of rows confirms this list is empty.
        if (kind === 'tasks' && !root.closest(noise + ',[hidden],[inert],[aria-hidden="true"]')
            && !root.childElementCount && !root.textContent.trim()
            && root.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return null;
        if (!usable(root)) continue;
        const catalog = kind !== 'tasks';
        if (kind === 'menu' || kind === 'catalog') {
            const courseMenu = kind === 'catalog' || root.closest(menus + ',' + catalogs);
            for (const link of root.querySelectorAll('a[href]')) {
                if (!usable(link) || !taskLabel.test(portalText(link).replace(/\s/g, ''))) continue;
                const url = portalHref(link, env);
                if (destination(url, courseMenu) === 'list') sections.add(url);
            }
            if (kind === 'menu') continue;
        }

        const selector = items + ',a' + (root.matches(lists) ? ',:scope > div' : '');
        const candidates = new Set([...root.querySelectorAll(selector)].filter(usable));
        let listEmpty = !candidates.size && isEmpty(portalText(root), kind);
        let hasRows = false;
        for (const el of root.querySelectorAll('.empty,.no_data,.no-data,.empty-state,p')) {
            if (usable(el) && isEmpty(portalText(el), kind)) listEmpty = true;
        }
        for (const row of candidates) {
            if (!belongs(row, root, candidates)) continue;
            if (row.matches('tr') && !row.querySelector('td')) continue;
            if ([...row.querySelectorAll(items)].some(usable)) continue;
            const text = portalText(row);
            if (/U\s*校园\s*AI|^(?:推广|广告|推荐课程)/i.test(text)) continue;
            if (isEmpty(text, kind)) {
                listEmpty = true;
                continue;
            }
            if (!row.matches(items + ',a') && !row.querySelector('a,' + titles)) continue;
            const required = (kind === 'required' || /必学|必修/.test(text)) && !/[非不]必[学修]|选学|选修/.test(text);
            const links = row.matches('a') ? [row] : [...row.querySelectorAll('a[href]')].filter(usable);
            const details = new Map();
            let ignored = false, hasTask = false;
            for (const link of links) {
                const url = portalHref(link, env);
                const type = destination(url, catalog);
                if (type === 'skip' || (catalog && type === 'ware' && !required)) ignored = true;
                if (catalog && type === 'list' && !row.matches(taskItems) && !required) ignored = true;
                if (type === 'task') hasTask = true;
                if (type !== 'task' && !(type === 'ware' && required)) continue;
                const name = portalText(link);
                if (action.test(name.replace(/\s/g, ''))) continue;
                if (!details.get(url) || generic.test(details.get(url))) details.set(url, name);
            }
            if (!details.size && ignored && !hasTask) continue;
            if (catalog && !hasTask && !required && !row.matches(taskItems) && !/作业|测试|测验|考试/.test(text)) continue;
            if (details.size !== 1) return null;
            const [[url, name]] = details;
            const title = portalField(row, titles) || name;
            if (!title || action.test(title.replace(/\s/g, '')) || generic.test(title)) return null;
            hasRows = true;
            if (seen.has(url)) continue;
            seen.add(url);
            rows.push({
                title, url,
                state: field(row, statuses, /^(?:状态|完成状态|提交状态|未完成|已完成|未提交|已提交|已截止|已批改|未开始|进行中)/),
                deadline: field(row, '.deadline,.end_time,.end-time,.due_time,.due-time,.deadline_time', /^(?:截止|结束|提交截止)/),
                begin: field(row, '.begin,.begin_time,.begin-time,.start_time,.start-time', /^(?:开始时间|开放时间)/)
            });
        }
        if (listEmpty) empty = true;
        if (kind !== 'catalog' && !hasRows && !listEmpty && ![...scopes].some(([child, type]) =>
            child !== root && type !== 'menu' && root.contains(child) && usable(child))) return null;
    }
    return rows.length || sections.size || empty ? { rows, sections: [...sections] } : null;
}
