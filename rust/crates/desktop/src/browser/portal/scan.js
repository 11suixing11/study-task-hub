function scanPortal(doc, env, deps = {}) {
    const fail = (status = 'unknown') => ({ status, rows: [], next: '', sections: [] });
    const record = value => value !== null && typeof value === 'object' && !Array.isArray(value);
    const seen = new Set();
    function acceptLink(value) {
        if (typeof value !== 'string' || !/^https:\/\/[^/?#@]+(?:[/?#]|$)/i.test(value)
            || /[\s\\\x00-\x1f\x7f]/.test(value)) return false;
        // 同一链接不能兼作两项、目录或下一页，也不能指回当前页。
        const key = new URL(value).href;
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
    }

    try {
        const guard = (deps.portalGuard ?? portalGuard)(doc, env);
        if (guard !== 'ok') {
            return fail(['login', 'blocked', 'pending'].includes(guard) ? guard : 'unknown');
        }
        const courses = env.mode === 'courses';
        if ((!courses && env.mode !== 'tasks') || !acceptLink(env.url)) return fail();

        // 只解析当前路由的函数名，允许宿主按站点拼接脚本。
        let read;
        switch (env.platform) {
            case 'chaoxing':
                read = courses ? deps.portalChaoxingCourses ?? portalChaoxingCourses
                    : deps.portalChaoxingTasks ?? portalChaoxingTasks;
                break;
            case 'yuketang':
            case 'changjiang':
                read = courses ? deps.portalRainCourses ?? portalRainCourses
                    : deps.portalRainTasks ?? portalRainTasks;
                break;
            case 'mooc':
                read = courses ? deps.portalMoocCourses ?? portalMoocCourses
                    : deps.portalMoocTasks ?? portalMoocTasks;
                break;
            case 'xuetang':
                read = courses ? deps.portalXuetangCourses ?? portalXuetangCourses
                    : deps.portalXuetangTasks ?? portalXuetangTasks;
                break;
            case 'zhihuishu':
                read = courses ? deps.portalZhihuishuCourses ?? portalZhihuishuCourses
                    : deps.portalZhihuishuTasks ?? portalZhihuishuTasks;
                break;
            case 'ucampus':
                read = courses ? deps.portalUcampusCourses ?? portalUcampusCourses
                    : deps.portalUcampusTasks ?? portalUcampusTasks;
                break;
            default:
                return fail();
        }

        const result = read(doc, env);
        if (!courses && !record(result)) return fail();
        const items = courses ? result : result.rows;
        const links = courses ? [] : result.sections;
        if (!Array.isArray(items) || !Array.isArray(links)) return fail();
        if (items.length > 500 || links.length > 12) return fail('limit');

        const rows = [];
        for (const item of items) {
            if (!record(item)) return fail();
            const label = courses ? item.name : item.title;
            const url = item.url;
            if (typeof label !== 'string' || !label.trim() || !acceptLink(url)) return fail();
            if (courses) {
                rows.push({ name: label, url });
            } else {
                const { state, deadline, begin } = item;
                if (![state, deadline, begin].every(value => typeof value === 'string')) return fail();
                rows.push({ title: label, url, state, deadline, begin });
            }
        }
        const sections = [...links];
        if (!sections.every(acceptLink)) return fail();
        const next = (deps.portalNext ?? portalNext)(doc, env);
        if (next !== '' && (!acceptLink(next) || (!rows.length && !sections.length))) return fail();
        return { status: 'ok', rows, next, sections };
    } catch {
        return fail();
    }
}
