function testMoocCourses() {
    const origin = "https://www.icourse163.org";
    const env = { platform: "mooc", url: origin + "/home.htm", mode: "courses" };
    let count = 0;
    function check(html, expected) {
        document.body.innerHTML = html;
        const actual = portalMoocCourses(document, env);
        if (JSON.stringify(actual) !== JSON.stringify(expected)) throw Error("慕课课程识别不符");
        count++;
    }

    try {
        check(`<div class="m-course-list">
            <div class="u-courseCard">
                <a href="/course/TEST-101"><span class="j-courseName">基础   数学</span></a>
                <span>学习中</span>
                <a href="/learn/TEST-101?tid=11#/learn/announce">进入学习</a>
                <a href="/learn/TEST-101?tid=11#/learn/forum">讨论区</a>
            </div>
            <a class="j-course-item" href="course/TEST-102">
                <h3>程序设计</h3><span>已结束</span>
            </a>
            <div class="m-course-card" hidden>不可见课程</div>
            <div class="m-recommend"><a class="u-course-card" href="/course/TEST-999">推荐课</a></div>
            <div class="j-discussion"><a href="/learn/TEST-998">讨论中的链接</a></div>
            <div class="u-pager"><a href="/home.htm?page=2">下一页</a></div>
        </div>`, [
            { name: "基础 数学", url: origin + "/learn/TEST-101?tid=11#/learn/announce" },
            { name: "程序设计", url: origin + "/course/TEST-102" }
        ]);

        check(`<main><section>
            <header><h2>我参加的课程（2）</h2></header>
            <ol>
                <li><a href="/learn/TEST-201">离散数学</a></li>
                <li><h3>光学</h3><a href="/learn/TEST-202">进入课程</a></li>
                <li><a href="/learn/TEST-201#/learn/forum">讨论区</a></li>
            </ol>
        </section>
        <section><h2>推荐课程</h2>
            <a class="m-courseCard" href="/course/TEST-203">无关课程</a>
        </section></main>`, [
            { name: "离散数学", url: origin + "/learn/TEST-201" },
            { name: "光学", url: origin + "/learn/TEST-202" }
        ]);

        check(`<main>
            <h2>我的课程</h2>
            <div class="m-courseList">
                <div><span class="name">示例学院</span><span class="u-course-name">力学</span>
                    <a href="/learn/TEST-211">进入课程</a>
                </div>
                <a class="u-course-card" href="/course/TEST-212">测绘基础</a>
            </div>
            <h2>为你推荐</h2>
            <div><a class="u-course-card" href="/course/TEST-213">其他课程</a></div>
        </main>`, [
            { name: "力学", url: origin + "/learn/TEST-211" },
            { name: "测绘基础", url: origin + "/course/TEST-212" }
        ]);

        check('<div class="m-course-list"><div class="u-courseCard"><h3>力学</h3><a href="/learn/TEST-211">开始学习</a></div></div>', null);
        check(`<article class="m-course-card">
            <a href="/learn/TEST-301">进入课程</a>
            <a href="/learn/TEST-301">声音设计</a>
            <a href="/learn/TEST-301#/learn/quiz">测验</a>
        </article>`, [{ name: "声音设计", url: origin + "/learn/TEST-301" }]);

        check(`<div class="j-courseList">
            <a class="u-course-card" href="/course/TEST-401">材料学</a>
            <div class="u-course-card"><h3>缺少入口</h3></div>
        </div>`, null);
        check('<div class="m-courseList"><a href="/learn/TEST-402"><span class="u-title">继续学习</span></a></div>', null);
        check(`<div class="m-course-list">
            <a href="/learn/TEST-405">化学</a><div><span class="j-courseName">无入口课程</span></div>
        </div>`, null);
        check(`<section><h2>我的课程</h2><article>
            <h3>音乐史</h3><a hidden href="/course/TEST-403">查看</a>
            <a href="/learn/TEST-403#/learn/exam">考试</a>
        </article></section>`, null);
        check(`<div class="u-courseCard"><h3>两个学期</h3>
            <a href="/learn/TEST-404?tid=1">春季</a>
            <a href="/learn/TEST-404?tid=2">秋季</a>
        </div>`, null);

        check('<main><a href="/learn/TEST-501">零散链接</a><p>暂无课程</p></main>', null);
        check('<aside><a class="m-course-card" href="/learn/TEST-502">推荐课</a></aside>', null);
        check('<div class="m-course-list"><p>正在加载</p></div>', null);
        check('<div class="m-course-list"><div class="u-empty">您还没有参加任何课程！</div></div>', []);
        check('<section><h2>我的课程</h2><p>暂无课程</p></section>', []);
        check('<section><h2>我参加的课程</h2><div>暂无正在学习的课程</div></section>', []);
        return count;
    } finally {
        document.body.innerHTML = "";
    }
}
