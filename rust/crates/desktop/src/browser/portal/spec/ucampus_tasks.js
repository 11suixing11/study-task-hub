function testUcampusTasks() {
    const base = 'https://u.unipus.cn/user/student/';
    const env = { platform: 'ucampus', url: base + 'mycourse/courseCatalog?courseId=31', mode: 'tasks' };
    let count = 0;
    function check(ok) {
        if (!ok) throw Error('校园任务识别异常');
        count++;
    }
    function read(html, url = env.url) {
        document.body.innerHTML = html;
        return portalUcampusTasks(document, { ...env, url });
    }
    try {
        const normal = read(`
            <div class="homework_list">
                <div class="homework_item">
                    <span class="homework_name">段落翻译</span>
                    <a href="homeworkDetail?homeworkId=17">查看详情</a>
                    <span class="status">待批改</span>
                    <span class="start_time">开放时间 3月1日</span>
                    <span class="end_time">截止时间 3月8日 18:30</span>
                    <a href="homework/submit/17">提交作业</a>
                </div>
                <div class="promo"><a href="homework/20">试听福利</a></div>
                <div class="homework_item"><a href="homework/21">U校园 AI 推荐</a></div>
                <div class="homework_item" hidden><a href="homework/22">隐藏项目</a></div>
            </div>
            <ul class="test_list">
                <li><a href="test/detail/42">词汇小测</a></li>
            </ul>
            <a href="test/99">推荐内容</a>`);
        check(normal && normal.rows.length === 2 && normal.sections.length === 0);
        const [work, quiz] = normal.rows;
        check(work.title === '段落翻译' && work.url === base + 'mycourse/homeworkDetail?homeworkId=17');
        check(work.state === '待批改' && work.begin === '开放时间 3月1日' && work.deadline === '截止时间 3月8日 18:30');
        check(quiz.title === '词汇小测' && quiz.url === base + 'mycourse/test/detail/42');
        check(quiz.begin === '' && quiz.deadline === '' && quiz.state === '');

        const table = read(`<table><caption>作业与测试</caption>
            <thead><tr><th>名称</th><th>截止时间</th><th>状态</th><th>开始时间</th></tr></thead>
            <tbody><tr><td><a href="/user/student/quiz/view?id=83">听力训练</a></td>
                <td>周五晚</td><td>未提交</td><td>本周一</td></tr></tbody></table>`);
        check(table && table.rows.length === 1 && table.rows[0].title === '听力训练');
        check(table.rows[0].state === '未提交' && table.rows[0].begin === '本周一' && table.rows[0].deadline === '周五晚');
        const semantic = read(`<section><h2>测验列表</h2>
            <article><a href="exam/23">听写</a><time>截止时间：周三</time></article></section>`);
        check(semantic && semantic.rows.length === 1 && semantic.rows[0].deadline === '截止时间：周三');

        const directory = `<nav class="course_menu">
            <a href="homework/list?courseId=31">作业</a>
            <a href="testList?courseId=31">测试</a>
            <a href="testList?courseId=31">测试</a>
            <a href="testList?courseId=32">测试</a>
            <a href="/course/32/homework">作业</a>
            <a href="/submit/homework/list">作业</a>
            <a href="test/detail/42">测试</a>
            <a href="test/start">测试</a>
            <a href="test?mode=submit">测试</a>
            <a href="exam/list">开始考试</a>
            <a href="courseCatalog?courseId=31">课程目录</a>
        </nav>`;
        const menu = read(directory);
        check(menu && menu.rows.length === 0 && menu.sections.length === 2);
        check(menu.sections[0] === base + 'mycourse/homework/list?courseId=31');
        check(menu.sections[1] === base + 'mycourse/testList?courseId=31');
        check(read(directory, base + 'index') === null);
        check(read('<nav><a href="/user/student/homework">我的作业</a></nav>') === null);

        const mixed = read('<div class="course_catalog">' + directory + `<ul>
            <li><span>必学</span><a href="courseware?unitId=8">阅读导学</a></li>
            <li><span>选学</span><a href="courseware?unitId=9">测试技巧选读</a></li>
            <li><a href="lesson/10">背景知识</a></li>
            <li><span>作业</span><a href="work/11">讨论报告</a></li>
            <li><a href="https://uai.unipus.cn/test/12">拓展测试</a></li>
        </ul></div>`);
        check(mixed && mixed.sections.length === 2 && mixed.rows.length === 2);
        check(mixed.rows[0].title === '阅读导学' && mixed.rows[0].url === base + 'mycourse/courseware?unitId=8');
        check(mixed.rows[1].title === '讨论报告');

        const required = read(`<section><h2>必学课件</h2>
            <ul><li><a href="courseware/8">听说</a></li></ul>
            <ul class="pagination"><li>上一页</li><li>下一页</li></ul></section>`);
        check(required && required.rows.length === 1 && required.rows[0].title === '听说');
        const partial = '<li><a href="homework/5">周记</a></li>';
        for (const broken of [
            '<span class="title">缺少入口</span>',
            '<span class="status">待完成</span><a href="homework/6"></a>',
            '<a href="homework/6">立即开始测试</a>',
            '<a href="homework/6">开始作答</a>',
            '<a href="homework/start/6">朗读录音</a>',
            '<a href="homework/detail">朗读录音</a>',
            '<a href="homework/6">朗读</a><a href="test/9">听写</a>'
        ]) {
            check(read(directory + '<ul class="homework_list">' + partial + '<li>' + broken + '</li></ul>') === null);
        }
        check(read('<div class="test_list"><div><a href="test/42">周测</a></div><div><span class="title">缺少链接</span></div></div>') === null);
        check(read('<section><h2>测试</h2><ul></ul></section>') === null);
        check(read('<div class="test_list"></div><ul class="homework_list"><li>暂无作业</li></ul>') === null);
        check(read('<ul class="course_catalog"><li>暂无数据</li></ul>') === null);
        check(read('<div class="my_course_box"><div class="my_course_list"><a href="courseCatalog?courseId=4">精读</a></div></div>') === null);
        check(read('<a href="homework/1">写作作业</a><p>暂无作业</p>') === null);
        check(read('<ul class="course_catalog"><li>必学课件 缺少链接</li></ul>') === null);
        const empty = read('<section><h2>作业与测试</h2><p>暂无作业与测试</p></section>');
        check(empty && empty.rows.length === 0 && empty.sections.length === 0);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
