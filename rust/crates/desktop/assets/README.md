# 桌面插画

2026-12-28 为学习清单制作。配色和构图参考 DFACM 的校园粉彩风格。使用用户授权的生图 API，通过 imagegen 的备用 CLI 批量生成三张原画。请求模型为 gpt-image-2，质量为 high。[完整提示词与请求尺寸](prompts.jsonl) 每行对应一幅图。服务实际返回的像素尺寸见下表。

| 文件 | 原画尺寸 | 嵌入尺寸 | 用途和处理 |
| --- | --- | --- | --- |
| [campus.png](campus.png) | 1672 × 941 | 1024 × 576 | 清单横幅，左侧透明渐变，按窗口宽度裁剪天空和书桌 |
| [kitten.png](kitten.png) | 1448 × 1086 | 480 × 373 | 空清单与无搜索结果，去除与外边界连通的白底 |
| [delivery.png](delivery.png) | 1672 × 941 | 480 × 325 | 同步收件箱与首次导入，透明背景 |
| [icon.png](icon.png) | 来自 delivery.png 原画 | 128 × 128 | 截取猫咪和信封，添加蓝紫渐变，用于导航和窗口图标 |

本地原画保存在项目根目录的 [artifacts/rust-artwork-0.4.0/output/imagegen/](../../../../artifacts/rust-artwork-0.4.0/output/imagegen/)。构建使用本说明所在目录的四个 PNG 文件，程序启动时从可执行文件解码，不读取外部图片、提示词或生图服务配置。
