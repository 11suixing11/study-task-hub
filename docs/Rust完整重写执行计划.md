# Rust 完整重写执行记录

2026-12-29，用户授权全部重写，并允许调用 Pirten 全速开发。

目标：Windows、Linux、Android 复用 Rust 领域、存储、同步、提醒和学习助手逻辑，交付能实际启动的三端程序、旧数据迁移工具和可复现发布流程。Android 只为 NativeActivity、WebView、Keystore 和通知保留必要的系统桥接代码。

## 分工

主控负责共享界面、跨平台入口、Windows 兼容、集成审查、构建及发布验收。Pirten 使用 api.pirten.com / gpt-6.3-astra 的四个独立会话，各自拥有独立源码副本：

| 路线 | 负责文件 | 验证范围 |
|---|---|---|
| Linux | browser/linux、system/linux、webview-linux | WebKitGTK helper、原生构建、本地页面及来源/生命周期校验 |
| Android | android crate、browser/android、system/android、Android 打包 | NativeActivity、WebView、Keystore、交叉编译与 APK |
| 迁移 | migration-cli、新的迁移测试脚本 | 只读源库、计划/导入/验证/恢复、事务失败、诊断脱敏 |
| 播放器 | study/worker、media.js、browser/classroom、相关回归 | 可恢复播放瞬态与真正终止分类，保持提交与导航限制 |

执行状态及白名单基线：`rust/target/rewrite-20261229/`。线程编号保存在 `threads.json`，使用 `control.py status/read` 核实，不重复派单。工作副本在 `workspace/<lane>`，主工程只按文件所有权整合已审阅结果。

## 已有主控结果

- 使用 lib.rs 的 target_os 条件路由分别加载各系统浏览器和安全存储模块，Windows 原实现及模块路径保留，Windows cargo check 通过。
- 手机任务/平台筛选/详情页切换，360、390、600 宽度的可见操作、完成持久化、取消新增三项 egui 交互回归通过。
- 引入未修改的 OFL Noto Sans SC 作为离线跨平台中文字体，字体及许可证均在 desktop/assets/fonts/。
- 主程序增加显式 --data-dir，Linux 使用 XDG/HOME 应用数据目录；Windows 默认 Rust 预览目录保留。
- 增加旧 Windows 链接密文的 DPAPI 用途标识兼容读取，合成回归正在验证；不读取真实任务库。
- 独立 Android API35 x86_64 模拟器已启动并完成系统启动，未使用已有设备数据。

## 验收要求

1. Windows 现有回归、新增功能、格式、Clippy、Release 和隔离启动通过。
2. Linux 实际构建与隔离图形/浏览器往返通过，提供包含 helper 的可安装包。
3. Android 实际交叉编译与 APK 打包，独立模拟器验证启动、任务操作、重启、学习演示和系统桥接。
4. 迁移工具使用合成旧库验证源不变、独立备份、恢复、密文保留及 Windows 合成旧链接解密；不使用正式库做实验。
5. 构建后更新发布清单和说明，发布物实际回读校验。真实官网登录、真实模型质量和真机未测项单独记录。

首次白名单复制漏掉 schema.sql，已补到四路，并扫描静态 include 资源闭包确认无其他缺失；临时替身表结构的构建不算验收。

正式 .local/data/tasks.db、当前登录环境和稳定旧版保留。后台只读元数据；用户单独打开可见学习窗口，提交逐次确认，页面变化、需登录验证和匹配不全时停止。诊断不记录账号凭据或作答正文。
