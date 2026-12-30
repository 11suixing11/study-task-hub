function portalGuard(doc, env) {
    try {
        const url = new URL(env.url);
        if (!doc || url.protocol !== 'https:') return 'unknown';
        // 只匹配实际路由，忽略查询参数里的返回地址。
        const route = /^#!?\//.test(url.hash) ? url.hash.replace(/^#!?/, '').split('?')[0] : url.pathname;
        const path = route.replace(/\/$/, '').replace(/\.(?:html?|jsp|aspx?|do|action)$/i, '');
        const navigation = 'nav,header,footer,[role="navigation"],[role="menu"],[role="toolbar"],'
            + '.nav,.navbar,.topbar,.toolbar,.menu';

        function shown(selector, exclude) {
            for (const el of doc.querySelectorAll(selector)) {
                if ((!exclude || !el.closest(exclude)) && portalVisible(el)) return true;
            }
            return false;
        }

        // 验证或访问限制优先于登录，登录优先于仍在显示的加载层。
        if (/^\/(?:(?:auth|security|error)\/)?(?:captcha|challenge|forbidden|access-denied|403)$/i.test(path)
            || shown('#captcha,.captcha,.captcha-box,.captcha-container,.geetest_panel,.yidun_panel,'
                + '.nc-container,.g-recaptcha,.h-captcha,.cf-turnstile,#challenge-form,.verify-box')) return 'blocked';
        let login = /\/(?:login|log-in|sign-?in|loginpage)(?:\/index)?$/i.test(path)
            || shown('input[type="password"],form#login,form.login,#loginForm,#login-form,.login-form,.loginForm,'
                + '.login-panel,.login-box,.loginBox,.login-container,.login-required,.login-modal,.login-page', navigation);
        let pending = shown('[aria-busy="true"],#loading,.loading,.page-loading,.loading-mask,'
            + '.el-loading-mask,.ant-spin-spinning,.van-loading,.spinner,.loading-spinner,.skeleton', 'img');

        // 仅从提示区域或独立短句取文字，避免拼接导航、课程名和任务正文。
        const notices = '[role="alert"],[role="alertdialog"],[role="dialog"],[role="status"],dialog[open],'
            + '.alert,.notice,.message,.tip,.tips,.login-tip,.error,.error-message,.error-page,.empty,.empty-state,.modal-body,'
            + '.el-message,.el-message-box,.ant-message,.ant-modal-body,.layui-layer-content';
        const incidental = navigation + ',a,button,[role="link"],[role="button"],.course-name,'
            + '.course-title,.courseName,.courseTitle,.task-title,.taskTitle,.homework-title,.title';
        const entries = 'li,tr,article,.course,.course-card,.course-item,.task,.task-item,.homework-item';
        const lines = 'body,main,body > div,body > span,main > div,div:only-child,span:only-child,h1,h2,p';
        for (const el of doc.querySelectorAll(notices + ',' + lines)) {
            if (el.closest(incidental)) continue;
            if (!el.matches(notices) && (el.childElementCount || el.closest(entries))) continue;
            if (!portalVisible(el)) continue;
            const text = portalText(el).replace(/\s+/g, '').replace(/登陆/g, '登录').replace(/[。.!！…:：]+$/, '');
            if (!text) continue;
            const challenge = /^(?:验证码|人机验证|滑块验证|安全验证|身份验证|verificationrequired|captcha)$/i.test(text)
                || /(?:拖动|滑动)滑块|完成验证后|请(?:先)?完成身份认证/.test(text)
                || /(?:请您?先?|需要|必须)(?:完成|进行|通过|输入)?(?:下方|以下)?(?:安全|身份|人机|滑块|滑动|图形|图片|短信|拼图)?验证/.test(text);
            if (challenge) return 'blocked';

            const denied = /^(?:403|(?:403[-:：]?)?forbidden|accessdenied|unauthorized|访问异常|访问限制)$/i.test(text)
                || /拒绝访问|禁止访问|访问受限|访问(?:已?被)?(?:拒绝|禁止)|被(?:限制|阻止|拦截)/.test(text)
                || /(?:访问|操作|请求)(?:过于?)?频繁|检测到异常访问|无权(?:访问|查看)|权限不足|未(?:获得?)?授权/.test(text)
                || /(?:没有|无|未获得)(?:访问|查看|操作)?权限|没有(?:访问|查看).{1,16}的权限/.test(text);
            if (denied) return 'blocked';

            if (/请您?(?:先|重新)?登录|未登录|需要登录|登录后(?:才能?|方可|可|再)?(?:查看|访问|继续|见)/.test(text)
                || /(?:登录(?:状态|信息|凭证)?|会话)已?(?:失效|过期|超时)/.test(text)
                || /^(?:扫码登录|账号登录|统一身份认证|please(?:login|signin)|loginrequired|sessionexpired)$/i.test(text)
                || (/^(?:登录|login|signin)$/i.test(text) && el.matches(notices + ',body,main,h1,h2'))) {
                login = true;
            }

            const progress = text.replace(/[，,。.…]*请稍[候后等](?:片刻)?$/, '');
            if (/^(?:课程|作业|任务|列表|数据|页面)?(?:正在)?加载中?$/.test(progress)
                || /^正在加载(?:课程|作业|任务|页面|数据)(?:列表)?$/.test(progress)
                || /^(?:请稍[候等]|loading(?:pleasewait)?|pleasewait)$/i.test(text)) pending = true;
        }
        if (login) return 'login';
        if (pending || doc.readyState === 'loading') return 'pending';
        return doc.body && portalVisible(doc.body) ? 'ok' : 'unknown';
    } catch {
        return 'unknown';
    }
}
