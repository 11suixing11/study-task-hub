function testChaoxingTasks() {
    let count = 0;
    const origin = 'https://mooc1.chaoxing.com';
    const current = origin + '/mooc2/work/list?courseId=21&classId=7';
    function scan(html, url = current) {
        document.body.innerHTML = html;
        return portalChaoxingTasks(document, {platform: 'chaoxing', url, mode: 'tasks'});
    }
    function check(condition) {
        if (!condition) throw Error('学习通任务识别异常');
        count++;
    }
    try {
        const work = `<li class="work-item">
            <h3 class="work-name"><a href="viewWork?courseId=21&amp;workId=34">单元  练习</a></h3>
            <span class="work-status">待批阅</span><span class="start-time">周一 08:00</span>
            <span class="end-time">周五 18:00</span><a href="/notice/3">课程公告</a>
        </li>`;
        const result = scan(`<div id="workList"><ul class="work-list">
            ${work}
            <li class="notice"><a href="/work/99">作业说明</a></li>
            <li hidden><a href="/work/77">隐藏条目</a></li>
            <li><a href="/work/viewWork?workId=35">复习练习</a></li>
        </ul></div><a href="/work/61">推荐链接</a>`);
        check(result && result.rows.length === 2 && !result.sections.length);
        const [first, second] = result.rows;
        check(first.title === '单元 练习' && first.url === origin + '/mooc2/work/viewWork?courseId=21&workId=34');
        check(first.state === '待批阅' && first.begin === '周一 08:00' && first.deadline === '周五 18:00');
        check(second.title === '复习练习' && second.url === origin + '/work/viewWork?workId=35');
        check(second.begin === '' && second.deadline === '' && second.state === '');

        const exams = scan(`<table>
            <thead><tr><th>考试名称</th><th>截止时间</th><th>状态</th><th>开始时间</th></tr></thead>
            <tbody><tr><td><a href="/exam-ans/exam/test/detail?examId=45">期中检测</a></td>
            <td>周三 12:00</td><td>待开放</td><td>周二 10:00</td></tr></tbody></table>`);
        check(exams && exams.rows.length === 1 && exams.rows[0].title === '期中检测');
        check(exams.rows[0].begin === '周二 10:00' && exams.rows[0].deadline === '周三 12:00' && exams.rows[0].state === '待开放');
        const quiz = scan(`<section><h2>章节测验</h2><article><h3>基础概念</h3>
            <time>开始时间：明天</time><p>截止时间：下周</p><span>未开始</span>
            <a href="/quiz/81">查看详情</a></article></section>`);
        check(quiz && quiz.rows.length === 1 && quiz.rows[0].title === '基础概念');
        check(quiz.rows[0].begin === '开始时间：明天' && quiz.rows[0].deadline === '截止时间：下周' && quiz.rows[0].state === '未开始');

        const menu = scan(`<nav class="course-menu">
            <a href="/mooc2/work/list?courseId=21">作业</a>
            <a href="/exam-ans/mooc2/exam/exam-list?courseId=21">考试列表</a>
            <a href="/mooc2/work/list?courseId=21">作业</a>
            <a href="/work/list?courseId=22">作业</a>
            <a href="/exam/list?classId=8">考试</a>
            <a href="/work/list?workId=83">作业</a>
            <a href="/work/dowork?workId=83">作业</a>
            <a href="/exam/list">开始考试</a>
            <a href="/work/submit">作业</a>
            <a href="/work/list">考试</a>
        </nav><a href="/quiz/list">测验</a>`, origin + '/mycourse/studentcourse?courseId=21&classId=7');
        check(menu && !menu.rows.length && menu.sections.length === 2);
        check(menu.sections[0] === origin + '/mooc2/work/list?courseId=21');
        check(menu.sections[1] === origin + '/exam-ans/mooc2/exam/exam-list?courseId=21');

        for (const html of [
            '<div class="null-data">暂无作业</div>',
            '<div class="exam-list"><p class="null-data">暂无数据</p></div>',
            '<section><h2>考试列表</h2><p class="empty">暂无考试</p></section>'
        ]) {
            const blank = scan(html);
            check(blank && !blank.rows.length && !blank.sections.length);
        }
        for (const html of [
            '<div class="workList">加载中</div>',
            '<div class="null-data">暂无数据</div>',
            '<div class="null-data">暂无课程</div>',
            '<ul class="course-list"><li><a href="/work/82">作业</a></li></ul>',
            '<a href="/work/list">作业</a><a href="/exam/81">期末检测</a>',
            '<ul id="workList"><li><a href="/work/82">查看</a></li></ul>',
            '<ul id="workList"><li><a href="dowork?courseId=21&amp;workId=34">单元练习</a></li></ul>',
            '<ul class="exam-list"><li><a href="/exam/startExam?examId=45">期中检测</a></li></ul>',
            '<div class="workList"><div><h3>单元练习</h3><a href="/work/viewWork?workId=34">去作答</a></div></div>',
            '<ul class="task-list"><li><h3>练习</h3><a href="/work/list">作业列表</a></li></ul>',
            '<ul class="workList"><li><a href="/work/1">第一项</a><a href="/work/2">第二项</a></li></ul>',
            `<ul id="workList">${work}<li><h3>缺少链接</h3></li></ul>`,
            `<ul class="work-list">${work}<li><a href="/work/41"></a></li></ul>`
        ]) check(scan(html) === null);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
