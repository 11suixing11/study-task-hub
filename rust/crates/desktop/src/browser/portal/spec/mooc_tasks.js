function testMoocTasks() {
    const site = 'https://www.icourse163.org';
    const course = site + '/learn/DEMO-101?tid=81';
    let count = 0;
    function check(ok) {
        if (!ok) throw Error('慕课任务识别失败');
        count++;
    }
    function read(html, url = course + '#/learn/announce') {
        document.body.innerHTML = html;
        return portalMoocTasks(document, {platform: 'mooc', mode: 'tasks', url});
    }

    try {
        const normal = read(`
            <div class="m-quizList">
                <div class="u-quizItem">
                    <a class="j-title" href="#/learn/quiz?id=51">第一周 测验</a>
                    <a href="#/learn/forum">讨论区</a>
                    <span class="j-status">已提交，待评分</span>
                    <span class="j-startTime">周一 09:00</span>
                    <span class="j-deadline">周五 18:00</span>
                </div>
                <ul><li><div class="u-homeworkItem">
                    <a href="/homework/72">图形互评作业</a>
                    <span hidden class="status">已结束</span>
                </div></li></ul>
                <div class="u-quizItem" hidden>旧测验</div>
                <ul><li><a href="#/learn/forum">讨论区</a></li></ul>
                <div class="m-recommend"><div class="u-quizItem">课程推荐</div></div>
            </div>
            <section><h2>讨论区</h2><article class="u-quiz"><a href="/quiz/4">测验交流</a></article></section>`);
        check(normal?.rows.length === 2 && normal.sections.length === 0);
        const [quiz, work] = normal.rows;
        check(quiz.title === '第一周 测验' && quiz.url === course + '#/learn/quiz?id=51');
        check(quiz.state === '已提交，待评分' && quiz.begin === '周一 09:00' && quiz.deadline === '周五 18:00');
        check(work.title === '图形互评作业' && work.url === site + '/homework/72');
        check(work.state === '' && work.begin === '' && work.deadline === '');

        const semantic = read(`
            <section><h2>互评作业</h2>
                <article><h3>作品互评</h3><a href="#/learn/peerreview?id=12">查看详情</a>
                    <span>待互评</span><p>开放时间：明天</p><p>截止时间：周日</p>
                </article>
            </section>
            <table><caption>期末考试</caption>
                <thead><tr><th>状态</th><th>考试名称</th><th>截止日期</th><th>开始时间</th></tr></thead>
                <tbody><tr><td>未开始</td><td><a href="/exam/detail/83">综合测试</a></td>
                    <td>六月三日</td><td>六月一日</td></tr></tbody>
            </table>`);
        check(semantic?.rows.length === 2);
        const [peer, exam] = semantic.rows;
        check(peer.title === '作品互评' && peer.url === course + '#/learn/peerreview?id=12');
        check(peer.state === '待互评' && peer.begin === '开放时间：明天' && peer.deadline === '截止时间：周日');
        check(exam.title === '综合测试' && exam.url === site + '/exam/detail/83');
        check(exam.state === '未开始' && exam.begin === '六月一日' && exam.deadline === '六月三日');

        const byColumn = read(`<table><thead><tr><th>作业名称</th><th>状态</th></tr></thead>
            <tbody><tr><td><a href="/assignment/54">推荐系统设计</a></td><td>未完成</td></tr></tbody></table>`);
        check(byColumn?.rows.length === 1 && byColumn.rows[0].title === '推荐系统设计' && byColumn.rows[0].state === '未完成');

        const nav = `<div class="m-learnleft">
            <a href="#/learn/quiz">测验与作业</a><a href="#/learn/quiz">测验与作业</a>
            <a href="#/learn/examList">期末考试</a><a href="#/learn/exam?id=14">考试</a>
            <a href="#/learn/quiz/73">作业</a><a href="#/learn/quizList">开始测验</a>
            <a href="/exam/submit">考试</a><a href="#/learn/forum">讨论区</a>
            <a href="/learn/DEMO-202?tid=81#/learn/exam">考试</a>
            <a href="/learn/DEMO-101?tid=99#/learn/quiz">作业</a>
            <a class="j-startExam" href="#/learn/exam">考试</a><a hidden href="#/learn/homework">作业</a></div>`;
        const menu = read(nav);
        check(menu?.rows.length === 0 && menu.sections.length === 2);
        check(menu.sections[0] === course + '#/learn/quiz' && menu.sections[1] === course + '#/learn/examList');
        check(read(nav, site + '/home.htm') === null);
        const mixed = read(nav + `<a class="u-quiz" href="#/learn/quiz?id=7">
            <span class="u-title">随堂测验</span><span class="u-status">进行中</span></a>`, course + '#/learn/quiz');
        check(mixed?.sections.length === 1 && mixed.sections[0] === course + '#/learn/examList');
        check(mixed.rows.length === 1 && mixed.rows[0].title === '随堂测验' && mixed.rows[0].state === '进行中');

        const content = '<ul class="m-taskList"><li><a href="#/learn/content?type=detail&amp;id=91">单元测验</a></li></ul>';
        check(read(content)?.rows[0]?.url === course + '#/learn/content?type=detail&id=91');
        check(read(content.replace('单元测验', '课程视频')) === null);

        const valid = '<li><a href="/quiz/71">章节测验</a></li>';
        for (const broken of [
            '<li>缺少入口</li>', '<li><a href="/exam/72">查看详情</a></li>',
            '<li><a href="#/learn/quiz">目录</a></li>', '<li><a href="/course/74">课程</a></li>',
            '<li><a href="/quiz/75">甲</a><a href="/quiz/76">乙</a></li>'
        ]) {
            check(read(nav + '<ul class="m-quizList">' + valid + broken + '</ul>') === null);
        }
        check(read('<a href="/quiz/1">测验</a><section><h2>推荐课程</h2><ul>' + valid + '</ul></section>') === null);
        check(read('<div class="m-quizList"><p>数据加载中</p></div>') === null);
        check(read('<ul class="m-quizList"><li>暂无作业</li><li>链接缺失</li></ul>') === null);
        check(read('<section><h2>讨论区</h2><p>暂无作业</p></section>') === null);
        const empty = read('<section><h2>测验与作业</h2><p class="u-empty">本课程暂无测验与作业。</p></section>');
        check(empty?.rows.length === 0 && empty.sections.length === 0);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
