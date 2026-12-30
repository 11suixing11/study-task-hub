# 显式迁移与恢复

正式任务库和登录环境保留。迁移工具不会自动查找、覆盖或切换默认数据目录。所有演练先用副本和新目录，退出旧版后操作。工具的输出只有计数、字段名和固定错误类别，不输出任务、链接或凭据。

示例（Windows 命令名加 .exe）：

    study-task-migrate check --source legacy-copy.db --source-platform windows
    study-task-migrate plan --source legacy-copy.db --target rust-copy.db --backup recovery.db --source-platform windows
    study-task-migrate import --source legacy-copy.db --target rust-copy.db --backup recovery.db --source-platform windows
    study-task-migrate verify --target rust-copy.db --source-platform windows
    study-task-migrate restore --source recovery.db --target restored-copy.db --source-platform windows

源库以 SQLite 只读快照读取。目标和备份必须不存在；先在私有临时目录生成并校验，再以不覆盖方式发布。失败或取消仅清理本次持有的输出，已有目标、硬链接和符号链接不会被覆盖。恢复备份不含 platform_sessions；从同一快照检查恢复结果没有会话，避免预检后源变化。

迁移对象是旧版的任务、设置、提醒和不透明保护字段。恢复文件是本工具生成的迁移恢复库，并非任意 Rust 数据库的完整备份；后续新增的题库、模型设置、学习进度和变更记录应通过本地备份保留，不能用此工具反复导入替代整库备份。

密文字节保持原样不代表可跨系统解密。Windows 旧链接兼容同一 Windows 用户 DPAPI 的旧用途标识及 Rust 预览格式；换用户或机器可能需要原用户环境。Linux 必须把原 protection.key 安全复制到独立目标数据库旁，权限 0600、目录 0700；缺失原密钥时程序拒绝生成替代密钥。Android 旧应用的 Keystore 属于旧应用 UID，新 Rust 应用不能读取；应在可见官网重新登录并同步以恢复官方入口。跨操作系统的受保护内容需要原系统导出或重新同步，工具不会尝试解密未知格式。

本次未使用正式 tasks.db 做迁移实验，也未改动旧应用登录环境。
