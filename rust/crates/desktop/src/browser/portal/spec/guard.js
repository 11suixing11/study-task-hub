function testGuard() {
    let count = 0;
    function check(html, expected, path = '/courses') {
        document.body.innerHTML = html;
        const env = { platform: 'mooc', url: 'https://portal.example.invalid' + path, mode: 'courses' };
        if (portalGuard(document, env) !== expected) throw new Error('页面状态识别有误');
        count++;
    }

    try {
        const courses = '<main><h1>我的课程</h1><ul><li><a href="/course/42">安全验证</a></li></ul></main>';
        check('<nav><a href="/login">登录</a><button>退出登录</button></nav>' + courses, 'ok');
        check('<header><div class="login-box">登录</div></header>' + courses, 'ok', '/courses?back=/login');
        check('<div class="toolbar"><span>登录</span></div><div class="courseName">访问受限</div>' + courses, 'ok');
        check('<article class="course-card"><h2>登录已过期</h2><p>请完成验证</p></article>'
            + '<div class="task-title">加载中</div>', 'ok');
        check('<h1>登录与安全验证原理</h1><div role="progressbar">学习进度</div>', 'ok');
        check('<p>登录与访问限制基础</p>' + courses, 'ok');
        check('<form hidden class="login-form"><input type="password"></form>'
            + '<div style="display:none"><p>请重新登录</p><div class="captcha">验证</div></div>'
            + '<div class="loading" aria-hidden="true">加载中</div>' + courses, 'ok');
        check('<div role="alert">公告<span hidden>请重新登录</span></div>' + courses, 'ok');

        check('<form><input type="password"></form>', 'login');
        check('<form id="login"><button>登录</button></form>', 'login');
        check('<main><section><div class="tips">当前登录已过期</div><div>返回首页</div></section></main>', 'login');
        check('<div class="login-panel">请扫码</div>', 'login');
        check('<p>本次会话已过期。</p>', 'login');
        check('<main>您尚未登录，请先登录后查看课程</main>', 'login');
        check(courses + '<div role="dialog">登录状态已<span>失效</span></div>', 'login');
        check('<div class="loading">正在加载</div><p>请重新登陆</p>', 'login');
        check('<main>统一认证</main>', 'login', '/cas/login?back=/courses');
        check('<main>统一认证</main>', 'login', '/app/#/sign-in');

        check('<div role="alert">请先完成人机验证</div>' + courses, 'blocked');
        check('<div role="dialog">请先完成身份认证</div>', 'blocked');
        check('<div class="notice">请向右拖动滑块完成验证</div>', 'blocked');
        check('<main>访问已被阻止</main>', 'blocked');
        check('<p>您没有权限访问此课程</p>', 'blocked');
        check('<div class="error">您没有访问该课程的权限</div>', 'blocked');
        check('<div>未授权</div>', 'blocked');
        check('<h1>403 Forbidden</h1>', 'blocked');
        check('<p>请求过于频繁，请稍后重试</p>', 'blocked');
        check('<form class="login-form"><div class="captcha">请校验</div></form>', 'blocked', '/login');
        check('<p>请先登录</p><div role="alert">访问受限</div><div class="spinner">等待</div>', 'blocked');

        check('<main aria-busy="true">暂无课程</main>', 'pending');
        check(courses + '<div class="el-loading-mask">请等待</div>', 'pending');
        check('<div role="status">正在加载课程列表，请稍候…</div>', 'pending');
        check('<main>正在加载作业列表，请稍等...</main>', 'pending');
        check('<p>Loading...</p>', 'pending');
        if (portalGuard(null, { url: 'https://portal.example.invalid/' }) !== 'unknown') {
            throw new Error('异常文档识别有误');
        }
        return count + 1;
    } finally {
        document.body.innerHTML = '';
    }
}
