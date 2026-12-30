function portalZhihuishuCourses(doc, env) {
    const cards = '.course-card,.courseCard,.course_card,.course-item,.courseItem,.course_item';
    const lists = '.course-list,.courseList,.course_list,.my-courses,.myCourseList,.share-course-list,.school-course-list,' +
        '.shareCourseList,.schoolCourseList,[aria-label="共享课"],[aria-label="校内课"],[aria-label="我的课程"]';
    const groups = 'li,article,tr,[role="listitem"],.item,.card';
    const names = '.course-name,.courseName,.course_name,.course-title,.courseTitle,.course_title';
    const headings = 'h1,h2,h3,h4,h5,h6,legend,caption,[role="heading"]';
    const ignored = 'nav,aside,footer,[role="navigation"],[role="tablist"],.pagination,.recommend,' +
        '.recommend-list,.course-recommend,.recommend-course,.exam-list,.homework-list';
    const directory = /^(?:我的课程|课程列表|(?:我的)?(?:共享|校内)课程?)(?:\s*[（(]\s*\d+\s*[)）])?$/;
    const empty = /^(?:暂无|尚无|还没有|没有)(?:加入|选修)?(?:任何)?(?:共享课程?|校内课程?|课程)(?:数据)?[。！!]?$/;
    const enter = /^(?:进入课程|进入学习|开始学习|继续学习|去学习|课程详情|课程主页|查看课程|进入课堂|进入|学习)$/;
    const other = /^(?:作业\s*[与、/]?\s*考试|我的作业|我的考试|考试总?入口|考试中心|作业|考试|去考试|开始考试|去完成|提交|更多|查看全部)$/;

    const recommendations = [];
    function visible(el) {
        return !el.closest(ignored) && portalVisible(el) && !recommendations.some(box => box.contains(el));
    }

    // 只在课程目录内解释普通列表项。独立的课程卡片有自己的明确边界。
    const areas = new Set();
    for (const el of doc.querySelectorAll([lists, headings, cards].join(','))) {
        if (!visible(el) || el.parentElement?.closest(cards)) continue;
        if (el.matches(lists) || el.matches(cards)) {
            if (el.matches(cards) && el.parentElement?.closest(lists)) continue;
            areas.add(el);
        } else {
            const label = portalText(el);
            const header = el.parentElement?.matches('header') ? el.parentElement : el;
            const next = header.nextElementSibling;
            const area = header.parentElement === doc.body || next?.matches(lists + ',ul,ol,table') ? next : header.parentElement;
            if (!area) continue;
            if (/^(?:推荐课程|课程推荐|热门课程|猜你喜欢)$/.test(label)) recommendations.push(area);
            if (directory.test(label)) areas.add(area);
        }
    }

    function courseRows(area) {
        if (area.matches(cards)) return [area];
        const rows = new Set();
        for (const el of area.querySelectorAll([cards, groups, names, 'a'].join(','))) {
            if (el.parentElement?.closest(cards) || !visible(el)) continue;
            let row = el.closest(cards) || el.closest(groups);
            if (!row || !area.contains(row)) {
                const link = el.closest('a');
                row = link || el.parentElement;
                // 无样式的卡片也可能将课名和入口并排放置。
                if (link && link.parentElement !== area && !link.matches(names) && !link.querySelector(names + ',h3,h4') &&
                    link.parentElement.querySelector(names + ',h3,h4')) {
                    row = link.parentElement;
                }
            }
            if (!row.matches(cards) && Array.from(row.querySelectorAll(cards)).some(visible)) continue;
            rows.add(row);
        }
        return rows.has(area) ? [area] : rows;
    }

    // 路径和 SPA 路由都可能包含课程号，作业详情也可能带有同一个课程号。
    function courseLink(href, explicit) {
        const { pathname, hash } = new URL(href);
        const path = (pathname + '/' + hash.slice(1).split('?')[0]).replace(/\/+$/, '');
        if (/homework|exam|quiz|paper|submit|answer|assignment|exercise|\/(?:work|task|notice|news|course\/?list)/i.test(path) ||
            /[?&](?:exam|homework|work|paper|task|quiz)Id=/i.test(href)) return false;
        if (/[?&](?:courseId|recruitId|recruitAndCourseId)=[^&#]+/i.test(href)) return true;
        if (!path || /\/(?:studentIndex|onlinestuh5|myCourses?)$/i.test(path)) return false;
        if (/\/(?:share|school)?courses?$/i.test(path)) return /[?&]id=[^&#]+/i.test(href);
        return explicit || /\/(?:share|school|my)?course(?:s|home|detail|info|index|study)?[/.]\w|\/stuStudy\b/i.test(path);
    }

    const courses = new Map();
    let explicitlyEmpty = false;
    for (const area of areas) {
        if (!visible(area)) continue;
        let found = false;
        for (const row of courseRows(area)) {
            if (row.matches('tr') && !row.querySelector('td')) continue;
            const title = row.matches(names) ? portalText(row) :
                portalField(row, names) || portalField(row, 'h2,h3,h4,h5,h6,.title,.name,[role="heading"]');
            let required = row.matches(cards) || row.matches(names) || !!title;
            let name = title;
            const urls = new Set();
            const links = row.matches('a') ? [row] : Array.from(row.querySelectorAll('a')).filter(visible);
            if (!links.length && !required && !empty.test(portalText(row))) return null;
            for (const link of links) {
                const text = portalText(link);
                if (other.test(text) || directory.test(text)) continue;
                const href = portalHref(link, env);
                if (!href || href === env.url) {
                    required = true;
                    continue;
                }

                const explicit = enter.test(text) || (required && (text === title || link === row));
                if (!courseLink(href, explicit)) continue;
                urls.add(href);
                if (!title && text && !enter.test(text)) {
                    if (name && name !== text) return null;
                    name = text;
                }
            }

            if (!required && !urls.size) continue;
            if (urls.size !== 1 || !name || enter.test(name) || other.test(name) || directory.test(name) || empty.test(name)) return null;
            const [url] = urls;
            if (courses.has(url) && courses.get(url) !== name) return null;
            courses.set(url, name);
            found = true;
        }
        if (!found) {
            const notices = area.querySelectorAll('.empty,.no-data,.no-course,.el-empty__description,[role="status"],p,li,span');
            if (![...notices, area].some(el => visible(el) && empty.test(portalText(el)))) return null;
            explicitlyEmpty = true;
        }
    }
    return courses.size || explicitlyEmpty ? Array.from(courses, ([url, name]) => ({ name, url })) : null;
}
