// 空白页离线夹具。独立写出页面类名，确保平台选择器回退时测试会失败。
function testPlatforms() {
    const platforms = {
        chaoxing: {
            root: 'TiMu', title: 'Zy_TItle', list: 'Zy_ulTop', submit: 'submitWork',
            next: 'nextDiv', login: 'cx-login-dialog', receipt: 'workSubmitSuccess',
        },
        pta: {
            root: 'problem-item', title: 'problem-title', list: 'problem-options', submit: 'pc-submit',
            next: 'next-problem', login: 'pc-login-form', receipt: 'pc-submit-success',
        },
        mooc: {
            root: 'u-questionItem', title: 'j-title', list: 'j-choices', item: 'choice', submit: 'j-submitQuiz',
            next: 'j-nextQuestion', login: 'm-loginDialog', receipt: 'j-submitSuccess',
        },
        zhihuishu: {
            root: 'examPaper_subject', title: 'subject_describe', list: 'subject_node', item: 'nodeLab',
            submit: 'examPaper_submit', next: 'nextSubject', login: 'zhs-login-dialog', receipt: 'examPaper_submitSuccess',
        },
    };
    const paper = [
        { stem: '选出偶数', kind: 'single', options: ['三', '六'] },
        { stem: '选出季节', kind: 'multi', options: ['春季', '周末', '秋季'] },
        { stem: '填写一周的天数', kind: 'text', options: [] },
    ];
    // 模拟本地题库给出的逐题匹配结果，按完整选项文字填入。
    const plan = new Map([['选出季节', ['秋季', '春季']], ['填写一周的天数', ['七']], ['选出偶数', ['六']]]);
    const page = document.createElement('main');
    let passed = 0, clicks = 0;
    page.addEventListener('click', event => {
        if (event.target.closest('button')) clicks++;
    }, true);
    document.body.append(page);
    try {
        for (const [id, css] of Object.entries(platforms)) {
            const p = profile(id);
            const html = '<p>共 3 题</p>' + paper.map(({ stem, kind, options }, i) => {
                const type = kind === 'single' ? 'radio' : 'checkbox';
                const fields = kind === 'text' ? '<textarea></textarea>' :
                    `<ul class="${css.list}">` + options.map(value =>
                        `<li class="${css.item || ''}"><label><input type="${type}" name="q${i}">${value}</label></li>`
                    ).join('') + '</ul>';
                return `<section class="${css.root}"><h3 class="${css.title}">第${i + 1}题 ${stem}</h3>${fields}</section>`;
            }).join('') + `<button type="button" class="${css.submit}">提交作业</button>`;
            const add = markup => page.insertAdjacentHTML('beforeend', markup);

            for (const [scenario, status, beforeSubmit] of [
                ['完整匹配', 'sent'], ['未命中', 'incomplete'], ['选项不符', 'incomplete'],
                ['已有手工答案', 'incomplete'],
                ['题干变化', 'changed', () => { page.querySelector('h3').textContent = '改动后的题干'; }],
                ['选项变化', 'changed', () => { page.querySelector('label').lastChild.textContent = '五'; }],
                ['提交按钮重名', 'ambiguous', () => page.append(page.querySelector('button').cloneNode(true))],
                ['出现分页', 'incomplete', () => add(`<button type="button" class="${css.next}">继续作答</button>`)],
                ['需登录', 'blocked', () => add(`<div class="${css.login}">登录以查看课程</div>`)],
                ['需验证', 'blocked', () => add('<div class="geetest_panel">安全验证</div>')],
            ]) {
                const check = (ok, step) => {
                    if (!ok) throw new Error(`${id}/${scenario}/${step}`);
                };
                page.innerHTML = html;
                clicks = 0;
                const docs = documentsForStudy();
                const scan = runStudy(docs, p, { op: 'scan' });
                const expected = scan.questions;
                check(scan.status === 'scanned' && scan.complete === true && expected?.length === paper.length, '读题');
                check(expected.every((q, i) => q.stem === paper[i].stem && q.kind === paper[i].kind &&
                    JSON.stringify(q.options) === JSON.stringify(paper[i].options)), '题干题型选项');
                check([...page.querySelectorAll('li')].every(el => el.matches(p.option)), '平台选项类名');
                const answers = expected.map(q => plan.get(q.stem) ?? null);
                const run = (op, want) => {
                    const result = runStudy(docs, p, { op, expected, answers });
                    check(result.status === want, `${op} 应返回 ${want}`);
                    return result;
                };
                const [odd, even, spring, weekend, autumn] = page.querySelectorAll('input');
                const text = page.querySelector('textarea');
                const manual = scenario === '已有手工答案';
                const missing = scenario === '未命中' || scenario === '选项不符';
                if (manual) {
                    odd.click();
                    weekend.click();
                    text.value = '手写';
                }
                if (missing) answers[1] = scenario === '未命中' ? null : ['春季', '不存在'];
                check(run('fill', 'filled').count === (manual ? 0 : missing ? 2 : 3), '填入计数');
                const checkAnswers = () => {
                    check(odd.checked === manual && even.checked === !manual, '单选状态');
                    check(spring.checked === (!manual && !missing) && weekend.checked === manual &&
                        autumn.checked === spring.checked, '多选状态');
                    check(text.value === (manual ? '手写' : '七'), '文本状态');
                };
                checkAnswers();
                check(clicks === 0, '填入阶段零提交');

                beforeSubmit?.();
                const result = run('submit', status);
                if (status === 'sent') {
                    check(result.count === paper.length && clicks === 1, '单次提交');
                    run('receipt', 'pending');
                    add(`<div class="${css.receipt}">草稿已保存</div>`);
                    run('receipt', 'pending');
                    page.lastElementChild.textContent = '作业提交成功';
                    run('receipt', 'confirmed');
                    run('submit', 'blocked');
                    check(clicks === 1, '回执后禁止重复提交');
                } else {
                    check(clicks === 0, '禁止误提交');
                    checkAnswers();
                }
                passed++;
            }
        }
        return passed;
    } finally {
        page.remove();
    }
}
