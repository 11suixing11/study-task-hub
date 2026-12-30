function testUcampusCourses() {
    const env = { platform: 'ucampus', mode: 'courses', url: 'https://u.unipus.cn/user/student/index' };
    let count = 0;
    function check(ok) {
        if (!ok) throw new Error('旧版课程识别失败');
        count++;
    }
    function scan(html) {
        document.body.innerHTML = html;
        return portalUcampusCourses(document, env);
    }
    function list(items) {
        return scan('<div class="my_course_box"><ul class="my_course_list">' + items + '</ul></div>');
    }
    const good = '<li><a href="mycourse?course_id=11">英语阅读</a></li>';
    try {
        const rows = list(good +
            '<li class="promo"><a href="mycourse?course_id=12">体验课程</a></li>' +
            '<li><a href="mycourse?course_id=13">U 校园 AI 新版</a></li>' +
            '<li><h3>新版听力</h3><a href="https://uai.unipus.cn/mycourse/14">进入课程</a></li>' +
            '<li hidden><a href="mycourse?course_id=15">旧条目</a></li>' +
            '<li><a href="mycourse?course_id=16#/courseCatalog">' +
            '<span class="course_name"> 综合   英语 </span><span>课程详情</span></a>' +
            '<a href="mycourse?course_id=16#/courseCatalog">进入课程</a>' +
            '<a href="homework/16">作业</a></li>');
        check(rows && rows.length === 2);
        check(rows[0].name === '英语阅读' && rows[0].url === 'https://u.unipus.cn/user/student/mycourse?course_id=11');
        check(rows[1].name === '综合 英语' && rows[1].url === 'https://u.unipus.cn/user/student/mycourse?course_id=16#/courseCatalog');

        const semantic = scan('<nav><a href="/mycourse/20">其他课程</a></nav>' +
            '<section><h2>我的课程（1）</h2><article><h3>大学写作</h3>' +
            '<a href="/user/student/courseCatalog?courseId=21">进入学习</a></article></section>');
        check(semantic && semantic.length === 1 && semantic[0].name === '大学写作');
        check(semantic[0].url === 'https://u.unipus.cn/user/student/courseCatalog?courseId=21');

        const cards = scan('<div class="my_course_box"><div class="my_course_list">' +
            '<p class="course_title">口语训练</p><a href="/mycourse/courseCatalog/31">课程目录</a></div>' +
            '<div class="my_course_list"><a href="/mycourse/32">听力训练</a></div></div>');
        check(cards && cards.length === 2 && cards[0].name === '口语训练' && cards[1].name === '听力训练');
        const links = scan('<div class="my_course_list">' +
            '<a class="course_name" href="/mycourse/33">精读</a>' +
            '<a class="course_name" href="/mycourse/34">泛读</a></div>');
        check(links && links.length === 2 && links[0].name === '精读' && links[1].name === '泛读');

        check(list(good + '<li><h3>缺少入口</h3></li>') === null);
        check(list(good + '<li><a href="mycourse?id=41">进入课程</a></li>') === null);
        check(list(good + '<li><a href="mycourse">缺少课程标识</a></li>') === null);
        check(list('<li><a href="/mycourse/42">读写</a><a href="/mycourse/43">翻译</a></li>') === null);
        check(list('<li><h3>口语</h3><a href="mycourse?id=44">开始作答</a></li>') === null);
        check(list('<li><h3>口语</h3><a href="mycourse?id=44">查看作业</a></li>') === null);
        check(list('<li><a href="/mycourse/doExam">口语</a></li>') === null);
        check(list('<li><a href="mycourse?id=45&amp;testId=9">听力</a></li>') === null);
        check(list('<li><a href="mycourse?id=46#/exam">考试</a></li>') === null);
        check(list('<li><a href="mycourse?id=46#/homeworkList">读写</a></li>') === null);
        check(list('<li><a href="mycourse?id=47">推荐课程</a></li>') === null);
        check(list(good + '<li><a href="mycourse?course_id=11">另一门课</a></li>') === null);
        check(list(good + '<li><a href="/mycourse/48" hidden>缺失入口</a><h3>翻译</h3></li>') === null);
        check(scan('<main><a href="/mycourse/51">首页链接</a><p>暂无课程</p></main>') === null);
        check(list('') === null);
        check(list('<li>暂无作业</li>') === null);
        check(list('<li><a href="/mycourse/52">暂无课程</a></li>') === null);
        check(list(good + '<li>暂无课程</li>') === null);
        const empty = list('<li>暂无课程</li>');
        check(Array.isArray(empty) && empty.length === 0);
        const message = scan('<div class="my_course_box"><h2>我的课程</h2>' +
            '<ul class="my_course_list"></ul><p>您还没有加入任何课程。</p></div>');
        check(Array.isArray(message) && message.length === 0);
        return count;
    } finally {
        document.body.innerHTML = '';
    }
}
