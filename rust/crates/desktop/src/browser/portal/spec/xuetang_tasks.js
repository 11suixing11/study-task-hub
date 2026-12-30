function testXuetangTasks() {
    const site = 'https://www.xuetangx.com';
    const course = '/learn/demo/101';
    let count = 0;
    function check(ok) {
        if (!ok) throw Error('学堂在线任务识别失败');
        count++;
    }
    function scan(html, path = course + '/chapter') {
        document.body.innerHTML = html;
        return portalXuetangTasks(document, { platform: 'xuetang', url: site + path, mode: 'tasks' });
    }
    try {
        const outline = scan(`
            <div class="chapter-list"><div class="chapter-item">
                <h3>第一章</h3>
                <ul class="leaf-list">
                    <li><a href="video/11">练习方法演示</a></li>
                    <li class="leaf-item">
                        <span class="leaf-type">练习</span>
                        <a href="exercise/12"><span class="leaf-name">向量  运算</span></a>
                        <span class="status">未完成</span>
                        <time class="start-time">周一 08:30</time><time class="deadline">周五 18:00</time>
                    </li>
                    <li><a href="notice/13">期末考试通知</a></li>
                    <li><a href="exam/14">期末综合卷</a></li>
                    <li hidden><span>课堂测验</span></li>
                </ul>
            </div></div>
            <a href="/exam/15">其他考试</a>`);
        check(outline && outline.rows.length === 2 && !outline.sections.length);
        const [exercise, exam] = outline.rows;
        check(exercise.title === '向量 运算' && exercise.url === site + course + '/exercise/12');
        check(exercise.state === '未完成' && exercise.begin === '周一 08:30' && exercise.deadline === '周五 18:00');
        check(exam.title === '期末综合卷' && exam.url === site + course + '/exam/14');
        check(exam.begin === '' && exam.deadline === '' && exam.state === '');

        const nested = scan('<ul class="chapter-list"><li><a class="leaf-item" style="display:block" href="quiz/16">' +
            '<h3>课后练习</h3></a></li></ul>');
        check(nested && nested.rows.length === 1 && nested.rows[0].title === '课后练习');

        const table = scan(`
            <table><caption>课程作业</caption>
                <thead><tr><th>作业名称</th><th>截止时间</th><th>状态</th><th>开放时间</th><th>操作</th></tr></thead>
                <tbody><tr><td>线性方程组</td><td>明天 12:00</td><td>待提交</td><td>今日</td>
                    <td><a href="/homework/20">查看详情</a></td></tr></tbody>
            </table>`);
        check(table && table.rows.length === 1 && table.rows[0].title === '线性方程组');
        check(table.rows[0].url === site + '/homework/20' && table.rows[0].state === '待提交');
        check(table.rows[0].begin === '今日' && table.rows[0].deadline === '明天 12:00');

        const byHeader = scan('<table><thead><tr><th>测验名称</th></tr></thead>' +
            '<tbody><tr><td><a href="quiz/15">复习卷</a></td></tr></tbody></table>');
        check(byHeader && byHeader.rows.length === 1 && byHeader.rows[0].title === '复习卷');

        const mixed = scan(`
            <nav>
                <a href="homework">课程作业</a><a href="homework">作业</a>
                <a href="exam/list">考试列表（2）</a>
                <a href="exam/17">考试</a><a href="exam/17/start">开始考试</a>
                <a href="quiz?action=submit">测验</a><a href="test">立即测试</a>
                <a href="/learn/demo/1010/exam">考试</a><a href="/news">公告</a>
                <a hidden href="exercise">练习</a>
            </nav>
            <section><h2>课程章节</h2><ol>
                <li><span>随堂测验</span> <a href="leaf/18">图论基础</a></li>
                <li><span class="type">视频</span><a href="leaf/19">作业讲解</a></li>
            </ol></section>`);
        check(mixed && mixed.rows.length === 1 && mixed.rows[0].title === '图论基础');
        check(mixed.sections.length === 2 && mixed.sections[0] === site + course + '/homework');
        check(mixed.sections[1] === site + course + '/exam/list');
        const menu = scan('<div class="course-menu"><a href="exam">考试</a><a href="homework">作业</a></div>', course + '/exam');
        check(menu && !menu.rows.length && menu.sections.length === 1 && menu.sections[0] === site + course + '/homework');

        const labelled = scan('<div class="exercise-list"><article><a href="exercise/27">查看详情</a>' +
            '<a href="exercise/27">组合数学</a><span>未开始</span><span>截止时间：周末</span></article>' +
            '<ul class="pagination"><li><a href="?page=2">下一页</a></li></ul></div>');
        check(labelled && labelled.rows.length === 1 && labelled.rows[0].title === '组合数学');
        check(labelled.rows[0].deadline === '周末' && labelled.rows[0].state === '未开始');

        const valid = '<li><a href="quiz/21">概率测验</a></li>';
        check(scan('<ul class="quiz-list">' + valid + '<li>随机变量</li></ul>') === null);
        check(scan('<div class="chapterList"><div class="leafItem"><span class="type">考试</span></div></div>') === null);
        check(scan('<ul class="exam-list"><li><a href="exam/22"> </a></li></ul>') === null);
        check(scan('<ul class="exam-list"><li><a href="exam/23">甲</a><a href="exam/24">乙</a></li></ul>') === null);
        check(scan('<ul class="exercise-list"><li><a href="exercise/25/start">开始练习</a></li></ul>') === null);
        check(scan('<main><ul>' + valid + '</ul><p>暂无作业</p></main>') === null);
        check(scan('<div class="chapter-list"><a href="video/26">练习讲解</a></div>') === null);
        check(scan('<div class="exam-list"></div>') === null);
        check(scan('<div class="quiz-list"><p>暂无公告</p></div>') === null);
        check(scan('<div class="exam-list"><p hidden>暂无考试</p></div>') === null);
        check(scan('<ul class="task-list">' + valid + '</ul>', '/my-courses/current') === null);
        check(scan('<main><h2>作业</h2><a href="/help">帮助</a></main>') === null);
        check(scan('<div class="chapter-list"><a href="/exam/list">考试列表</a></div>') === null);
        check(scan('<div class="exam-list"><a href="exam/20?action=submit">期中考试</a></div>') === null);
        check(scan('<div class="exam-list">列表内容待加载</div><div class="homework-list">暂无作业</div>') === null);
        check(scan('<div class="exam-list"><div class="exam-row"><a href="exam/30">甲卷</a></div>' +
            '<div class="item"><span class="title">乙卷</span></div></div>') === null);
        const empty = scan('<section><h2>考试列表</h2><p>本课程暂无考试</p></section>');
        check(empty && !empty.rows.length && !empty.sections.length);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
