function portalMoocCourses(doc, env) {
    function classes(...names) {
        return names.flatMap(name => ["m-", "u-", "j-"].map(prefix => "." + prefix + name)).join(",");
    }

    const lists = classes("courseList", "course-list", "courses", "myCourse", "myCourses", "myCourseList",
        "my-course", "my-courses", "homeCourse", "homecourse", "courseCardList") + ",#j-courseList,#j-courses";
    const cards = classes("courseCard", "course-card", "courseItem", "course-item");
    const items = classes("course") + ",.course-card,.courseCard,.course-item,.courseItem,li,article,[role=listitem],tbody tr";
    const names = classes("courseName", "course-name", "courseTitle", "course-title")
        + ",.courseName,.course-name,.courseTitle,.course-title";
    const titles = classes("title", "name") + ",.title,.name,h2,h3,h4,h5,[role=heading]";
    const ignored = new Set(doc.querySelectorAll("aside,nav,footer,form,[role=navigation],[role=complementary],"
        + "[class*='recommend' i],[class*='discuss' i],[class*='forum' i],[class*='pager' i],[class*='pagination' i]"));
    const directories = new Set(doc.querySelectorAll(lists));

    function within(el, regions) {
        for (let node = el; node; node = node.parentElement) {
            if (regions.has(node)) return true;
        }
        return false;
    }

    function included(el) {
        return !within(el, ignored) && portalVisible(el);
    }

    // 无站点类名时，仅将明确的栏目标题关联到相邻列表或所属区域。
    for (const heading of doc.querySelectorAll("h1,h2,h3,h4,[role=heading],.m-title,.u-title,.j-title")) {
        if (!included(heading) || heading.closest(cards)) continue;
        const label = portalText(heading).replace(/\s/g, "").replace(/[（(]\d+[）)]$/, "");
        const header = heading.closest("header") || heading;
        const next = header.nextElementSibling;
        const parent = header.parentElement;
        const adjacent = next && (next.matches("ul,ol,table,[role=list]," + lists)
            || (parent.matches("main") && next.matches("div,section")));
        const region = adjacent || parent === doc.body ? next : parent;
        if (!region) continue;
        if (/^(?:课程推荐|推荐课程|为你推荐|猜你喜欢|热门课程|讨论区|课程讨论区?)$/.test(label)) {
            ignored.add(region);
        } else if (/^(?:我的课程|我(?:参加|加入|报名|学习)的课程|在学课程|正在学习的课程|已报名课程)$/.test(label)) {
            if (!region.matches(cards)) directories.add(region);
        }
    }

    const action = /^(?:(?:进入|开始|继续|立即|去|查看)?(?:课程|学习|详情|课程详情|课程主页|学习课程)|学习中|已结束|查看)$/;
    function readCard(row) {
        const links = row.matches("a") ? [row] : row.querySelectorAll("a[href]");
        const entries = new Map();
        let slug = "";
        let fallback = "";
        for (const link of links) {
            if (!included(link)) continue;
            const url = portalHref(link, env);
            if (!url) continue;
            const target = new URL(url);
            const path = /^\/(?:spoc\/)?(learn|course)\/([^/]+)\/?$/.exec(target.pathname);
            if (!path || /^(?:list|search|recommend|forum|discuss|discussion|quiz|exam|homework)$/i.test(path[2])) continue;
            if (target.hash && !/^#\/learn(?:\/(?:announce|content|overview|home))?\/?$/.test(target.hash)) continue;

            // 同一课的介绍页和学习入口可以并存，不猜选不同课程或学期。
            const [, kind, id] = path;
            if ((slug && slug !== id) || (entries.has(kind) && entries.get(kind) !== url)) return null;
            slug = id;
            entries.set(kind, url);
            const text = portalText(link);
            if (!fallback && !action.test(text)) fallback = text;
        }
        const url = entries.get("learn") || entries.get("course");
        const name = portalField(row, names) || portalField(row, titles) || fallback;
        return name && !action.test(name) && url ? { name, url } : null;
    }

    const empty = /^(?:你|您)?(?:暂无|暂时没有|还没有|还未|尚未)(?:已|正在)?(?:参加|加入|报名|学习|选择)?(?:过|的)?(?:任何|相关)?课程[！!。]?$/;
    const auxiliary = /^(?:(?:课程|互动)?讨论区?|推荐课程|课程推荐|相关推荐|测验|考试|作业|互评作业|更多|查看全部)$/;
    const rows = new Set();
    let explicitEmpty = false;
    for (const directory of directories) {
        if (!included(directory)) continue;
        let found = false;
        for (const node of directory.querySelectorAll(cards + "," + items + "," + names + ",a")) {
            if (!included(node)) continue;
            if (within(node, rows)) {
                found = true;
                continue;
            }
            // 优先使用整张卡片，避免把其中的图片、标题、按钮分别计作课程。
            if (!node.matches(cards) && node.querySelector(cards + ",ul,ol,table,[role=list]")) continue;
            const text = portalText(node);
            if (auxiliary.test(text)) continue;
            if (empty.test(text)) {
                explicitEmpty = true;
            } else {
                // 有些列表只有课程名和相邻的学习入口，外层没有卡片类名。
                const singleName = node.matches(names) && !node.matches("a") && !node.querySelector("a");
                const row = singleName ? node.parentElement : node;
                if (row === directory) return null;
                rows.add(row);
            }
            found = true;
        }
        if (!found) {
            if (![directory, ...directory.children].some(el => included(el) && empty.test(portalText(el)))) return null;
            explicitEmpty = true;
        }
    }
    for (const card of doc.querySelectorAll(cards)) {
        if (included(card) && !within(card, rows)) rows.add(card);
    }

    const courses = [];
    for (const row of rows) {
        if (within(row.parentElement, rows)) continue;
        const course = readCard(row);
        if (!course) return null;
        courses.push(course);
    }
    return courses.length || explicitEmpty ? courses : null;
}
