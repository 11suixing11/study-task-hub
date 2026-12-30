function testScan() {
    const demo = profile("demo");
    const custom = { ...demo, root: ".card", title: ".prompt", option: ".item",
        block: ".gate", receipt: ".receipt", next: ".more", chapter: ".chapter", submit: ".send" };
    const frame = document.createElement("iframe");
    frame.style.cssText = "width:800px;height:480px;border:0";
    document.body.append(frame);
    let passed = 0;
    function check(value) {
        if (!value) throw new Error("扫描测试未通过 #" + (passed + 1));
        passed++;
    }
    try {
        const doc = frame.contentDocument;
        const run = (html, p = demo) => {
            doc.body.innerHTML = html;
            const result = scanStudy([doc], p);
            check(result.rows.length === result.questions.length);
            return result;
        };
        const field = (title, body) => "<fieldset><legend>" + title + "</legend>" + body + "</fieldset>";
        const form = body => '<form>' + body + '<button type="submit">提交</button></form>';
        const choices = '<label><input type="radio" name="q">A. -3.5</label>' +
            '<input id="b" type="radio" name="q"><label for="b">B、+3.5</label>';
        const single = field("1. x² − 1 ≤ 2 × π", choices);
        const multi = field("2、选择符号", '<label><input type="checkbox">（A）≥</label><label><input type="checkbox">B. ≠</label>');
        const text = field("3. 写出结果", '<input type="text">');
        const page = form(single + multi + text + field("4. 说明理由", "<textarea></textarea>"));
        let r = run('共 <b>4</b> 道题<input type="search">' + page + '<div hidden>' + single + '</div>');
        check(r.complete && r.questions.length === 4);
        check(JSON.stringify(r.questions[0]) === JSON.stringify({ stem: "x² − 1 ≤ 2 × π", kind: "single", options: ["-3.5", "+3.5"] }));
        check(r.questions[1].kind === "multi" && r.questions[1].options.join("") === "≥≠");
        check(r.questions.slice(2).every(q => q.kind === "text" && !q.options.length));
        check(r.rows[0].controls[1] === doc.getElementById("b") && r.rows[2].controls[0].type === "text");
        check(r.rows[3].controls.length === 1 && r.rows[3].controls[0].localName === "textarea");

        const media = '<section><video controls></video><button data-study-next class="chapter">下一章</button>' +
            '<div class="media-controls"><input type="range"><select><option>倍速</option></select></div></section>';
        r = run(media + page);
        check(r.complete && r.questions.length === 4 && r.rows.every(row => row.root.localName === "fieldset"));
        const mixed = media.replace("data-study-next", 'data-study-next rel="next"') + page;
        check(run(mixed, custom).complete);
        check(!run(mixed + '<button class="more">继续</button>', custom).complete);
        check(!run(media + page + '<button class="next-question">继续</button>').complete);
        check(!run(media + page + '<button data-next>下一题</button>').complete);
        check(!run(media).complete);

        const card = '<article class="card"><h3 class="prompt"><span class="prompt">判断正误</span></h3>' +
            '<div class="item" role="radio"><span>正确</span></div><div class="item" role="radio">错误</div></article>';
        r = run('<section class="card">' + card + '</section><button class="send">提交</button>', custom);
        check(r.complete && r.questions.length === 1 && r.questions[0].kind === "single");
        check(r.questions[0].stem === "判断正误" && r.questions[0].options.join("") === "正确错误");
        check(r.rows[0].controls[0].getAttribute("role") === "radio");
        r = run(form(field("判断", '<label for="yes">A 正确</label><label for="no">B 错误</label>' +
            '<input id="no" type="radio" name="judge"><input id="yes" type="radio" name="judge">')));
        check(r.complete && r.questions[0].options.join("") === "正确错误" && r.rows[0].controls[0].id === "yes");
        r = run(form(field("表达式", '<label><input type="checkbox">A + B</label><label><input type="checkbox">B − A</label>')));
        check(r.complete && r.questions[0].options.join("/") === "A + B/B − A");
        r = run(form(card.replaceAll("radio", "checkbox")), custom);
        check(r.complete && r.questions[0].kind === "multi");
        const styled = '<label class="item"><input type="checkbox" style="opacity:0">A. 3.14</label>' +
            '<label class="item" role="checkbox"><input type="checkbox" hidden>B. −π</label>';
        r = run(form('<div class="card">' + field("常数", styled) + '</div>'), custom);
        check(r.complete && r.questions[0].options.join("/") === "3.14/−π");
        check(r.rows[0].controls.every(el => el.localName === "label" && usable(el)));
        r = run(form(field("常数", styled.replace("hidden", "hidden disabled"))), custom);
        check(!r.complete && !usable(doc.querySelectorAll("label")[1]));

        for (const extra of ["共 2 题", "题目总数：3", "共计 2 道试题", "第1页 共2页", "共2页", "下一题",
            "身份核验", "试题加载中", '<div data-question-id="2">未知</div>', '<div class="prompt">未覆盖</div>',
            field("身份", '<input name="realname">'),
            '<button class="more">继续</button>', '<div class="gate">提示</div>',
            '<input type="password">', "请重新登录", "请输入验证码", "确认验证",
            '<div role="dialog">确定交卷</div>', '<input type="radio">', "<textarea></textarea>",
            '<article class="card">待加载</article>', field("未知题", "<select><option>甲</option></select>"),
            field("另一题", "<input><input>"), field("另一题", "<input readonly>"), field("学号", "<input>"),
            field("另一题", "<canvas></canvas><input>"), field("1. x² − 1 ≤ 2 × π", "<input>")]) {
            check(!run(form(single + extra), custom).complete);
        }
        for (const invalid of [choices.replace("+3.5", "-3.5"), choices.replace("name", "disabled name"),
            choices.replace('name="q"', 'name="z"'), choices.replace("radio", "checkbox"),
            choices + '<label>缺少控件</label>', choices + '<input type="text">']) {
            check(!run(form(field("异常", invalid))).complete);
        }
        check(!run(form(field("长".repeat(2049), "<input>"))).complete);
        check(!run(form(Array.from({ length: 201 }, (_, i) => field("题" + i, "<input>")).join(""))).complete);
        check(!run(form(single) + form(text)).complete);
        check(!run("").complete);
        check(!run(form(single), { ...custom, root: "[" }).complete);
        r = run('<div hidden>验证码<input type="password"></div>' + form(single));
        check(r.complete && !blocked([doc], demo));
        doc.body.innerHTML = '<div class="receipt">提交成功！</div>';
        check(hasReceipt([doc], custom));
        doc.body.innerHTML = '<output data-study-receipt>提交成功 · 得分 3/3</output>';
        check(hasReceipt([doc], demo));
        doc.body.innerHTML = '<div role="dialog"><p class="receipt">您的答卷提交成功！</p><button>确定</button></div>';
        check(hasReceipt([doc], custom));
        for (const html of ['<button class="receipt">已提交</button>', '<div class="receipt">尚未提交成功</div>',
            '<div class="receipt">提交成功后可查看</div>', '<div class="receipt" hidden>提交成功</div>',
            '<div class="receipt">提交成功</div><div class="gate">验证</div>']) {
            doc.body.innerHTML = html;
            check(!hasReceipt([doc], custom));
        }
        doc.body.innerHTML = '<button style="position:absolute;top:2000px">甲</button>' +
            '<div style="opacity:0"><button>乙</button></div><button aria-disabled="true">丙</button>';
        const buttons = doc.querySelectorAll("button");
        check(usable(buttons[0]) && !visible(buttons[1]) && visible(buttons[2]) && !usable(buttons[2]));
        doc.body.innerHTML = '<iframe></iframe><iframe hidden></iframe>';
        const children = doc.querySelectorAll("iframe");
        children[0].contentDocument.body.innerHTML = form(single);
        const docs = documentsForStudy();
        check(docs.includes(doc) && docs.includes(children[0].contentDocument) && !docs.includes(children[1].contentDocument));
        check(scanStudy([doc, children[0].contentDocument], demo).complete);
        check(!scanStudy([doc], demo).complete);
        return passed;
    } finally {
        frame.remove();
    }
}
