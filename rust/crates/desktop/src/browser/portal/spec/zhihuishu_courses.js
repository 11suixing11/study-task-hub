function testZhihuishuCourses() {
    let count = 0;
    const home = 'https://onlineweb.zhihuishu.com/onlinestuh5';
    const campus = 'https://onlinestuh5.zhihuishu.com/';
    function scan(html, url = home) {
        document.body.innerHTML = html;
        return portalZhihuishuCourses(document, { platform: 'zhihuishu', url, mode: 'courses' });
    }
    function check(ok) {
        if (!ok) throw new Error('智慧树课程识别失败');
        count++;
    }

    try {
        const card = `<div class="course-card">
            <a href="#/courseHome/12"><span class="course-name">基础   绘画</span></a>
            <span>学习进度</span><a href="#/courseHome/12">继续学习</a>
            <a href="#/homeworkExam?courseId=12">作业考试</a>
            <a href="#/exam/detail/7?courseId=12">期末测验</a>
        </div>`;
        const shared = scan(`<nav><a href="#/course/99">共享课</a></nav>
            <div class="course-list">${card}
                <div class="course-item" hidden><span>未展示</span></div>
                <a class="course-item" href="/onlinestuh5#/courseDetail/23">
                    <span class="courseName">城市规划</span><span>共享课</span>
                </a>
            </div>`);
        check(shared?.length === 2);
        check(shared[0].name === '基础 绘画' && shared[0].url === home + '#/courseHome/12');
        check(shared[1].name === '城市规划' && shared[1].url === home + '#/courseDetail/23');

        const mixed = scan(`<section><header><h2>共享课（1）</h2></header>
            <ul><li><a href="#/course/41">自然观察</a></li>
            <li><a href="#/exam">考试入口</a></li></ul></section>
            <section><h2>校内课</h2><article><h3>工程制图</h3>
            <a href="stuStudy?recruitAndCourseId=42#/studyVideo">进入课程</a>
            <a href="#/homework/detail/2">随堂作业</a></article></section>
            <a href="#/course/99">目录外推荐</a>`, campus);
        check(mixed?.length === 2);
        check(mixed[0].name === '自然观察' && mixed[0].url === campus + '#/course/41');
        check(mixed[1].name === '工程制图' && mixed[1].url === campus + 'stuStudy?recruitAndCourseId=42#/studyVideo');

        const table = scan(`<table><caption>我的课程</caption><thead><tr><th>课程名称</th></tr></thead>
            <tbody><tr><td class="course_name">园林设计</td>
            <td><a href="?courseId=3">进入学习</a></td></tr></tbody></table>`);
        check(table?.length === 1 && table[0].name === '园林设计' && table[0].url === home + '?courseId=3');

        const scoped = scan(`<section aria-label="校内课">
            <div><span class="course-name">手绘</span><a href="#/course/9">进入学习</a>
                <a href="#/course/9/taskDetail/8">课后练习</a></div>
            <section><h3>推荐课程</h3><a class="course-card" href="#/course/7">版画</a></section>
            <a href="#/course/9">手绘</a>
        </section>`);
        check(scoped?.length === 1 && scoped[0].name === '手绘' && scoped[0].url === home + '#/course/9');

        check(scan(`<div class="course-list">${card}<div class="course-card"><h3>缺少入口</h3></div></div>`) === null);
        check(scan('<ul class="course-list"><li><a href="#/course/1">篆刻</a></li><li>书法</li></ul>') === null);
        check(scan('<ul class="course-list"><li>暂无课程</li><li><a>书法</a></li></ul>') === null);
        check(scan('<a class="course-card" href="#/studentIndex">书法</a>') === null);
        check(scan('<a class="course-card" href="#/course/4/workDetail/3">书法</a>') === null);
        check(scan('<a class="course-card" href="#/course/4?examId=3">书法</a>') === null);
        check(scan('<div class="courseItem"><a href="#/course/7">进入课程</a></div>') === null);
        check(scan('<div class="course-item"><h3>书法</h3><a href="#/exam">作业考试</a></div>') === null);
        check(scan('<div class="course-item"><h3>书法</h3><a href="#/course/4/homework/1">书法</a></div>') === null);
        check(scan('<article class="course-card"><h3>书法</h3><a href="#/course/4">进入</a><a href="#/course/5">进入</a></article>') === null);
        check(scan('<main><h2>推荐内容</h2><a href="#/course/6">设计赏析</a></main>') === null);
        check(scan('<section><h2>共享课</h2><p>正在加载</p></section>') === null);
        check(scan('<div class="courseList"><p hidden>暂无课程</p></div>') === null);
        check(scan('<div class="courseList"><p>暂无作业</p></div>') === null);
        check(scan('<section><h2>共享课</h2><p>暂无课程</p></section><section><h2>校内课</h2><p>加载中</p></section>') === null);
        check(scan('<section><h2>校内课</h2><p>暂无校内课</p></section>')?.length === 0);
        check(scan('<div class="course-list"><div class="empty">暂无课程</div></div>')?.length === 0);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
