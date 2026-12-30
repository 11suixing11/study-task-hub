function testProfiles() {
    const samples = [
        ['chaoxing', 'TiMu', 'Zy_TItle', 'Zy_ulTop', 'clearfix', 'submitWork', 'nextDiv', 'nextChapterBtn', 'cx-login-dialog', 'workSubmitSuccess'],
        ['pta', 'problem-item', 'problem-title', 'choices', 'pc-radio', 'problem-submit', 'next-problem', 'pc-next-lesson', 'pc-captcha', 'problem-submit-success'],
        ['mooc', 'u-questionItem', 'j-title', 'j-choices', 'j-choiceitem', 'j-submit', 'j-nextPage', 'j-nextUnit', 'm-loginDialog', 'j-submitSuccess'],
        ['zhihuishu', 'examPaper_subject', 'subject_describe', 'subject_node', 'nodeLab', 'examPaper_submit', 'examPaper_next', 'next_lesson', 'zhs-login-dialog', 'examPaper_submitSuccess'],
    ];
    let passed = 0;
    for (const [platform, root, title, list, option, submit, next, chapter, block, receipt] of samples) {
        const p = profile(platform);
        const host = document.createElement('div');
        const check = (key, ok) => {
            if (!ok) throw new Error(`profile ${platform}.${key}`);
        };
        document.body.appendChild(host);
        try {
            host.innerHTML = `
                <nav class="login"><span class="user-info">已登录</span></nav>
                <form><fieldset><input type="search"><button type="submit">搜索</button></fieldset></form>
                <div class="success result">已保存</div>
                <section class="${root}">
                    <h3 class="${title}">请选择甲</h3>
                    <ul class="${list}">
                        <li class="${option}"><label><input type="radio" name="sample">甲</label></li>
                        <li class="${option}"><label><input type="radio" name="sample">乙</label></li>
                    </ul>
                </section>
                <button type="button" class="${submit}">提交答卷</button>
                <video></video>
                <aside>
                    <button data-study-next>下一章</button>
                    <span data-study-next>下一章</span>
                    <span class="${chapter}">下一节</span>
                    <button type="button">下一节</button>
                    <a rel="next">下一章</a>
                    <span role="button">下一节</span>
                </aside>
                <button type="button" class="${next}">下一题</button>`;
            const card = host.querySelector('section');
            check('root', card.matches(p.root) && host.querySelectorAll(p.root).length === 1);
            check('title', card.querySelector(p.title) === card.querySelector('h3'));
            const options = card.querySelectorAll('li');
            check('option', options.length === 2 && [...options].every(item =>
                item.matches(p.option) && item.querySelector('input').matches(p.option)));
            check('submit', host.querySelectorAll(p.submit).length === 1 &&
                host.querySelector(p.submit) === host.querySelector('.' + submit));
            const pager = host.querySelector('.' + next);
            check('next', host.querySelector(p.next) === pager);
            pager.remove();
            check('next', !host.querySelector(p.next));
            check('chapter', [...host.querySelector('aside').children].every(el => el.matches(p.chapter)));
            check('chapter', !host.querySelector('button[type="submit"]').matches(p.chapter));
            check('block', !host.querySelector(p.block));
            check('receipt', !host.querySelector(p.receipt));
            host.innerHTML = `<div class="${block}">需要验证</div><div class="${receipt}">提交成功</div>`;
            check('block', host.querySelector(p.block) === host.firstElementChild);
            check('receipt', host.querySelector(p.receipt) === host.lastElementChild);
            passed++;
        } finally {
            host.remove();
        }
    }
    return passed;
}
