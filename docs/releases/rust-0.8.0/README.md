# 学习任务中心 · Rust 0.8.0

Windows、Linux 与 Android 共用 Rust 的任务、存储、同步、题库、模型协议、学习助手和 egui 界面。Android 的 NativeActivity、WebView、Keystore 和通知使用必要的 Java 系统桥接；无需旧版 .NET 程序运行。

Windows 解压运行 StudyTaskHub-Rust.exe；演示模式.cmd 打开不写磁盘的离线演示。需要系统 WebView2。旧版本保留，程序默认继续使用本机 Rust 预览数据目录。

Linux 解压后执行 sh install.sh，或直接运行 study-task-desktop。桌面程序、study-webview-linux 必须位于同一目录。需要 glibc 2.36+、GTK3、WebKitGTK 4.1、OpenSSL3 和 X11/Wayland 图形环境；Debian 12 可安装 libgtk-3-0、libwebkit2gtk-4.1-0、libssl3、libxkbcommon-x11-0、libegl1、libgl1-mesa-dri 及 GStreamer 常用解码插件。通知需桌面会话 D-Bus。默认数据在 XDG_DATA_HOME/study-task-hub-rust（未设置时 ~/.local/share/study-task-hub-rust），数据库目录须仅当前用户可访问。protection.key 必须与数据库一起保存。--data-dir DIRECTORY 可指定独立数据目录；--demo 只用内存。

Android APK 包含 arm64-v8a、x86_64，最低 Android 9 / API28、目标 API35。应用 ID io.github.studytaskhub.rust，与旧版独立。此包使用本机构建的测试签名；从同一份包更新可保留数据。系统 WebView 必须支持独立多 profile，不支持时官网窗口会给出错误，任务清单仍可使用。应用前台运行期间同步和提醒；切到后台会停止网页操作，没有后台常驻服务。清除登录立即切到干净的独立 profile；已加载的旧目录按系统限制在下次启动时移除。卸载会移除本应用数据和 Keystore 密钥。

手机使用“任务 / 平台与筛选 / 任务详情”导航。各平台任务汇总到同一清单，保留来源、状态、截止依据、进度、成绩和官方入口。后台同步仅处理元数据。学习助手由任务单独打开，可先用离线示例验证读题、题库匹配、回填和播放；向官网提交时逐次确认，页面变化、需登录验证或匹配不全时停止。平台完成以官网回执为准。

模型补题须在助手中明确开启，只发送当前缺题；已有题库、答案和登录信息不发送。支持原有多种协议，真实服务的认证和质量需使用本人配置验证。

发布物包含逐文件 SHA256SUMS.txt，三端包的 manifest.json 在发行目录。构建与验证范围见源码同目录的 verification.json。迁移操作先阅读 MIGRATION.md。真实官网登录、实际提交、Wayland 和 Android 真机未作为本地合成验证的结论。
