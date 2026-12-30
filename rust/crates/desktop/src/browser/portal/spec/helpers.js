function testHelpers() {
    const body = document.body;
    const env = { platform: "sample", mode: "courses", url: "https://portal.example/courses/list?term=1" };
    let count = 0;
    function check(ok) {
        if (!ok) throw new Error("门户辅助函数断言失败");
        count++;
    }
    function byId(id) {
        return document.getElementById(id);
    }
    try {
        body.innerHTML = `
            <div hidden style="display:block"><span class="concealed">甲</span></div>
            <div aria-hidden="TRUE"><span class="concealed" aria-hidden="false">乙</span></div>
            <div style="display:none"><span class="concealed">丙</span></div>
            <div style="visibility:hidden"><span class="concealed">丁</span></div>
            <div style="opacity:0"><span class="concealed">戊</span></div>
            <div style="height:0;overflow:hidden"><span class="concealed">己</span></div>
            <div class="concealed" style="height:0;width:0"></div>
            <div style="height:25px;overflow:auto"><div style="height:3000px"></div>
                <div id="later">第二页课程</div>
            </div>`;
        const concealed = body.querySelectorAll(".concealed");
        check(concealed.length === 7);
        for (const el of concealed) check(!portalVisible(el));
        check(portalVisible(byId("later")));
        check(portalText(byId("later")) === "第二页课程");
        check(!portalVisible(null) && !portalVisible(document.createElement("div")));

        body.innerHTML = `
            <div id="info"> 课程<span>名</span>  &nbsp; 甲<br>第一单元<div>第二单元</div>
                <span aria-hidden="true">附注</span><span style="opacity:0">副本</span>
                <input value="示例"><textarea>示例</textarea><select><option>示例</option></select>
                <div contenteditable="true"><b id="edit">示例</b></div>
                <script type="application/json">{}</script><template>示例</template>
            </div>
            <div id="row">
                <div hidden><span class="state">旧状态</span></div>
                <span class="state"> 待<span>完成</span> </span>
                <span class="state">已完成</span>
            </div>`;
        check(portalText(byId("info")) === "课程名 甲 第一单元 第二单元");
        check(portalText(byId("edit")) === "");
        check(portalField(byId("row"), ".state") === "待完成");
        check(portalField(byId("row"), ".deadline") === "");

        body.innerHTML = `
            <div id="card">
                <a id="first" href=" ./42 ">课程甲</a>
                <a href="https://portal.example/courses/42">详情</a>
                <a id="hidden" aria-hidden="true" href="./43">副本</a>
            </div>
            <div id="many"><a href="./42">课程甲</a><a href="./43">课程乙</a></div>
            <a id="next" href="?page=2">下一页</a>
            <a id="wrapper" style="display:contents" href="./43"><div>课程乙</div></a>
            <a id="covered" style="display:contents" href="./44"><span aria-hidden="true">副本</span></a>
            <a id="offset" href="?start=20&amp;startTime=10">下页</a>
            <a id="filter" href="./list?state=未提交">未提交</a>
            <a id="download" href="./42" download>资料</a>
            <a id="disabled" href="./42" aria-disabled="true">课程甲</a>
            <a id="scripted" href="./42" onclick="return false">课程甲</a>
            <a id="action" href="./42">确认<span>提交</span></a>
            <a id="empty">课程丙</a>`;
        check(portalHref(byId("first"), env) === "https://portal.example/courses/42");
        check(portalHref(byId("card"), env) === "https://portal.example/courses/42");
        check(portalHref(byId("next"), env) === "https://portal.example/courses/list?page=2");
        check(portalHref(byId("wrapper"), env) === "https://portal.example/courses/43");
        check(portalHref(byId("offset"), env) === "https://portal.example/courses/list?start=20&startTime=10");
        check(portalHref(byId("filter"), env) === new URL("./list?state=未提交", env.url).href);
        for (const id of ["hidden", "many", "covered", "download", "disabled", "scripted", "action", "empty"]) {
            check(portalHref(byId(id), env) === "");
        }
        for (const href of [
            "", "  ", "?", "#", "#top", "javascript:void(0)", "data:text/plain,example",
            "http://portal.example/courses/42", "https://placeholder@portal.example/courses/42",
            "https://@portal.example/task", "///portal.example/task", "/task?access_token=placeholder",
            "https://[", "/logout", "/exam/start", "./submitWork", "?action=delete",
            "/task/%73ubmit", "/#/quiz/handIn", "/task/%", "/task?operation=%2573ubmit",
            "/work/submitwork", "/course/quit", "/quiz/beginExam",
        ]) {
            body.innerHTML = `<a id="link" href="${href}">详情</a>`;
            check(portalHref(byId("link"), env) === "");
        }
        return count;
    } finally {
        body.innerHTML = "";
    }
}
