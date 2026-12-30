function portalMoocTasks(doc, env) {
    function classes(...names) {
        return names.flatMap(name => ['m-', 'u-', 'j-'].map(prefix => '.' + prefix + name)).join(',');
    }

    const current = new URL(env.url);
    const coursePath = current.pathname.replace(/\/$/, '');
    const topic = /^(?:我的|课程|单元|章节|期末|在线)?(?:测验|作业|测试|考试|互评作业|作业互评)(?:[与和及、或/](?:测验|作业|测试|考试|互评作业))?(?:列表)?(?:[（(]\d+[）)])?$/;
    const lists = classes('quizList', 'quizlist', 'testList', 'homeworkList', 'examList', 'assignmentList', 'peerReviewList', 'taskList') +
        ',.m-quiz,.m-test,.m-homework,.m-assignment,.m-peerReview,.m-exam';
    const cards = classes('quizItem', 'quizitem', 'testItem', 'homeworkItem', 'examItem', 'assignmentItem', 'peerReviewItem', 'taskItem') +
        ',.u-quiz,.u-test,.u-homework,.u-assignment,.u-peerReview,.u-exam';
    const noise = classes('recommend', 'discuss', 'discussion', 'forum', 'comment', 'pager') +
        ',footer,.recommend,.discussion,.pagination';
    const noiseTitle = /^(?:推荐课程|课程推荐|相关推荐|为你推荐|(?:课程)?讨论区|论坛)(?:$|\s|[（(])/;
    const menu = classes('learnNav', 'learnnav', 'courseNav', 'courseMenu', 'learnMenu') +
        ',nav,.m-learnleft,.j-menu,[role="navigation"]';
    const ignored = [];
    const sections = new Set();
    const items = new Set();
    const rows = [];
    let empty = false;

    function visible(root, selector) {
        return Array.from(root.querySelectorAll(selector)).filter(el =>
            !el.closest(noise) && !ignored.some(block => block.contains(el)) && portalVisible(el));
    }

    const headingSelector = ':scope > h1,:scope > h2,:scope > h3,:scope > h4,:scope > header,:scope > caption';
    for (const block of visible(doc, 'section,aside,article')) {
        if (noiseTitle.test(portalField(block, headingSelector))) ignored.push(block);
    }

    // 课程和学期在 # 前，列表或详情路由通常在 # 后。仅返回页面上原有的链接。
    function taskHref(link, directory) {
        if (link.matches('.j-start,.j-submit,.j-startQuiz,.j-startExam,.j-submitQuiz,.j-submitExam')) return '';
        const url = portalHref(link, env);
        if (!url || url === current.href) return '';
        const page = new URL(url);
        const hashRoute = /^#\/(?!\/)/.test(page.hash);
        if (page.hash && (!hashRoute || page.pathname !== current.pathname)) return '';
        const route = hashRoute ? new URL(page.hash.slice(1), page) : page;
        const parts = hashRoute ? [page, route] : [page];
        for (const key of ['tid', 'termId', 'courseId']) {
            const expected = current.searchParams.get(key);
            if (expected && parts.some(part => part.searchParams.has(key) && part.searchParams.get(key) !== expected)) return '';
        }
        const path = route.pathname.startsWith(coursePath + '/') ? route.pathname.slice(coursePath.length) : route.pathname;
        const task = /^\/(?:learn\/)?(?:quiz|test|exam|assignment|homework|peerreview|peer|task)(\/?list|\/?detail)?(?:\.html?)?(?:\/([\w-]+))?\/?$/i.exec(path);
        if (directory) {
            if (!task || task[2] || /detail/i.test(task[1])) return '';
            const keys = parts.flatMap(part => Array.from(part.searchParams.keys()));
            return keys.every(key => /^(tid|courseId|termId)$/.test(key)) ? url : '';
        }
        if (task) {
            if (/list/i.test(task[1])) return '';
            if (task[2]) return /\d/.test(task[2]) ? url : '';
        } else {
            // 普通课件也走 content 路由，必须另有明确的任务文字。
            if (path !== '/learn/content' || route.searchParams.get('type') !== 'detail' ||
                !/测验|作业|考试|测试/.test(portalText(link))) return '';
        }
        return /[?&](?:id|quizId|examId|testId|assignmentId|homeworkId|taskId|unitId)=[\w-]+(?:&|$)/i.test(route.search) ? url : '';
    }

    if (/^\/(?:spoc\/)?(?:learn|course)\//.test(coursePath)) {
        for (const nav of visible(doc, menu)) {
            for (const link of visible(nav, 'a[href]')) {
                if (!topic.test(portalText(link).replace(/\s/g, ''))) continue;
                const url = taskHref(link, true);
                if (url) sections.add(url);
            }
        }
    }

    function isEmpty(el) {
        const text = portalText(el).replace(/\s/g, '').replace(/[。！!]$/, '');
        const match = /^(?:本课程|课程|目前)?(?:暂无|还没有|没有|尚无)(?:任何|相关)?(.+)$/.exec(text);
        return match && topic.test(match[1]);
    }

    const itemTypes = cards + ',li,article,tbody > tr,.j-item,.item,.quizItem,.quiz-item,[role="listitem"]';
    for (const list of visible(doc, lists + ',section,main,table')) {
        const heading = portalField(list, headingSelector);
        const taskTable = list.matches('table') && visible(list, 'thead th').some(th =>
            /^(?:测验|考试|作业|互评作业)(?:名称|标题)$/.test(portalText(th)));
        if (!list.matches(lists) && !taskTable && !topic.test(heading.replace(/\s/g, ''))) continue;
        const candidates = visible(list, itemTypes + ',:scope > a').filter(el => !el.closest(menu));
        if (!candidates.length) {
            if (!visible(list, '.u-empty,.m-empty,.j-empty,.empty,p').some(isEmpty) && !isEmpty(list)) return null;
            empty = true;
        }
        for (const item of candidates) items.add(item);
    }
    for (const card of visible(doc, cards)) {
        if (!card.closest(menu)) items.add(card);
    }

    for (const item of items) {
        // 一条任务可能同时有列表行和内层卡片。
        if (items.has(item.parentElement.closest(itemTypes))) continue;
        const links = item.matches('a') ? [item] : visible(item, 'a[href]');
        if (!links.length && isEmpty(item)) {
            empty = true;
            continue;
        }
        const targets = new Map();
        for (const link of links) {
            const url = taskHref(link, false);
            if (url) targets.set(url, link);
        }
        if (!targets.size && !item.matches(cards) && noiseTitle.test(portalText(item))) continue;
        if (targets.size !== 1) return null;
        const [[url, link]] = targets;

        const table = item.closest('table');
        const cells = visible(item, ':scope > td,:scope > th');
        const headers = table ? visible(table, 'thead th').map(el => portalText(el)) : [];
        const labels = visible(item, 'span,p,time,small').map(el => portalText(el));
        function field(selector, column, label) {
            const cell = headers.length === cells.length && cells[headers.findIndex(header => column.test(header))];
            return portalField(item, selector) || (cell && portalText(cell)) || (label && labels.find(text => label.test(text))) || '';
        }
        const title = field(classes('title', 'name', 'quizName', 'examName') + ',.title,.name,.quizName,.examName,h3,h4',
            /名称|标题/) || portalText(link);
        if (!title || /^(?:开始|进入|查看|提交|继续|参加|去做|去完成|详情|操作)(?:测验|考试|作业|答题|详情)?$/.test(title)) return null;
        const state = field(classes('status', 'state') + ',.status,.state,.quizStatus,.examStatus', /状态/,
            /^(?:状态\s*[：:]\s*)?(?:未开始|未完成|已完成|未提交|已提交|已截止|已结束|进行中|待互评|已互评|待批改|已批改)$/);
        const deadline = field(classes('deadline', 'endTime') + ',.deadline,.endTime,.end-time,[itemprop="endDate"]',
            /截止|结束/, /^(?:截止|结束)(?:时间|日期)?\s*[：:]\s*\S/);
        const begin = field(classes('begin', 'startTime', 'beginTime') + ',.begin,.startTime,.start-time,.beginTime,[itemprop="startDate"]',
            /开始|开放/, /^(?:开始|开放)(?:时间|日期)?\s*[：:]\s*\S/);
        rows.push({title, url, state, deadline, begin});
    }
    return rows.length || sections.size || empty ? {rows, sections: Array.from(sections)} : null;
}
