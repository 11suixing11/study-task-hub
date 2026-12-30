function testZhihuishuTasks() {
    let count = 0;
    const base = 'https://onlineweb.zhihuishu.com/onlinestuh5';
    const course = base + '#/course/18';
    const campus = 'https://onlinestuh5.zhihuishu.com/onlineWeb.html';
    function check(ok) {
        if (!ok) throw Error('智慧树任务识别异常');
        count++;
    }
    function scan(html, url = course) {
        document.body.innerHTML = html;
        return portalZhihuishuTasks(document, { platform: 'zhihuishu', url, mode: 'tasks' });
    }

    try {
        const shared = scan(
            '<main><h2>共享课 · 作业考试</h2><ul class="homework-list">' +
            '<li class="homework-item"><a class="title" href="#/homework/detail/21">图形练习</a>' +
            '<span class="status">待提交</span><time class="start-time">3 月 2 日</time>' +
            '<time class="end-time">3 月 9 日 18:00</time><a href="#/notice/3">公告</a></li>' +
            '<li style="display:none">缺失条目</li><li class="notice"><a href="#/exam/55">通知</a></li>' +
            '<li><a href="#/quizDetail?quizId=23&amp;courseId=18">随堂小测</a></li></ul></main>' +
            '<footer><a href="#/exam/76">其他考试</a></footer>');
        check(shared?.rows.length === 2 && shared.sections.length === 0);
        const [work, quiz] = shared.rows;
        check(work.title === '图形练习' && work.url === base + '#/homework/detail/21');
        check(work.state === '待提交' && work.begin === '3 月 2 日' && work.deadline === '3 月 9 日 18:00');
        check(quiz.title === '随堂小测' && quiz.url === base + '#/quizDetail?quizId=23&courseId=18');
        check(quiz.state === '' && quiz.begin === '' && quiz.deadline === '');

        const grid = scan(
            '<table><thead><tr><th>考试名称</th><th>结束时间</th><th>考试状态</th>' +
            '<th>开始时间</th><th>操作</th></tr></thead><tbody><tr>' +
            '<td>阶段检测</td><td>周五下午</td><td>尚未开放</td><td>周三上午</td>' +
            '<td><a href="/exam/info/12">查看详情</a></td></tr></tbody></table>',
            campus + '#/examList?recruitId=8');
        check(grid?.rows.length === 1 && grid.sections.length === 0);
        const exam = grid.rows[0];
        check(exam.title === '阶段检测' && exam.url === 'https://onlinestuh5.zhihuishu.com/exam/info/12');
        check(exam.state === '尚未开放' && exam.begin === '周三上午' && exam.deadline === '周五下午');

        const chapter = scan(
            '<section><h2>校内课 · 章节测验</h2><article><h3>数据整理</h3>' +
            '<span>已完成</span><p>截止时间：本周末</p><a href="#/test/31">查看</a></article></section>',
            campus + '#/courseHome?courseId=18');
        check(chapter?.rows.length === 1 && chapter.rows[0].title === '数据整理');
        check(chapter.rows[0].state === '已完成' && chapter.rows[0].deadline === '截止时间：本周末');

        const cards = scan(
            '<section><h2>作业考试</h2><div class="el-card"><ul class="exam-list">' +
            '<li><a href="#/exam/14">单元检测</a><a href="#/exam/start">开始考试</a></li>' +
            '<li><a href="#/notice/4">课程公告</a></li></ul></div>' +
            '<div class="quiz-list"><a href="#/quiz/15">课堂测验</a></div></section>');
        check(cards?.rows.length === 2 && cards.sections.length === 0);
        check(cards.rows[0].url === base + '#/exam/14' && cards.rows[1].title === '课堂测验');

        const menu = scan(
            '<nav class="course-menu"><a href="#/course/18/homeworkExam">作业考试</a>' +
            '<a href="#/course/18/homeworkExam">作业考试</a><a href="#/examList?courseId=18">考试列表</a>' +
            '<a href="#/examList?courseId=29">考试</a><a href="#/exam/12">考试</a>' +
            '<a href="#/exam?examId=42">考试</a><a href="#/exam/start">开始考试</a>' +
            '<a href="#/homework/submit">提交</a><a href="#/notice">课程公告</a></nav>');
        check(menu?.rows.length === 0 && menu.sections.length === 2);
        check(menu.sections[0] === base + '#/course/18/homeworkExam');
        check(menu.sections[1] === base + '#/examList?courseId=18');
        const mixed = scan(
            '<section><h2>作业考试</h2><ul><li><a href="#/homeworkList">作业</a></li>' +
            '<li><a href="#/exam/51">综合练习</a><a href="#/examList">考试</a></li></ul></section>');
        check(mixed?.rows.length === 1 && mixed.rows[0].title === '综合练习');
        check(mixed.sections.length === 1 && mixed.sections[0] === base + '#/homeworkList');
        check(scan('<nav><a href="#/exam">考试</a><a href="#/examList">我的考试</a></nav>', base) === null);
        check(scan('<header><nav><a href="#/exam">考试</a></nav></header>') === null);
        check(scan('<nav class="course-menu"><a href="#/examList/submitPaper">考试列表</a></nav>') === null);
        check(scan('<nav class="course-nav"><a href="#/examList?recruitId=7">考试列表</a></nav>',
            campus + '#/courseHome?recruitId=8') === null);
        check(scan('<div class="course-list"><nav class="course-menu"><a href="#/examList">考试</a></nav></div>') === null);

        check(scan('<ul class="exam-list"><li><a href="#/exam/1">单元一</a></li><li>单元二</li></ul>') === null);
        check(scan('<div class="exam-item"><a href="#/exam/1">查看详情</a></div>') === null);
        check(scan('<div class="exam-item"><a href="#/exam/2"><span class="status">已完成</span></a></div>') === null);
        check(scan('<div class="exam-item"><h3>综合练习</h3><a href="#/exam/1">开始</a></div>') === null);
        check(scan('<ul class="exam-list"><li><span>阶段检测</span><a href="#/examList">考试</a></li></ul>') === null);
        check(scan('<div class="exam-item"><a href="#/exam/detail?courseId=18">单元检测</a></div>') === null);
        check(scan('<div class="exam-item"><a href="#/exam/submitPaper">第一章</a></div>') === null);
        check(scan('<div class="work-item"><a href="#/homework/list">章节练习</a></div>') === null);
        check(scan('<ul class="quiz-list"><li><a href="#/quiz/1">甲</a><a href="#/quiz/2">乙</a></li></ul>') === null);
        check(scan('<div class="exam-item"><h3>期中</h3><a href="#/exam/start">开始考试</a></div>') === null);
        check(scan('<ul class="exam-list"></ul>') === null);
        check(scan('<main><a href="#/exam/1">公告</a><p>暂无数据</p></main>') === null);

        const none = scan('<section><h2>作业与考试</h2><p>暂无作业和考试</p></section>');
        check(none?.rows.length === 0 && none.sections.length === 0);
        const blank = scan('<div class="examList"><div class="el-table__empty-text">暂无数据</div></div>');
        check(blank?.rows.length === 0 && blank.sections.length === 0);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
