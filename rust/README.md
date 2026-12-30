# 学习任务中心 · Rust 开发预览

当前版本为 [Rust 0.8.0](../docs/releases/rust-0.8.0/README.md)，Windows、Linux、Android 共享 egui 界面、任务存储、同步和学习助手。Android 仅保留 NativeActivity、WebView、Keystore 和通知所需的 Java 系统桥接。三端独立包、系统要求和验证边界见发行说明；旧版程序和数据保留。

## 0.8.0 三端构建

Windows 使用下面的 scripts/rust.ps1 命令。Linux 安装 GTK3 / WebKitGTK 4.1 开发依赖后，在 rust 目录运行 cargo build --release --locked -p study-task-desktop -p study-webview-linux -p study-task-migration-cli；study-webview-linux 必须与主程序放在同一目录。Android 配置 API35 SDK、NDK r28c、JDK17 和两个 Rust Android 目标后运行 python scripts/build-rust-android.py --release，生成包含 arm64-v8a 和 x86_64 的本地测试签名 APK。

三端发布使用 scripts/package-rust-release.py，显式指定 --windows-build、--linux-build、--android-apk、--notices 和全新的 --output 目录。脚本生成逐文件清单并回读三个归档。迁移 CLI 的只读源库、独立目标与恢复说明见 [MIGRATION.md](../docs/releases/rust-0.8.0/MIGRATION.md)，不自动迁移正式任务库。

Windows 安装 EXE 使用 `pwsh -File scripts/build-rust-installer.ps1` 从已校验的 Windows 发布目录生成，包含 WebView2 安装引导程序。Inno Setup、签名校验和隔离安装参数见[安装包构建说明](../docs/releases/rust-0.8.0/WINDOWS-INSTALLER.md#开发者构建)。

Linux 完整回归在图形测试会话中运行 dbus-run-session -- xvfb-run -a python3 scripts/test-rust-linux.py。该脚本逐进程运行桌面夹具，并显式执行需要 WebKit 和私有 D-Bus 的忽略用例。安全存储的 Local 在生产中始终只绑定一个数据库；同一 libtest 进程连续打开多个不同临时库会按约定拒绝，不能用放宽该限制使测试通过。

## 0.7.0 题库优先与 AI 补题

在普通模式选择任务，打开「学习助手」→「AI 补题」→「配置模型」。选择协议，填写接口地址、模型名称和密钥。点「测试连接」只会发送一道固定样题，可能产生费用。「加密保存配置」会将设置和密钥保存在本机，授权不会保存。

勾选「允许本次自动作答时发送缺题并填写 AI 答案」，在官网题目页点「自动作答」，也可在打开官网前勾选「打开即作答」。助手先用本机题库和算式匹配，再把确实缺少的题目发到指定接口。预览里标有 `[AI]` 的答案仅本次使用。请在官网核对，答案可能有误。点击「读题与匹配」、首页直接「一键作答」、离线试用和后台同步都不会调用模型。

支持 OpenAI 兼容聊天、Responses、Anthropic、Gemini、Ollama 聊天和生成、DashScope、Azure OpenAI、Cohere 和 LM Studio。详见[协议、地址填写与数据范围](../docs/releases/rust-0.7.0-preview/README.md#模型接口)。

## 一键作答与手动补题

- 在[任务详情](../artifacts/rust-preview-0.7.0/preview.png)点「一键作答」，助手在可见窗口打开所选任务，核对两次页面后填写匹配的题目。登录或验证需本人操作。若官网打开的是课程目录，请进入作业页再点「自动作答」。
- 在[学习助手](../docs/releases/rust-0.7.0-preview/study.png)的「补充缺题」里直接选答案或输入文字，然后点「补入草稿并作答」。多空题使用明确编号，题库示例为 `按顺序填写星期一和星期二的简称 => [填空] 周一 | 周二`。确认草稿后点「保存到本机」可供下次匹配。每次提交仍单独确认。
- 解压后运行「演示模式.cmd」，选中待办点「一键试答」。用内置题库体验单选、多选、单空和双空，核对后可在示例页体验提交。[查看示例回执](../docs/releases/rust-0.7.0-preview/lesson-finished.png)。
- 「平台管理」提供学习通、雨课堂、长江雨课堂、中国大学 MOOC、学堂在线、智慧树和 U 校园的选课同步。PTA 保留独立入口。任务采集和页面作答分开运行，自动同步不触发学习助手。各平台的真实页面兼容性仍待验证，详见[本版说明](../docs/releases/rust-0.7.0-preview/README.md)。

## 0.6.0 学习助手

- 选择清单中的任务，在右侧打开[学习助手](../docs/releases/rust-0.6.0-preview/study.png)。点击「离线试用」，等窗口就绪后读题、核对、填写并确认本次提交。内置课程含三道题与两章短片，可练习暂停和 0.5 至 2 倍速连播。[查看离线实测结果](../docs/releases/rust-0.6.0-preview/lesson-finished.png)。
- 普通模式可保存本机题库，格式为 `题干 => 答案`，多选用竖线分隔。学习窗口按平台独立保留登录。后台同步只读元数据。匹配不完整时禁用提交。发出提交后需核对回执，本机学习记录不会自动将任务标为完成。
- 学习通、PTA、中国大学 MOOC、智慧树已在模拟页面上验证。真实平台登录、读题、回执及课程进度仍待核实。详见[使用说明与验收范围](../docs/releases/rust-0.6.0-preview/README.md)。

## 0.5.1 桌面更新

- 在「同步收件箱」点 [同步诊断](../docs/releases/rust-0.5.1-preview/diagnostics.png)，可查看覆盖情况和上次运行的统计。点「复制诊断」只会复制打开时的预览文字。诊断只显示固定分类和计数等有限字段，不含账号、课程名、标题、任务链接或原始报错，也不会自动发送。
- 普通模式在 [安静时段](../docs/releases/rust-0.5.1-preview/privacy.png) 勾选「隐藏任务标题」后保存，即可在 Windows 单条通知中只显示提醒类别和通用提示。多条合并时只显示数量。即使不启用安静时段，也可单独隐藏标题。两个选项一起保存，写入失败保留原设置。
- 增加 WebView2 回环测试，使用合成账号与临时数据库核对选课、导入、登录失效时保留任务、重启和新链接的 DPAPI 保护及还原。真实官网验证范围见 [发布说明](../docs/releases/rust-0.5.1-preview/README.md)。

## 清单功能与同步规则

- **同步和编辑**。PTA 不再沿用失去依据的旧截止发送临期提醒。开始时间推迟时保留旧依据，避免起止倒置阻塞保存。未手动锁定的已完成状态在官网返回未知时转为待核对。同步期间编辑会合并未冲突的字段，遇到同一字段冲突可以保留本地修改或重新载入。
- **任务管理**。编辑面板可录入进度、成绩和精确到秒的本地截止时间。无截止或时间未知时保留手选优先级。批量操作支持预览、标记完成、恢复待办、修改优先级和一次撤销。撤销仅在本次运行有效，遇到受影响任务的修订变化会整批停止。手动任务删除需要二次确认，无法撤销。
- **查找任务**。按 `Ctrl+F` 聚焦搜索框。用空格分隔多个词，可跨标题、平台、课程、备注和成绩搜索。自定义日期区间包含首尾，允许单边界。点击「常用筛选」可保存当前条件及排序，最多 12 组，每组名称最多 24 个字符，搜索最多 200 个字符。筛选保存在本机，课程失效时不会自动扩大范围。
- **历史与核对**。课内题目集列表完整且逐项读取成功，才将未出现的采集任务标为历史。它们仍可在全部任务和收件箱中查看，暂停提醒、倒计时、日期统计和批量操作。重新出现时保留原任务及手动设置。收件箱还会显示连续失败次数和上次完整读取时间。课程搜索与批量勾选仅更改匹配项，保存后才更换选课。
- **变更记录与安静时段**。详情可查看最近 50 次有效变更。存储层在 STHR v1 预览库增加 `task_events` 表，旧库从下次有效改动开始累计。记录状态、日期与变化字段，避免重复存放标题、备注、成绩或链接原文。普通模式可设置跨午夜的本地通知安静时段，结束后重新验证到期计划。

## 清单和统计

[首页清单](../artifacts/rust-preview-0.7.0/preview.png) 的总数对应当前筛选结果。待办统计使用任务的活动状态，24 小时内截止数只统计其中符合「24 小时内」日期筛选的任务。左侧来源统计始终展示整个任务库。详细倒计时只用于截止时间可信且无需核对的活动任务。推定年份、倒计时换算和官网要求变化分别标明。

[首次使用](../artifacts/rust-preview-0.7.0/empty.png) 时可在顶部新建任务，或从右侧打开 PTA 选课。无匹配结果可以一键清除筛选。已选课却没有读取完整时，空清单会引导用户核对收件箱。点击待核对任务时，长清单会自动滚到对应项目。

[插画和生成说明](crates/desktop/assets/README.md) 包括校园、睡猫、纸飞机猫和窗口图标。程序内嵌 PNG，使用时无需生图 API 或外部资源目录。

## 使用预览版

解压整个 [Windows 预览包](../artifacts/StudyTaskHub-Rust-0.7.0-preview-win64.zip)，将 WebView2Loader.dll 留在 StudyTaskHub-Rust.exe 旁。学习助手和登录功能需要 Microsoft Edge WebView2 运行时。预览包未签名。

运行「演示模式.cmd」可离线试用。每次启动有 6 条示例，退出后重置。演示模式不会连接官网、打开外部链接或发送通知。

- 点击「模拟 PTA 同步」导入一门课的两项任务，重复同步保持 8 项。
- 在收件箱点「模拟任务消失」，查看「图的遍历与最短路径」如何进入历史。点「模拟全部同步」恢复，打开详情中的「变更记录」查看两次变化。
- 点击「模拟部分失败」打开[同步收件箱](../artifacts/rust-preview-0.7.0/inbox.png)。三门课中，算法设计已读全，计算机网络读取失败，操作系统有一项互评待核对。此时清单共 9 项。
- 重试前后可点「同步诊断」对照统计。点「重试本课」或「重试失败课程」补回计算机网络的一项任务，清单变为 10 项。点击右侧「进程调度互评」可查看官网状态与时间依据。

普通模式打开「PTA 登录与同步」，本人完成网页登录并关闭登录窗口，勾选课程后保存即同步一次。可选每 30 分钟自动同步。已开启时下次启动约 10 秒后检查。未登录或清除登录将停止自动同步，原记录保留。切换后须重新核对选课。其他七个平台从「平台管理」进入，登录后点「刷新课程」，勾选课程并点「保存并同步」。真实登录和作业链接仍待本人验证。

「Windows 通知」默认关闭。开启后程序运行期间每 20 秒检查到期提醒，支持最小化时调度，退出后停止。临期为截止前 24 小时，逾期为截止后 2 小时。同批合并，领取租约 2 分钟，失败分别延迟 1 分钟和 5 分钟，最多尝试 3 次。系统接受请求后记为已发送，横幅显示取决于系统设置。默认情况下单条通知可能展示标题。普通模式点「安静时段」可按本地时间暂停通知，开始时间包含在内，结束时间不包含在内。结束早于开始表示跨午夜。恢复后只投递仍然有效的提醒。

## 同步结果与重试

点击首页 PTA 摘要或左侧「同步收件箱」。左侧数字表示最近一次全量同步及后续重试中尚未读全或待核对的课程数。右侧待核对任务按已选课中的实际任务列出。手动记录分平台统计，不计入同步覆盖率。

| 操作 | 读取范围与显示方式 |
|---|---|
| 同步全部 | 逐门读取全部已选课。若登录、目录、权限或账号复核失败，保留本地任务并显示错误。整批未能读取时，课程显示未读到结果。 |
| 重试本课 / 重试失败课程 | 重新核对当前账号和整份选课目录，仅对目标课程读取题目集和答卷元数据。时间、请求和保存数显示本次数据，其他课程保留各自上次的结果。不会推迟下一次自动同步。 |
| 核对任务 | 仅状态或时间不明确的课程单列为待核对，可从任务详情进入官网确认。如果同一门课还有读取失败，两种问题均可见。 |
| 更改选课 | 已保存课程集合变化后重新统计覆盖率。切换自动同步、增加手动任务不清空既有覆盖结果。取消选课或清除登录后保留任务。 |

## 开发和运行

从项目根目录使用 PowerShell 运行以下命令。桌面 crate 需要 Rust 1.95 以上，已在 Windows x64 GNU 1.100.1 验证。

```powershell
./scripts/rust.ps1 fmt --all --check
./scripts/rust.ps1 clippy --workspace --all-targets --locked '--' -D warnings
./scripts/rust.ps1 test --workspace --all-targets --locked
./scripts/rust.ps1 run --locked --example preview
./scripts/rust.ps1 run --locked --example preview '--' --inbox
./scripts/rust.ps1 run --locked --example preview '--' --empty
./scripts/rust.ps1 run --locked --example preview '--' --study
./scripts/rust.ps1 run --locked --example preview '--' --compact
./scripts/rust.ps1 build --release --workspace --locked
./rust/target/release/study-task-desktop.exe --demo
```

- 标准 Rust 环境可在本目录直接使用 cargo，编译 bundled SQLite 需要可用的目标平台 C 工具链。Windows GNU 环境可使用完整 MinGW-w64，并将 gcc、ar、dlltool 和 as 放入 PATH。
- 本机 Rust 自带 GNU 工具不全。脚本额外识别项目内 `.tools/binutils/` 的 MSYS2 x64 as、dlltool 及配套运行库，以及 `python -m pip install --target .tools/zig --no-deps ziglang==0.14.1` 安装的本地编译器。这些工具不提交、不随 EXE 分发。脚本退出后恢复环境。
- 普通启动沿用 `%LOCALAPPDATA%/StudyTaskHub-Rust-Preview/preview.db`，演示模式 `--demo` 使用内存任务库。学习助手使用单独的 WebView2 目录。四种截图写入 `rust/target/` 下的 `preview.png`、`inbox.png`、`empty.png` 和 `study.png`。加 `--compact` 可复核 1020 × 645 最小窗口，文件名会追加 `-compact`，默认尺寸截图仍保留。
- 本机装有 Chrome 和 Python Playwright 时，可从项目根目录运行 `python -B scripts/test-study-pages.py`。脚本使用断网浏览器上下文运行六组页面测试，校验示例成绩、重复提交和两章播放。截图保存至 `rust/target/assistant-check/`。

## 打包和离线验收

发布构建后准备一个独立的素材目录，放入 `使用说明.txt`、`演示模式.cmd` 和同一版本的三张截图 `preview.png`、`empty.png`、`inbox.png`。下例用本版已发布目录作为素材来源，输出到空目录。PowerShell 7 打包脚本拒绝覆盖现有版本。请只对自己构建或已核验的程序运行启动验收。

```powershell
$package = @{
    BuildDirectory = 'rust/target/release'
    AssetsDirectory = 'artifacts/rust-preview-0.7.0'
    OutputDirectory = 'rust/target/package-check'
    Version = '0.7.0'
}
./scripts/package-rust-preview.ps1 @package -WhatIf
./scripts/package-rust-preview.ps1 @package
python -B scripts/tests/test_rust_preview.py -v
Expand-Archive -LiteralPath 'rust/target/package-check/StudyTaskHub-Rust-0.7.0-preview-win64.zip' -DestinationPath 'rust/target/package-check/unpacked'
python -B scripts/test-rust-preview.py --directory 'rust/target/package-check/unpacked'
```

Windows 启动验收使用独立临时目录，演示运行一次，普通模式运行两次。检查窗口、正常退出、SQLite 完整性、重启标记及未创建登录目录。该测试不验证真实登录。

## 模块与隔离约定

- `study-task-domain` 保存 C# 数值枚举和 JSON 字段名。实现状态覆盖、官网再次要求的确认、日期可信度、平台及课程筛选、优先级排序和提醒计划。标题同优先级、同截止时间时按 Rust 字符串顺序排列，未实现 C# 本地文化排序。
- `study-task-store` 显式接收开发库路径，写库要求 SQLite application_id 为 STHR（0x53544852）。空库首次初始化。拒绝将没有该标识的已有 v1 库直接作为写库。任务修改、手动课程选择及提醒重排处于同一事务。
- `study-task-desktop` 用于验证 Windows 三栏交互和本地存储。可手动新增、编辑、完成和恢复任务，自动保存。筛选支持平台、课程、待办、已完成、时间和文本。优先级与提醒根据可信日期和状态计算。Windows 系统通知用 Shell_NotifyIconW，任务链接单独由当前用户 DPAPI 保护。输入和打开时按平台 HTTPS 域名校验。默认浏览器单独登录，链接不随任务 JSON 输出。任务标题、备注等普通字段未加密。
- study-task-app 封装任务链接保存、提醒投递与 PTA 读取。WebView2 使用 preview.db 同目录下独立 webview-profile-pta，使用前核对实际目录，Rust 不导出 Cookie。关闭登录窗口后，另启禁用脚本的读取视图。后台只对账号、班级、教学关联、课程题目集和个人答卷元数据发起 GET。单次上限 600 次，每类分页最多 100 页，每个响应最多读入 4 MiB。已选课程、账号及题目集身份不匹配时阻止错误合并，部分失败可见。未验证的特殊题目集需核对。题目集关闭或已有成绩均不能证明完成。
- scripts/rust.ps1 从 Cargo 锁定的 webview2-com-sys 包定位 x64 WebView2Loader.dll，测试时临时加入搜索目录，构建后复制到产物旁。可单独用 ./scripts/rust.ps1 test -p study-task-desktop --lib --locked shell_smoke '--' --ignored 发一条本地测试通知。详见 [0.7.0 验证清单](../docs/releases/rust-0.7.0-preview/verification.json)。

## 迁移验证

迁移 API 仅用于隔离夹具，桌面端不调用。输入为含四张旧表和所需列的 v0/v1 SQLite。先用 `inspect_legacy_database` 只读检查。正式迁移前仍需逐端核验版本及受保护数据边界，禁止将真实会话放入开发目录。

`migrate(source, target, Some(backup), cancelled)` 在一个只读快照中检查、生成不含平台会话的恢复库，再导入空开发库。备份在同目录临时写入，通过验证后发布，不覆盖已有文件。恢复时可把备份作为新源导入另一空库。双参数 `migrate_legacy_database` 跳过备份，供合成夹具使用。备份含任务、设置和有效提醒，应按私人数据保护。

旧任务 JSON 原样导入，后续修改保留未知字段值。两类密文只按字节传递，未验证真实解密。非法 JSON、时间、标识、枚举和重复非空来源键等会阻止导入。孤儿提醒单独计数并跳过。报告只记录计数、有限字段名与错误类别。任务库中的原始值不会写入报告。
