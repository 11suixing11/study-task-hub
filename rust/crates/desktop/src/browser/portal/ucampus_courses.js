function portalUcampusCourses(doc, env) {
    const legacy = '.my_course_box, .my_course_list, .my-course-list';
    const heading = /^(?:我的课程|我学的课|已选课程|在学课程|课程目录)(?:[(（]\d+[)）])?$/;
    const nameField = '.my_course_name, .course_name, .course-name, .courseName, .course_title, .course-title, .course_tit';
    const titleField = 'h2, h3, h4, dt, .title, .name';
    const card = 'a, li, article, tr, .course_item, .course-item, .course_card, .course-card, .my_course_item';
    const skip = 'nav, .pagination, .pager, .ad, .banner, .promo, .promotion, .advert, .recommend, .recommended, .course_recommend, .add_course, .add-course, .uai';
    const promotion = /(?:U校园AI|UCampusAI)|^(?:推荐课程|课程推荐|推广|广告|选课中心|添加课程|加入课程|购买课程|去选课|去购课)/i;
    const action = /^(?:我的课程|课程目录|课程详情|(?:进入|开始|继续|立即|去|查看|打开)?(?:本课程|课程|课程学习|学习|上课|详情)|进入|开始|立即进入)$/;
    const task = /(?:作答|答题|提交)|^(?:进入|开始|继续|立即|去|查看|打开)?(?:作业|测试|考试|任务|必学课件|课件)$/;
    const noCourses = /^(?:我的课程)?(?:暂无(?:已选|在学)?课程|(?:您|你)?(?:还)?没有(?:加入|选择|添加)?(?:任何)?课程)[。！!~～]?$/;
    const courses = new Map();
    let empty = false;

    function catalog(url) {
        // 旧版目录既有普通路径，也有 mycourse 后接的哈希路由。
        const fragment = url.hash.split('?')[0].replace(/^#!?\/?/, '/');
        if (fragment && !/^\/courseCatalog(?:\/|$)/i.test(fragment)) return false;
        const path = url.pathname.replace(/\/$/, '') + fragment;
        const route = path.match(/^\/(?:user\/student\/)?(?:mycourse(?:\/coursecatalog)?|coursecatalog)(?:\.html?)?(?:\/([\w-]+))?\/?$/i);
        const unsafe = /[/?&#=](?:do|start|begin|enter|submit)?(?:answer|submit|start|begin|test|exam|quiz|task|homework|work|paper|exercise|action|redirect)(?:_?id|list)?(?:[=/?&#]|$)/i;
        if (!route || unsafe.test(url.href)) return false;
        return (!!route[1] && !/^(?:index|list)$/i.test(route[1])) ||
            /[?&](?:course_?id|class_?id|course|cid|id)=[\w-]+(?:[&#]|$)/i.test(url.search + url.hash);
    }

    function readCard(row) {
        const links = row.matches('a') ? [row] : Array.from(row.querySelectorAll('a')).filter(portalVisible);
        const title = portalField(row, nameField) || portalField(row, titleField);
        if (promotion.test(title.replace(/\s/g, ''))) return true;
        let url = '';
        let label = '';
        let ignored = 0;
        for (const link of links) {
            const caption = portalText(link);
            const text = caption.replace(/\s/g, '');
            const href = portalHref(link, env);
            const target = href && new URL(href);
            if (link.closest(skip) || promotion.test(text) || (target && /^(?:ai|uai)\./i.test(target.hostname))) {
                ignored++;
                continue;
            }
            if (!target || !catalog(target) || task.test(text)) continue;
            if (url && url !== href) return false;
            url = href;
            if (!title && text && !action.test(text)) {
                if (label && label !== caption) return false;
                label = caption;
            }
        }
        if (!url) return ignored > 0 && ignored === links.length;
        const name = title || label;
        const compact = name.replace(/\s/g, '');
        if (!compact || action.test(compact) || task.test(compact) || noCourses.test(compact)) return false;
        if (courses.has(url) && courses.get(url) !== name) return false;
        courses.set(url, name);
        return true;
    }

    function readList(node) {
        if (!portalVisible(node) || node.matches(skip)) return true;
        const text = portalText(node).replace(/\s/g, '');
        if (noCourses.test(text)) {
            if (node.matches('a') || Array.from(node.querySelectorAll('a')).some(portalVisible)) return false;
            empty = true;
            return true;
        }
        if (node.matches(card)) return readCard(node);
        // 有的版本直接在列表下并列课程名和“进入课程”链接。
        const children = Array.from(node.children).filter(portalVisible);
        if (children.some(el => !el.matches(card) && el.matches(nameField + ', ' + titleField) &&
            !heading.test(portalText(el).replace(/\s/g, '')))) return readCard(node);
        return children.every(readList);
    }

    const lists = new Set(doc.querySelectorAll(legacy));
    for (const el of doc.querySelectorAll('h1, h2, h3, [role="heading"]')) {
        if (!portalVisible(el) || !heading.test(portalText(el).replace(/\s/g, ''))) continue;
        const section = el.closest('section, main, [role="region"], .course-list, .course_list');
        if (section) lists.add(section);
    }
    const visible = Array.from(lists).filter(el => portalVisible(el) && !el.closest(skip));
    for (const list of visible) {
        if (visible.some(inner => inner !== list && list.contains(inner))) {
            if (noCourses.test(portalText(list).replace(/\s/g, ''))) empty = true;
            continue;
        }
        if (!readList(list)) return null;
    }
    if (empty) return courses.size ? null : [];
    return courses.size ? Array.from(courses, ([url, name]) => ({ name, url })) : null;
}
