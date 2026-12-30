function testPagination() {
    const env = { platform: "demo", url: "https://campus.example/tasks?p=1", mode: "tasks" };
    const next = "https://campus.example/tasks?p=2";
    let checks = 0;

    function check(html, expected) {
        document.body.innerHTML = html;
        if (portalNext(document, env) !== expected) throw new Error("分页识别不符");
        checks++;
    }

    try {
        check('<main><a href="/tasks/2">第二次作业</a><a href="/courses/2">2</a></main>', "");
        check('<div hidden><a rel="next" href="?p=2">下一页</a></div><p>作业列表</p>', "");
        check('<a rel="nofollow NEXT" href="?p=2">继续浏览</a>', next);
        check('<a rel="prev next" href="?p=2">继续浏览</a>', null);
        check('<a href="?start=20">下一页</a>', "https://campus.example/tasks?start=20");
        check('<a href="/tasks?p=2"><span>下一页</span> »</a>', next);
        check('<a href="?p=2" aria-label="Go to next page">›</a>', next);
        check('<a href="?p=2" title="下一页">翻页</a>', next);
        check('<a href="?p=2">Next page</a><a href="?p=2">下页</a>', next);
        check('<nav aria-label="Page navigation"><a href="?p=2">›</a></nav>', next);
        check('<ul class="pagination"><li class="next"><a href="?p=2">»</a></li></ul>', next);
        check('<div class="layui-laypage"><a class="layui-laypage-next" href="?p=2">下页</a></div>', next);
        check('<div class="el-pagination"><button class="btn-next" disabled>›</button></div>', "");
        check('<ul class="ant-pagination"><li class="ant-pagination-next ant-pagination-disabled"><button>›</button></li></ul>', "");
        check('<ul class="pagination"><li class="disabled"><a href="?p=2">Next</a></li></ul>', "");
        check('<a aria-disabled="true" rel="next" href="?p=2">下一页</a>', "");
        check('<button class="btn-next">›</button>', null);
        check('<button>下一页</button><a href="?p=2">Next</a>', null);
        check('<a rel="next">继续</a>', null);
        check('<a href="#">下一页</a>', null);
        check('<a href="#list">Next</a>', null);
        check('<a rel="next" href="?p=1">当前页</a>', null);
        check('<a href="http://campus.example/tasks?p=2">Next</a>', null);
        check('<a href="https://other.example/tasks?p=2">下一页</a>', null);
        check('<a href="/tasks/submit">下一页</a>', null);
        check('<div class="next-page"><a download href="?p=2">继续</a></div>', null);
        check('<a rel="next" href="?p=2">继续</a><a href="?p=3">下一页</a>', null);
        check('<nav class="pager"><a href="?p=2">Next</a></nav><button disabled>Next</button>', null);

        check('<ul class="pagination"><li class="active"><a href="?p=1">1</a></li><li><a href="?p=2">2</a></li></ul>', next);
        check('<nav><span aria-current="page">1</span><a href="?p=2">2</a></nav>', next);
        check('<nav aria-label="Pagination"><a href="?p=1">1</a><a aria-current="page">2</a></nav>', "");
        check('<div class="page"><span class="current">1</span><a href="?p=2">第2页</a></div>', next);
        check('<div class="page"><a href="?p=1">1</a><a href="?p=2">2</a></div>', null);
        check('<div class="pager"><b>1</b><button>▶</button></div>', null);
        check('<div class="pager"><b>1</b><span>共 3 页</span></div>', null);
        check('<div class="pager"><span>共 1 页</span><a href="?p=2">下一页</a></div>', null);
        check('<span>第1页，共3页</span>', null);
        check('<div class="pages"><strong>1</strong><a href="?p=2">2</a><span>…</span></div>', next);
        check('<div class="pager"><a href="?p=1">1</a><span class="current">2</span></div>', "");
        check('<div class="el-pagination"><ul class="el-pager"><li class="is-active">1</li><li>2</li></ul></div>', null);
        check('<div class="pagination"><a href="?p=1">1</a><a href="?p=2">2</a></div>', null);
        check('<div class="pagination"><b>1</b><a href="?p=3">3</a></div>', null);
        check('<div class="pager"><b>1</b><span>...</span></div>', null);
        check('<div class="pager"><b>1</b><a href="?p=2">2</a><button disabled>下页</button></div>', null);
        check('<div class="pager"><b>1</b><a href="?p=2">2</a><a href="?p=3">下一页</a></div>', null);
        check('<div class="pager"><b>1</b><a href="?p=2">2</a></div><div class="pager"><a href="?p=2">下一页</a></div>', next);
        check('<div class="pager"><b>1</b><span class="active">2</span></div>', null);
        check('<div class="pagination"><span>Page 2 of 2</span></div>', "");
        check('<div class="pagination"><span>第 1 页 / 共 3 页</span></div>', null);
        check('<div class="pager"><span>跳转</span></div>', null);
        check('<a rel="prev" href="?p=1">上一页</a>', null);
        check('<div>上拉加载更多</div>', null);
        check('<div>向下滚动加载更多</div>', null);
        check('<button aria-label="Load more">+</button>', null);
        check('<button>Load more</button><a href="?p=2">下一页</a>', null);
        check('<div class="infinite-scroll"><div>课程列表</div></div>', null);
        check('<div class="load-more">没有更多了</div>', "");
        return checks;
    } finally {
        document.body.innerHTML = "";
    }
}
