function testRainTasks() {
    const body = document.body;
    const rain = {platform: "yuketang", url: "https://www.yuketang.cn/v2/web/studentLog/42", mode: "tasks"};
    const river = {platform: "changjiang", url: "https://changjiang.yuketang.cn/v2/web/course/72", mode: "tasks"};
    let checks = 0;
    function check(condition, reason) {
        if (!condition) throw new Error(reason);
        checks++;
    }
    function read(env, html) {
        body.innerHTML = html;
        return portalRainTasks(document, env);
    }

    try {
        const log = read(rain, `
            <a href="/v2/web/homework/99">其他课程的作业</a>
            <div class="student-log">
                <div class="log-item"><span class="type">讨论</span><a href="/v2/web/discussion/11">作业交流</a></div>
                <div class="log-item"><span class="type">课堂活动</span><a href="/v2/web/quiz/12">投票</a></div>
                <div class="log-item" hidden><span class="type">作业</span>尚未显示</div>
                <div class="log-item">
                    <span class="type">课后作业</span><a class="title" href="/v2/web/homework/13">向量练习</a>
                    <span class="status">待提交</span><time class="start-time">周一 09:00</time>
                    <span class="deadline">截止于周五 18:00</span><a href="/v2/web/homework/13/start">开始作答</a>
                </div>
                <div class="log-item"><a href="../quiz/14">单元检测</a></div>
            </div>`);
        check(log && log.rows.length === 2 && !log.sections.length, "学习日志筛选失败");
        const first = log.rows[0];
        check(first.title === "向量练习" && first.url === "https://www.yuketang.cn/v2/web/homework/13", "作业链接错误");
        check(first.state === "待提交" && first.begin === "周一 09:00" && first.deadline === "截止于周五 18:00", "原始字段丢失");
        const second = log.rows[1];
        check(second.title === "单元检测" && second.url === "https://www.yuketang.cn/v2/web/quiz/14", "测验地址错误");
        check(second.state === "" && second.begin === "" && second.deadline === "", "未知字段误填");

        const table = read(river, `
            <table><caption>课堂测验</caption>
                <thead><tr><th>名称</th><th>截止时间</th><th>状态</th><th>开放时间</th></tr></thead>
                <tbody><tr><td><a href="/v2/web/quiz?quizId=21">图形基础</a></td>
                    <td>周六上午</td><td>已结束</td><td>周五下午</td></tr></tbody>
            </table>`);
        check(table && table.rows.length === 1 && table.rows[0].title === "图形基础", "表格识别失败");
        const quiz = table.rows[0];
        check(quiz.url === "https://changjiang.yuketang.cn/v2/web/quiz?quizId=21", "长江雨课堂地址错误");
        check(quiz.state === "已结束" && quiz.deadline === "周六上午" && quiz.begin === "周五下午", "表头对应错误");

        const nav = read(river, `
            <nav>
                <a href="/v2/web/course/72/homework">作业</a>
                <a href="/v2/web/course/72/quiz/list">测验</a>
                <a href="/v2/web/course/72/homework">作业</a>
                <a href="/v2/web/course/73/exam">考试</a>
                <a href="/v2/web/course/72/exam?courseId=73">考试</a>
                <a href="/v2/web/course/72/start/test">测验</a>
                <a href="/v2/web/course/72/homework/24">作业</a>
                <a href="/v2/web/course/72/quiz?id=25">测验</a>
                <a href="/v2/web/course/72/exam">开始考试</a>
                <a href="/v2/web/course/72/test/submit">提交</a>
                <a href="/v2/web/course/72/discussion">讨论</a>
            </nav>`);
        check(nav && !nav.rows.length && nav.sections.length === 2, "课堂目录筛选失败");
        check(nav.sections[0] === river.url + "/homework" && nav.sections[1] === river.url + "/quiz/list", "目录地址错误");

        const pro = {platform: "yuketang", url: "https://pro.yuketang.cn/v2/web/studentLog/8", mode: "tasks"};
        const mixed = read(pro, `
            <div class="course-tabs"><a href="?tab=exam">考试</a></div>
            <section><h2>学习日志</h2>
                <article><strong>作业</strong><h3>数据整理</h3><a href="/v2/web/task/81">查看详情</a>
                    <time>发布时间：昨天</time><time>截止时间：明天</time></article>
                <article><strong>讨论</strong><a href="/v2/web/task/82">课后作业交流</a></article>
            </section>`);
        check(mixed && mixed.rows.length === 1 && mixed.rows[0].title === "数据整理", "语义列表识别失败");
        check(mixed.rows[0].deadline === "截止时间：明天" && !mixed.rows[0].begin, "时间标签混淆");
        check(mixed.sections.length === 1 && mixed.sections[0] === pro.url + "?tab=exam", "日志目录错误");

        check(read(rain, '<div class="homework-list"><p>暂无作业</p></div>')?.rows.length === 0, "作业空态错误");
        const empty = read(river, '<section><h2>测验</h2><div class="el-empty">暂无数据</div></section>');
        check(empty && !empty.rows.length && !empty.sections.length, "测验空态错误");
        check(read(rain, '<div class="log-list"><p>暂无数据</p></div>') === null, "混合日志误判为空");
        check(read(rain, '<div class="homework-list"></div>') === null, "空壳误判为空");
        check(read(river, '<a href="/v2/web/quiz/29">测验</a><p>暂无作业</p>') === null, "无关页面误识别");
        check(read(rain, '<div class="classroom-card"><a href="/v2/web/studentLog/9">学习日志</a></div>') === null, "错误选择课堂");
        check(read(rain, `<ul class="homework-list">
            <li><a href="/v2/web/homework/31">完整条目</a></li><li>缺少链接</li></ul>`) === null, "残缺作业未拒绝");
        check(read(river, '<div class="quiz-list"><article><a href="/v2/web/quiz/32">查看详情</a></article></div>') === null, "缺失标题未拒绝");
        check(read(rain, '<div class="homework-list"><a href="/v2/web/homework/32"><span class="status">未提交</span></a></div>') === null, "状态误作标题");
        check(read(rain, '<div class="homework-list"><a href="/v2/web/homework/32">代数</a><a>几何</a></div>') === null, "无地址条目未拒绝");
        check(read(river, '<ul class="quiz-list"><li><a href="/v2/web/course/73/quiz/32">其他课堂测验</a></li></ul>') === null, "跨课堂任务误识别");
        check(read(rain, '<ul class="log-list"><li><a href="/v2/web/quiz/33">图形练习</a></li><li>测验</li></ul>') === null, "丢弃残缺日志");
        check(read(rain, '<section><h2>学习日志</h2><article><strong>测验</strong><button>开始测验</button></article></section>') === null, "操作按钮误识别");
        check(read(rain, '<ul class="homework-list"><li><a href="/v2/web/studentLog/42/homework">作业目录</a></li></ul>') === null, "目录误识别为任务");
        check(read(river, `<ul class="quiz-list"><li>
            <a href="/v2/web/quiz/34">检测甲</a><a href="/v2/web/quiz/35">检测乙</a></li></ul>`) === null, "多条链接未拒绝");
        return checks;
    } finally {
        body.innerHTML = "";
    }
}
