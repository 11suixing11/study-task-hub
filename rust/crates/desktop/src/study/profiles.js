function profile(platform) {
    const selectors = {
        root: '[data-study-question],.question-item,.questionItem,.exam-question',
        title: '[data-study-title],legend,.question-title,.questionTitle,.question-stem',
        option: '[data-study-option],input[type="radio"],input[type="checkbox"],label[for],label:has(input[type="radio"],input[type="checkbox"]),[role="radio"],[role="checkbox"]',
        submit: '[data-study-submit],.submit-paper,.submit-exam,.submit-answers',
        next: '.next-question,.nextQuestion,.next-page,.nextPage,.pagination [rel~="next"],.ant-pagination-next,.el-pagination .btn-next',
        // 章节候选由 mediaStudy 再核对文字，不能用来判断试卷是否完整。
        chapter: '[data-study-next],.next-chapter,.nextChapter,.next-lesson,.nextLesson,.next-video,.nextVideo,button:not([type="submit"]),a,[role="button"]',
        block: '[data-study-block],form#loginForm,form.login-form,.login-dialog,.login-modal,#captcha,.captcha,.geetest_panel,.yidun_panel',
        receipt: '[data-study-receipt],#submitSuccess,.submit-success,.submitSuccess,.submission-success,[data-submit-status="success"]',
    };
    const extra = {
        chaoxing: {
            root: '.TiMu,.questionLi,.singleQuesId',
            title: '.Zy_TItle,.Zy_Title,.mark_name',
            option: '.Zy_ulTop li,.Zy_ulBottom li,.mark_letter li,.stem_answer .answerBg',
            submit: '#submitWork,#submitTest,#submitExam,#submitPaper,.submitWork',
            next: '#nextQuestion,#nextPage,.nextDiv',
            chapter: '#prevNextFocusNext,#nextChapter,.nextChapterBtn',
            block: '#formLogin,.cx-login-dialog',
            receipt: '.workSubmitSuccess,.examSubmitSuccess',
        },
        pta: {
            root: '.problem-item,.problem,.pc-problem,.problem-card',
            title: '.problem-title,.problem-description,.problem-body .pc-text-raw',
            option: '.problem-option,.pc-radio,.pc-checkbox,.problem-options li',
            submit: '.problem-submit,.pc-submit,.submit-answer',
            next: '.next-problem,.pc-pagination-next',
            chapter: '.pc-next-lesson,.pc-next-chapter',
            block: '.pc-login-form,.pc-captcha',
            receipt: '.problem-submit-success,.pc-submit-success',
        },
        mooc: {
            root: '.u-questionItem,.m-question,.j-question,.m-choiceQuestion',
            title: '.j-title,.j-questionTitle,.qaDescription .j-richTxt',
            option: '.j-choiceitem,.j-choice,.j-choices .choice,.j-option',
            submit: '.j-submit,.j-submitExam,.j-submitQuiz,.j-commit',
            next: '.j-nextQuestion,.j-nextPage',
            chapter: '.j-nextUnit,.j-nextLesson,.j-nextVideo,.m-learnunitNav .j-next',
            block: '.m-loginDialog,.m-loginBox form',
            receipt: '.j-submitSuccess,.m-submitSuccess',
        },
        zhihuishu: {
            root: '.examPaper_subject,.subject-item,.subjectBox',
            title: '.subject_describe,.subject-title,.subjectTitle',
            option: '.subject_node .nodeLab,.subject-option,.el-radio,.el-checkbox',
            submit: '.examPaper_submit,.submitPaper,.submitExam',
            next: '.examPaper_next,.nextSubject',
            chapter: '.next_lesson,.next_video,.nextLessonBtn',
            block: '.zhs-login-dialog,.loginBox form',
            receipt: '.examPaper_submitSuccess,.submitPaperSuccess',
        },
    }[platform];
    for (const key of Object.keys(selectors)) {
        if (extra?.[key]) selectors[key] += ',' + extra[key];
    }
    // 原生表单只认题卡或带 legend 的题组。分开拼接以免嵌套 :has()。
    const form = `form:has(${selectors.root},fieldset > legend)`;
    selectors.submit += `,${form} :is(button,input)[type="submit"]`;
    selectors.next += `,${form} [rel~="next"]`;
    selectors.root += ',fieldset:has(> legend)';
    return selectors;
}
