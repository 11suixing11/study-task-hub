function testXuetangCourses() {
    const site = "https://www.xuetangx.com";
    const env = {platform: "xuetang", mode: "courses", url: site + "/my-courses/current"};
    let count = 0;
    function check(condition) {
        if (!condition) throw Error("学堂在线课程识别失败");
        count++;
    }
    function read(html) {
        document.body.innerHTML = html;
        return portalXuetangCourses(document, env);
    }
    try {
        const courses = read(`
            <nav><a class="course-card" href="/learn/menu">课程导航</a></nav>
            <div class="my-courses">
                <ul role="tablist"><li>当前课程</li><li>往期课程</li></ul>
                <div class="course-list">
                    <div class="course-card">
                        <div class="course-item" hidden>已隐藏</div>
                        <h3 class="course-name">线性   代数</h3>
                        <a href="/learn/demo/101?term=2">线性代数</a>
                        <a href="/learn/demo/101?term=2">线性代数课程详情</a>
                        <a href="/learn/demo/video/9">视频</a>
                    </div>
                    <a class="course-item" href="../course/demo/102"><span class="course-title">概率论</span> 学习中</a>
                    <a class="course-card" href="/learn/demo/video/8">视频预览</a>
                    <div class="course-card" hidden>不可见课程</div>
                </div>
            </div>
            <section><h2>推荐课程</h2>
                <div class="course-card"><a href="/course/new">推荐内容</a></div>
            </section>
            <aside><div class="course-card"><a href="/course/other">推荐课程</a></div></aside>`);
        check(courses && courses.length === 2);
        check(courses[0].name === "线性 代数" && courses[0].url === site + "/learn/demo/101?term=2");
        check(courses[1].name === "概率论" && courses[1].url === site + "/course/demo/102");

        const project = read(`
            <section><header><h2>多课程项目</h2></header>
                <article><h3>科学基础</h3>
                    <ul>
                        <li><a href="/learn/math">高等数学</a></li>
                        <li><h4>普通物理</h4><a href="/course/physics/1">普通物理课程详情</a></li>
                        <li><a href="/learn/math/video/2">课程视频</a></li>
                        <li><a href="/learn/math/announcement/1">课程公告</a></li>
                    </ul>
                </article>
            </section>
            <a href="/course/outside">浏览更多</a>`);
        check(project && project.length === 2);
        check(project[0].name === "高等数学" && project[0].url === site + "/learn/math");
        check(project[1].name === "普通物理" && project[1].url === site + "/course/physics/1");

        const actionOnly = '<section><h2>多课程项目</h2><ul><li><h4>普通物理</h4>'
            + '<a href="/learn/physics/1">开始学习</a></li></ul></section>';
        check(read(actionOnly) === null);
        check(read('<div class="empty">暂无课程</div>' + actionOnly) === null);

        const table = read(`
            <table><caption>当前课程</caption><thead><tr><th>课程</th></tr></thead>
                <tbody><tr><td><a href="/course/lab">实验设计</a></td></tr></tbody>
            </table>`);
        check(table && table.length === 1 && table[0].name === "实验设计" && table[0].url === site + "/course/lab");

        check(read('<div class="course-list"><div class="empty">暂无课程</div></div>')?.length === 0);
        check(read('<section><h2>当前课程</h2><p>你还没有加入任何课程</p></section>')?.length === 0);
        check(read('<div class="course-list"></div>') === null);
        check(read('<div class="course-list"><p>暂无数据</p></div>') === null);
        check(read('<main><ul><li><a href="/learn/math">推荐内容</a></li></ul></main>') === null);
        check(read('<ul class="course-list"><li><a href="/course/a">甲课</a></li><li>乙课</li></ul>') === null);
        check(read('<div class="course-card"><a href="/learn/a">进入课程</a></div>') === null);
        check(read('<div class="course-item"><h3>课程名</h3><a href="/news/1">详情</a></div>') === null);
        check(read('<article class="course-card"><h3>课程名</h3><a href="/learn/a">甲</a><a href="/learn/b">乙</a></article>') === null);
        const plain = read('<div class="course-list"><div><h3>数据分析</h3><a href="/course/stats">数据分析课程详情</a></div></div>');
        check(plain && plain.length === 1 && plain[0].name === "数据分析" && plain[0].url === site + "/course/stats");
        check(read('<div class="course-list"><a href="/course/list">全部课程</a></div>') === null);
        check(read('<div class="course-card"><a class="title" href="/course/demo">进入学习</a></div>') === null);
        check(read('<div class="empty" hidden>暂无课程</div>') === null);
        check(read('<div class="empty">暂无课程</div>')?.length === 0);
        check(read('<ul class="course-list"><li>暂无在学课程</li></ul>')?.length === 0);
        check(read('<div class="empty"><ul><li><a href="/learn/other">其他内容</a></li></ul></div>') === null);
        return count;
    } finally {
        document.body.innerHTML = "";
    }
}
