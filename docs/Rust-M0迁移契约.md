# Rust M0 迁移契约

更新日期：2026-12-27

本文根据当前源码与项目文档盘点 Rust 重写的迁移输入。它描述旧版行为契约，不代表 Rust 已实现或已验证。

## 源码入口

- 任务领域模型与平台目录：src/AccessProbe/TaskDomain.cs
- SQLite schema 与任务读写：src/AccessProbe/TaskStore.cs
- 选课范围与课程生命周期：src/AccessProbe/CourseRecording.cs 及 TaskStore.CourseRecording.cs
- 平台同步报告模型：MetadataPlatformDomain.cs、ChaoxingSync.cs、RainClassroomDomain.cs、MoocDomain.cs、XuetangDomain.cs
- Linux 同步报告：src/AccessProbe.LinuxCore/LinuxSyncReports.cs
- 自动采集总览：docs/自动同步.md，平台边界见对应 docs/*接入.md

## 旧 SQLite schema

Windows TaskStore 当前使用 PRAGMA user_version = 1，启动执行 quick_check。Android 的性能检查直接使用同一组 tasks、settings、platform_sessions 与 reminders 概念。Linux 通过共享 TaskStore 读写任务和会话，Linux 同步报告额外存入 settings JSON。Rust 导入器必须逐端处理，不得假定旧端数据完全同构。

| 表 | 字段 | Rust 迁移契约 |
|---|---|---|
| tasks | id TEXT PK、revision INTEGER、source_key TEXT UNIQUE NULL、payload TEXT、protected_link BLOB NULL | 任务业务字段来自 JSON payload。保留原 ID、修订号和可空来源键。链接独立受保护，不能进入普通 JSON、日志或诊断报告。|
| settings | key TEXT PK、value TEXT | 设置与部分平台报告使用 JSON 字符串。未知 key/value 原样保留，升级采用版本化解码。|
| platform_sessions | platform_id TEXT PK、protected_cookies BLOB NULL、saved_utc INTEGER NULL、checked_utc INTEGER NULL、state TEXT DEFAULT saved | 只保留密文，不解密、不复制到测试目录、不输出内容。会话材料与任务备份分离。|
| reminders | id TEXT PK、task_id TEXT FK、kind INTEGER、due_utc INTEGER、deadline_utc INTEGER NULL、state、租约、退避、尝试次数、错误码 | 保留投递状态、租约、有限重试与失败码。task_id 删除级联。索引为 state,due_utc。|

提醒表时间使用 Unix 毫秒。payload 日期需统一转为 UTC。SQLite 事务、外键、唯一键和 quick_check 是迁移基线。

## 各平台数据库路径与密钥边界

| 平台 | 旧库路径 | 链接保护材料 | 迁移约束 |
|---|---|---|---|
| Windows | `<Root>/.local/data/tasks.db`。安装版 Root 默认 `%LOCALAPPDATA%/LearningTaskAggregator`，项目模式使用显式项目根目录 | 由 Windows 本机保护实现管理 | 安装目录变化时按应用数据根定位，不能按可执行文件位置猜测 |
| Android | `Context.FilesDir/tasks.db`，位于应用私有内部文件目录 | Android Keystore 中别名 `LearningTaskAggregator.Data.v1` 的 AES-GCM 密钥 | 卸载或清除应用数据会使旧库或密钥不可用；Rust 端不能假设能从其他应用 UID 直接打开 |
| Linux | `<DataRoot>/tasks.db`。默认 DataRoot 为绝对路径 `XDG_DATA_HOME/study-task-hub`，否则为 `~/.local/share/study-task-hub`；启动器可传显式目录 | 同目录 `protection.key`，32 字节随机密钥，文件权限 0600，目录权限 0700 | 库与密钥必须作为一组保全；已有库而密钥缺失时旧实现拒绝新建密钥 |

三端的表概念相近，但 protected_link 的密文格式和密钥托管方式不同。导入器应先识别来源端并原样保留不可解密密文，只有在明确可用的旧端保护器下才能迁移为新格式。不得把任一端密钥复制进普通 SQLite、日志或合成夹具。

Rust 侧初始迁移目标在仓库 `rust/` 下，数据库打开函数只接收调用方明确给出的开发库路径，不负责发现旧端目录。当前 schema 初始化只为合成数据和仓储开发准备，不能拿它直接打开或升级任何旧版正式库。

## 任务 payload 字段映射

| 旧字段组 | Rust 领域去向 | 关键规则 |
|---|---|---|
| Id、Revision | 任务 ID、乐观修订号 | 原值保留。编辑时检查 revision。|
| Source、PlatformId、SourceKey | 来源枚举、平台 ID、去重键 | SourceKey 可空。不能用标题或课程名跨平台合并。|
| Title、CourseName、RecordingCourseKey | 展示名与稳定课程身份 | 课程 key 是哈希身份，避免把账号标识恢复到展示字段。|
| State 与 PlatformObservedState | 用户状态和平台观测 | 用户覆盖优先。未知观测不能清除既有要求。保留平台原文和观测时间。|
| DeadlineKind、BeginUtc、DeadlineUtc、DeadlineEvidence | 日期区间与证据 | 区分明确日期、年份推定、剩余时长估算、未知、无截止。估算不能升级为可信平台日期。|
| 原始时间文本与采集时间 | 可解释日期证据 | 保留 PlatformListTimeText、DisplayedTimeText、DetailTimeText 及观察时间。|
| ProgressPercent、ScoreText、Notes、PriorityOverride | 进度、成绩、备注、优先级 | 进度和成绩分开。P1–P4 覆盖值保留。|
| Overrides | 字段覆盖掩码 | 同步合并必须尊重标题、课程、时间、链接、进度、优先级、开始时间、状态和成绩覆盖。|
| 平台 token、解释、学习证据、导航 key | 平台变化与可解释诊断 | token 仅用于变化确认，不是凭据。|
| 创建、更新、采集、详情检查时间 | UTC 审计时间 | 缺失或非法值要计数并写迁移报告。|
| Link / protected_link | 独立受保护链接仓库 | 解密失败时保留原密文字节，编辑不能把它覆盖为空。|

## 课程、会话、同步、提醒

- 课程选择包含 revision、确认状态、是否全选、是否隐藏未选课程、选中 key、目录刷新结果、完整性和错误码。未确认选择不等于采集授权，手动课程拥有独立身份。
- 会话状态至少保留 not_saved、saved、ready、expired。未登录、权限拒绝、网络失败和未知结构必须区分。清除会话保留任务。
- 同步报告需保留平台、阶段、起止时间、结果、覆盖范围、请求或分页计数、保存数量、重复与未解析数量、错误码及逐课程问题。partial、分页封顶、结构未知和登录失效不能压成空列表。
- 提醒种类包括新任务、临期、逾期和平台状态变化。计划 ID 需确定性去重，投递支持租约、有限重试、失败码和重新计划。当前定时计划只对可信截止日期生成。
- Linux 报告当前放在 settings JSON，Rust 目标结构应迁入统一 sync_runs 与 sync_course_results，并提供兼容读取层。

## 平台能力和证据边界

| 平台 | 当前能力 | Rust 必须保留的边界 | 证据状态 |
|---|---|---|---|
| 学习通 | 官方登录、选课后同步作业和考试 | 分页与详情上限、考试时间未知、遇到作答流程停止、课程归属校验、手动覆盖优先 | 有历史真实与合成证据，本轮未重新登录 |
| 雨课堂 | 官方登录、选课后同步作业和测验 | 目录与任务阶段分开报告，部分覆盖可见 | 有文档和合成证据，未重新线上验证 |
| 长江雨课堂 | 雨课堂模型的独立平台 ID | 与雨课堂分别统计、选课和报告 | 有实现与历史记录，未重新验证 |
| 中国大学 MOOC | 选课后同步作业、测验、考试相关任务 | 开课期、SPOC、分页和解析边界保留 | 有文档和合成记录 |
| 学堂在线 | 选课后同步练习和考试 | 旧版与多课项目的未覆盖状态可见 | 有文档与合成记录 |
| U 校园 | 作业、测试、课件单元、截止和必学进度 | 单元失败不能覆盖成功任务，特殊课件需标记 | 有文档与测试记录 |
| 智慧树 | 多类课程及已支持作业、考试 | 课程类型与未覆盖任务分开说明 | 有文档与合成记录 |
| PTA | 题目集与答卷元数据 | 只读 GET，不开始考试，特殊题目集待核对 | 有实现，真实范围需单独核验 |
| FiF | 仅手动记录 | 不伪造自动采集或登录支持 | 源码明确为非自动平台 |
| U 校园 AI | 共享领域支持，桌面策略不启用，Android 有预览 | 按端标示能力，不能把预览当稳定桌面支持 | 未完成跨端核验 |

证据清单分为源码或文档存在、合成响应验证、真实账号验证日期与覆盖、未验证。历史真实记录只证明当时场景，不能直接当作 Rust 当前实现证据。

## M1 合成导入数据集

使用隔离 SQLite 副本覆盖所有来源和状态、空与重复来源键、每种覆盖掩码、未知和估算日期、损坏 JSON、链接密文成功与失败、孤儿提醒、未知设置 key、会话密文不透明保留、未知 payload 字段、旧版本号和 quick_check 失败。导入器只读源库，在开发目录生成目标库和报告。报告只写数量、字段名与错误分类，不写标题、链接、账号、Cookie 或作答正文。

## 当前实现与证据

截至 2026-12-27，Rust workspace 的领域、SQLite 和 Windows 预览三个 crate 已构建。迁移仅在合成数据库上验证。旧库和开发库的 user_version 都是 1，写库还需开发应用标识 STHR。损坏 JSON、列与 payload 身份不一致、日期错误、重复来源键会中止导入。未知字段保留，孤儿提醒计数后丢弃，备份排除 platform_sessions。任务链接与合成会话密文仅验证字节一致性，没有调用真实保护器。详见 [Rust 开发说明](../rust/README.md) 和 [本地构建清单](releases/rust-0.1.0-preview/verification.json)。

### 0.3.0 预览库的同步报告兼容规则

2026-12-28 的 Windows 预览继续使用 STHR v1。以下约定限定于 Rust 预览库，未在正式数据上运行迁移。

- `sync_runs.coverage` 的 selected、read、requests 分别统计本批目标课程、返回逐课结果的课程和请求次数。新增 retry、revision、failed_stage 记录是否重试、选课修订和整批失败阶段。0.2.0 缺少这些字段的记录按全量同步、修订 0 读取。
- `sync_course_results` 每行对应一次实际读取的课程。每次全量同步重新计算覆盖，重试只更新有新结果的课程。旧版 partial 配合“状态或时间待核对”按 review 读取。整批失败会保留任务，重试整批失败时保留前一次逐课结果并单列本次错误。
- `course-recording:pta` 的 PreviewSinceRevision 记录上次更改已选课程集合的修订，防止展示旧选课的结果。PreviewNames 只缓存当前已选课程的显示名，取消选择后移除对应缓存。同步诊断不写课程名称、原始账号、任务地址或作答内容。
