function testChaoxingCourses() {
    const env = { platform: 'chaoxing', url: 'https://i.chaoxing.com/base/courses', mode: 'courses' };
    let count = 0;
    function check(condition) {
        if (!condition) throw new Error('学习通课程识别失败');
        count++;
    }
    function scan(html) {
        document.body.innerHTML = html;
        return portalChaoxingCourses(document, env);
    }

    try {
        const courses = scan(`
            <nav><a href="/course/101">课程导航</a></nav>
            <div id="courseList"><ul class="course-list">
                <li class="course">
                    <div class="course-cover">
                        <a href="//mooc1.chaoxing.com/visit/stucoursemiddle?courseid=11&amp;clazzid=22">封面</a>
                    </div>
                    <h3 class="course-name">
                        <a href="//mooc1.chaoxing.com/visit/stucoursemiddle?courseid=11&amp;clazzid=22">基础   写作</a>
                    </h3>
                    <a href="/mooc2/work/list?courseid=11">作业</a>
                    <a href="/exam/list?courseid=11">考试</a>
                </li>
                <li class="course-item">
                    <a class="course-cover" href="/mooc2/course/study?courseId=33">进入课程</a>
                    <div class="course-info"><h3>艺术欣赏</h3></div>
                </li>
                <li hidden class="course"><span class="course-name">隐藏课程</span></li>
                <li><a href="/course/list">全部课程</a></li>
                <li class="work-list"><a class="course-name" href="/course/88">作业</a></li>
                <li class="exam-list"><a href="/course/99">考试</a></li>
            </ul></div>`);
        check(courses && courses.length === 2);
        check(courses[0].name === '基础 写作');
        check(courses[0].url === 'https://mooc1.chaoxing.com/visit/stucoursemiddle?courseid=11&clazzid=22');
        check(courses[1].name === '艺术欣赏' && courses[1].url === 'https://i.chaoxing.com/mooc2/course/study?courseId=33');

        const semantic = scan(`
            <section><h2>我学的课</h2><ol>
                <li><a href="https://mooc1.chaoxing.com/mycourse/studentcourse?courseId=44">应用数学</a></li>
                <li><a href="/notice">公告</a></li>
            </ol></section>
            <table><caption>我的课程</caption><tbody>
                <tr><td><a href="../course/55">自然地理</a></td><td>春季</td></tr>
            </tbody></table>`);
        check(semantic && semantic.length === 2);
        check(semantic[0].name === '应用数学' && semantic[0].url === 'https://mooc1.chaoxing.com/mycourse/studentcourse?courseId=44');
        check(semantic[1].name === '自然地理' && semantic[1].url === 'https://i.chaoxing.com/course/55');

        const card = `<div class="courseItem">
            <a href="/course/66"><span class="courseName">摄影</span><span>已加入</span></a>
            <a style="display:none" href="/course/77">隐藏入口</a>
        </div>`;
        const one = scan(`<div class="courseList">${card}</div>`);
        check(one && one.length === 1 && one[0].name === '摄影' && one[0].url === 'https://i.chaoxing.com/course/66');
        const nested = scan(`<ul id="courseList"><li class="course-item">
            <a class="course" href="/mooc-ans/visit/stucoursemiddle?courseid=88">素描</a>
        </li></ul>`);
        check(nested && nested.length === 1 && nested[0].url === 'https://i.chaoxing.com/mooc-ans/visit/stucoursemiddle?courseid=88');
        check(scan(`<div class="courseList">${card}<div class="course-card"><span class="course-name">缺入口</span></div></div>`) === null);
        check(scan(`<div id="courseList">${card}<article><h3>缺少链接</h3></article></div>`) === null);
        check(scan(`<div id="courseList">${card}<article><h3>入口不可见</h3><a hidden href="/course/77">进入</a></article></div>`) === null);
        check(scan(`<div id="courseList">${card}<a href="/mooc2/course/study">缺少课程标识</a></div>`) === null);
        check(scan(`<div id="courseList"><a class="course-cover" href="/course/77">封面</a></div>`) === null);
        check(scan(`<div id="courseList"><article><a class="course-cover" href="/course/77">进入课程</a></article></div>`) === null);
        check(scan(`<div id="courseList"><a class="course-name" href="#">无效入口</a></div>`) === null);
        check(scan(`<ul class="course-list"><li>
            <a class="course-cover" href="/course/11">封面</a>
            <a class="course-name" href="/course/12">不同入口</a>
        </li></ul>`) === null);

        check(scan('<main><a href="/course/77">站内推荐</a></main>') === null);
        check(scan('<main><h1>我的课程</h1><p><a href="/course/77">推荐链接</a></p></main>') === null);
        check(scan('<div id="workList"><div class="null-data">暂无作业</div></div>') === null);
        check(scan('<div class="null-data">暂无数据</div>') === null);
        check(scan('<div class="course-list"><a href="/work/list?courseid=77">作业</a></div>') === null);
        check(scan('<div id="courseList"></div>') === null);
        check(scan('<div id="courseList"><div hidden class="null-data">暂无课程</div></div>') === null);
        check(scan(`<div id="courseList">${card}<div class="null-data">暂无课程</div></div>`) === null);
        const empty = scan('<div id="courseList"><div class="null-data">您还没有加入任何课程</div></div>');
        check(Array.isArray(empty) && empty.length === 0);
        const plain = scan('<div class="course-list">暂无课程</div>');
        check(Array.isArray(plain) && plain.length === 0);
        const standalone = scan('<div class="null-data">暂无相关课程</div>');
        check(Array.isArray(standalone) && standalone.length === 0);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
