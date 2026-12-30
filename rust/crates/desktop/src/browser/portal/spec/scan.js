function testScan() {
    let passed = 0;
    function check(ok) {
        if (!ok) throw new Error('列表扫描断言失败');
        passed++;
    }
    function failed(result, status = 'unknown') {
        check(result.status === status && result.next === '' && Object.keys(result).length === 4
            && Array.isArray(result.rows) && !result.rows.length
            && Array.isArray(result.sections) && !result.sections.length);
    }

    const base = 'https://example.invalid/';
    const env = { platform: 'mooc', mode: 'tasks', url: base + 'list' };
    const course = { name: '合成课程', url: base + 'course/1' };
    const task = {
        title: '练习一', url: base + 'work/1', state: '未开始',
        deadline: '周五 18:00 截止', begin: ''
    };
    const section = base + 'course/1/exams';
    const list = { rows: [task], sections: [section] };
    function run(value, overrides = {}, page = env) {
        return scanPortal(document, page, {
            portalGuard: () => 'ok', portalNext: () => '',
            portalMoocTasks: () => value, portalMoocCourses: () => value,
            ...overrides
        });
    }

    try {
        document.body.innerHTML = '<main><h2>合成课程</h2><ul><li>练习一</li></ul></main>';
        const sites = {
            chaoxing: 'Chaoxing', yuketang: 'Rain', changjiang: 'Rain',
            mooc: 'Mooc', xuetang: 'Xuetang', zhihuishu: 'Zhihuishu', ucampus: 'Ucampus'
        };
        for (const [platform, site] of Object.entries(sites)) {
            for (const mode of ['courses', 'tasks']) {
                const page = { ...env, platform, mode };
                const courses = mode === 'courses';
                const reader = 'portal' + site + (courses ? 'Courses' : 'Tasks');
                const next = base + 'list?page=2';
                let calls = '';
                const step = (key, value) => (doc, input) => {
                    const valid = doc === document && input === page && doc.body.innerHTML.includes(course.name);
                    calls += valid ? key : '?';
                    return value;
                };
                const result = scanPortal(document, page, {
                    portalGuard: step('g', 'ok'),
                    [reader]: step('r', courses ? [course] : list),
                    portalNext: step('n', next)
                });
                check(calls === 'grn' && result.status === 'ok' && result.next === next);
                check(JSON.stringify(result.rows) === JSON.stringify(courses ? [course] : list.rows));
                check(JSON.stringify(result.sections) === JSON.stringify(courses ? [] : list.sections));
            }
        }

        let reads = 0;
        for (const guard of ['login', 'blocked', 'pending', 'unknown', 'limit', null]) {
            failed(run(list, {
                portalGuard: () => guard,
                portalMoocTasks: () => { reads++; return list; },
                portalNext: () => { reads++; return ''; }
            }), ['login', 'blocked', 'pending'].includes(guard) ? guard : 'unknown');
        }
        check(reads === 0);
        const error = () => { throw new Error('合成异常'); };
        for (const key of ['portalGuard', 'portalMoocTasks', 'portalNext']) {
            failed(run(list, { [key]: error }));
        }
        for (const change of [{ mode: 'other' }, { platform: 'other' }, { url: '/list' }]) {
            failed(run(list, {}, { ...env, ...change }));
        }

        const courses = { ...env, mode: 'courses' };
        check(run([], {}, courses).status === 'ok');
        failed(run([], { portalNext: () => base + 'list?page=2' }, courses));
        failed(run(Array.from({ length: 501 }, (_, i) => ({
            name: '合成课程' + i, url: base + 'course/' + i
        })), {}, courses), 'limit');
        check(run({ rows: [], sections: [] }).status === 'ok');
        const directory = run({ rows: [], sections: [section] });
        check(directory.status === 'ok' && !directory.rows.length && directory.sections[0] === section);
        for (const value of [null, list, [task], [{ ...course, name: '  ' }], [course, course]]) {
            failed(run(value, {}, courses));
        }
        for (const value of [null, [], {}, { rows: [] }, { ...list, sections: section },
            { ...list, sections: [task.url] }, { ...list, sections: ['/exams'] },
            { ...list, rows: [course] }, { ...list, rows: [task, null] }]) {
            failed(run(value));
        }
        for (const change of [{ title: '' }, { state: null }, { deadline: 1 }, { begin: undefined },
            { url: '/work/2' }, { url: 'http://example.invalid/work/2' }, { url: 'https://[bad' }]) {
            failed(run({ ...list, rows: [{ ...task, ...change }] }));
        }
        for (const next of [null, undefined, '/next', env.url, section, task.url]) {
            failed(run(list, { portalNext: () => next }));
        }

        const rows = Array.from({ length: 500 }, (_, i) => ({ ...task, url: base + 'work/' + i }));
        const sections = Array.from({ length: 12 }, (_, i) => base + 'course/1/list/' + i);
        const full = run({ rows, sections });
        check(full.status === 'ok' && full.rows.length === 500 && full.sections.length === 12);
        failed(run({ rows: [...rows, { ...task, url: base + 'work/500' }], sections }), 'limit');
        failed(run({ rows, sections: [...sections, section] }), 'limit');
        return passed;
    } finally {
        document.body.innerHTML = '';
    }
}
