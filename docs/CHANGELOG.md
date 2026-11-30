# 更新日志

本项目遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## v0.1.0 — 2026-11-29

首个可发布版本。Windows-only 桌面应用，单文件 `ticktick.exe`，无需安装。

### 新增

- **桌面悬浮小窗**：380×620 无边框窗口，自绘 40px 标题栏，可拖动；「置顶」常驻最前；关闭按钮最小化到系统托盘
- **多清单（vault）**：顶部横向 chip 切换，chip 显示该清单进行中任务数，支持新建 / 重命名 / 删除
- **任务管理**：快速添加（回车即建）、优先级（高 / 中 / 低 / 无）分组显示、截止日期、备注、行内编辑
- **标签系统**：任务可带多个标签；8 色板自动派生颜色（同名同色）；任务行彩色 chip 点击即筛选；顶部筛选条可逐个移除
- **独立设置窗口**：440×560 独立 gpui 窗口，左导航「常规 / 番茄钟 / 标签」；改动即时生效并落库
- **番茄钟插件**：默认收起的浮层，从标题栏 🍅 展开；专注 / 短休 / 长休时长与轮次可配；到点弹 Windows 系统通知；可从任务行「▶」对具体任务发起专注
- **JSON 导出**：按 vault 导出全部已完成任务，含标签、时间戳、番茄钟记录与累计专注时长
- **系统托盘**：菜单「显示窗口 / 退出」，单击图标还原窗口

### 变更

- **导出格式升至 `format_version: 2`**：`tags` 由 `["字符串"]` 改为 `[{"name","color"}]`，
  颜色为 `#RRGGBB`。**这是破坏性变更**，读取 v1 导出的脚本需相应调整（v1 的 `format_version` 仍能被本版本识别）
- 设置项从零散 KV 迁到结构化键（`ui.topmost` / `ui.show_completed` / `pomodoro.*`），
  旧键 `pomodoro_focus_mins` 保留只读兼容
- 数据库 schema v1 → v2：新增 `idx_task_tags_tag_id` 索引，并为历史标签回填颜色（迁移幂等）

### 修复

- **窗口无法拖动**：`window.start_window_move()` 在 Windows 后端是空实现，改用
  `window_control_area(WindowControlArea::Drag)` 映射到 `WM_NCHITTEST → HTCAPTION`
- **清单 chip 被截断**：gpui flex 默认 `flex_shrink: 1.0` 会压缩 chip，改为显式 `flex_shrink_0()`
  并对文本启用 `truncate()`

### 已知限制

- 仅支持 Windows 10/11；macOS / Linux 未验证
- 系统通知依赖 `HKCU\SOFTWARE\Classes\AppUserModelId\vfq.TickTickLite.Desktop` 注册，
  首次运行自动写入；若被安全软件拦截，通知会退化为应用内提示
- 无自动更新，升级需手动替换 exe
- 番茄钟计时不跨进程持久化：应用退出后未完成的专注不恢复

### 校验

- 数据文件：`%APPDATA%\ticktick-lite\TickTickLite\data\data.db`（SQLite WAL，与 `-wal` / `-shm` 一同备份）
