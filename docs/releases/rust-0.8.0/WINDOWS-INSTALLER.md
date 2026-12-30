# Rust 0.8.0 安装包

- [下载 Windows x64 安装 EXE](https://github.com/11suixing11/study-task-hub/releases/download/v0.8.0-rust/StudyTaskHub-Rust-0.8.0-windows-x64-setup.exe)
- [下载 Android APK](https://github.com/11suixing11/study-task-hub/releases/download/v0.8.0-rust/StudyTaskHub-Rust-0.8.0.apk)
- [全部下载、便携包和 Linux 包](https://github.com/11suixing11/study-task-hub/releases/tag/v0.8.0-rust)

Windows 需要 Windows 10 1809 或以上的 64 位系统。双击安装 EXE，按向导安装；默认安装到当前用户的 `%LOCALAPPDATA%/Programs/StudyTaskHub-Rust/0.8.0/`，无需管理员权限，可创建桌面快捷方式。安装包包含主程序、WebView2Loader、迁移工具、演示入口、说明及许可证。缺少 WebView2 时会使用微软安装引导程序联网安装；已安装时直接使用。

Windows 安装 EXE 和 ZIP 中的应用程序相同。现有 Rust 预览记录继续从原数据目录读取。安装和卸载不自动迁移或删除正式任务库、旧版程序及登录目录；如需迁移，请先阅读 [MIGRATION.md](MIGRATION.md)。程序和安装包均未做代码签名。

Android APK 支持 Android 9 / API28 及以上，包含 arm64-v8a、x86_64。此版使用本地测试签名，与旧版 .NET 应用独立安装；真实手机和官方平台的验证范围见[验收记录](verification.json)。

## 开发者构建

先准备 `artifacts/rust-0.8.0/manifest.json` 及其 `windows-x64/` 目录。构建脚本要求目录中的 9 个文件与发布清单完全一致，拒绝额外文件、链接、大小或摘要不匹配。

准备 [Inno Setup 6.7.4](https://github.com/jrsoftware/issrc/releases/tag/is-6_7_4) 编译器和[微软 WebView2 安装引导程序](https://go.microsoft.com/fwlink/p/?LinkId=2124703)，默认位置：

```text
.tools/packaging/inno-6.7.4/ISCC.exe
.tools/packaging/downloads/MicrosoftEdgeWebview2Setup.exe
```

脚本会验证引导程序的微软数字签名。运行：

```powershell
pwsh -NoProfile -File scripts/build-rust-installer.ps1
```

可以通过 `-ReleaseDirectory`、`-CompilerPath`、`-WebViewBootstrapper`、`-OutputDirectory` 指定路径。默认输出到 `artifacts/installers/rust-0.8.0/`，已有同名 EXE 时拒绝覆盖。构建同时生成 `installer-manifest.json`，记录安装包、来源清单、编译器和引导程序的摘要。

## 安装验证

同一个安装 EXE 支持 `/ISOLATEDINSTALL=1`，须同时指定 `/DIR`。此模式不创建快捷方式、卸载程序或安装登记；若系统缺少 WebView2，直接停止，不修改系统运行环境。正式任务数据不用于测试。

在全新的独立目录运行：

```powershell
Start-Process -FilePath $setup -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOICONS',
    '/ISOLATEDINSTALL=1', ('/DIR="' + $testDirectory + '"')
) -WindowStyle Hidden -Wait
python -B scripts/test-rust-preview.py --directory $testDirectory
```

验证安装后 9 个文件与原清单一致，再检查演示启动、普通首启、重启持久化和退出。此次实际结果见 [windows-installer-verification.json](windows-installer-verification.json)；缺少 WebView2 时的联网安装流程未在本机测试。
