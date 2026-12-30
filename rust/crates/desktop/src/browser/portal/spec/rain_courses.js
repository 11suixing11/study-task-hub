function testRainCourses() {
    let count = 0;
    function check(condition) {
        if (!condition) throw new Error("雨课堂课程识别失败");
        count++;
    }
    function read(html, host = "www") {
        document.body.innerHTML = html;
        return portalRainCourses(document, {
            platform: host === "changjiang" ? "changjiang" : "yuketang",
            url: "https://" + host + ".yuketang.cn/v2/web/index",
            mode: "courses"
        });
    }

    try {
        const card = '<div class="classroom-item"><h3 class="classroom-name">基础力学</h3>' +
            '<a href="/v2/web/discussion/4">讨论</a><a href="./studentLog/41">学习日志</a>' +
            '<a href="/v2/web/classroom/41/activity">课堂活动</a><a href="/v2/web/homework/4">作业和测验</a></div>';
        const list = html => '<div class="classroom-list">' + html + '</div>';
        const courses = read('<nav><a href="/v2/web/studentLog/2">导航</a></nav>' +
            list(card + '<a class="classroom-card" href="/v2/web/classroom/42"><span class="classroom-name">工程制图</span></a>' +
                '<div class="classroom-item" hidden>隐藏项</div><a href="/v2/web/activity/8">课堂活动</a>'));
        check(courses?.length === 2);
        check(courses[0].name === "基础力学" && courses[0].url === "https://www.yuketang.cn/v2/web/studentLog/41");
        check(courses[1].name === "工程制图" && courses[1].url === "https://www.yuketang.cn/v2/web/classroom/42");

        const river = read('<section><header><h2>我听的课（2）</h2></header><ol>' +
            '<li><a href="studentLog/51">  数据   分析 </a></li>' +
            '<li><h3>算法设计</h3><a href="/v2/web/classroom/52/studentLog">学习日志</a></li>' +
            '<li><a href="/v2/web/discussion/6">分组讨论专题</a></li></ol></section>' +
            '<aside><a class="course-card" href="/v2/web/course/11">推荐</a></aside>', "changjiang");
        check(river?.length === 2);
        check(river[0].name === "数据 分析" && river[0].url === "https://changjiang.yuketang.cn/v2/web/studentLog/51");
        check(river[1].name === "算法设计" && river[1].url === "https://changjiang.yuketang.cn/v2/web/classroom/52/studentLog");

        const pro = read('<article class="classroom-card"><span class="title">线性代数</span>' +
            '<a href="/v2/web/studentLog?classroom_id=61">学习日志</a></article>', "pro");
        check(pro?.length === 1 && pro[0].name === "线性代数" && pro[0].url === "https://pro.yuketang.cn/v2/web/studentLog?classroom_id=61");

        const mixed = read('<section><h2>我的课堂</h2>' + list(
            '<a href="./studentLog/71">高等数学</a><div class="classroom-card">' +
            '<a href="./classroom/72">概率论</a><a href="./studentLog/72">学习日志</a></div>') +
            '<a href="/help">使用帮助</a></section>');
        check(mixed?.length === 2 && mixed[0].name === "高等数学");
        check(mixed[1].name === "概率论" && mixed[1].url === "https://www.yuketang.cn/v2/web/studentLog/72");

        const sections = read('<main><h2>我的课堂</h2><ul><li><a href="./studentLog/73">材料力学</a></li></ul>' +
            '<h2>课堂活动</h2><ul><li><a href="./studentLog/74">活动回顾</a></li></ul></main>', "changjiang");
        check(sections?.length === 1 && sections[0].name === "材料力学");

        check(read(list(card + '<div class="classroom-item"><h3>缺少入口</h3></div>')) === null);
        check(read(list('<li><h3 hidden>不可见标题</h3><a href="./studentLog/7">学习日志</a></li>')) === null);
        check(read(list(card + '<li><span>通信原理</span><a href="./homework/9">作业</a></li>')) === null);
        check(read(list('<a href="./classroom/7?tab=activity">互动专题</a>')) === null);
        check(read('<section><h2>推荐课程</h2><a class="course-card" href="./course/2">开放课程</a></section>') === null);
        check(read(list('<li><a href="/v2/web/studentLog/7">学习日志</a></li>'), "changjiang") === null);
        check(read(list('<li><h3>离散数学</h3><a href="/v2/web/classroom/9/homework">作业和测验</a></li>')) === null);
        check(read(list('<li><a href="./studentLog/1">甲</a><a href="./studentLog/2">乙</a></li>')) === null);
        check(read('<main><a href="/v2/web/studentLog/33">普通链接</a><p>暂无作业</p></main>') === null);
        check(read(list("")) === null);
        check(read(list('<p class="empty">暂无讨论</p>')) === null);
        check(read(list('<p class="empty">暂无课堂</p>'))?.length === 0);
        check(read('<section><h2>我的课程</h2><p>您还没有加入任何课程</p></section>', "changjiang")?.length === 0);
        check(read(list(card + '<p class="empty">暂无课堂</p>')) === null);
        return count;
    } finally {
        document.body.innerHTML = "";
    }
}
