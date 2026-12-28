# Toktok（Toktok）

仿 TickTick 的 Windows 桌面悬浮小窗 Todo 应用，使用 **Rust 1.100 + gpui + GPUI Kit（gpui-component）** 构建，数据经 **toasty ORM** 存在本地 SQLite。

## 功能

| 功能 | 说明 |
|---|---|
| 桌面悬浮小窗 | 420×700 无边框小窗，自绘标题栏可拖动；「置顶」按钮切换始终置顶；`—` 最小化到系统托盘（番茄钟继续计时），`✕` 退出进程；重复启动只唤出已有窗口；**记住最后位置**，重启回到原位（位置不在任何可见显示器内时回落居中）；**整窗透明度 50%–100%** 可在设置里调 |
| 快速添加 | 顶部输入框回车即建任务。输入框下方常驻一条选择行：清单单选、标签多选（每个标签 pill 为「名称 ×」，点名称选中 / 取消——选中呈实心标签色 + 白字 `✓`，点 × 直接删除该标签），回车创建时直接带上；创建后清单保留、标签清空 |
| 多清单（vault） | 顶部横向 chip 行切换清单（全部 / 各清单 / 新建），chip 上显示该清单进行中任务数，右侧提供重命名与删除（均以并排吸附副窗口打开） |
| 任务标签 | 任务可带任意多个标签：编辑器里 chip 多选（也可直接输入新标签回车即建即选）；每个标签有稳定颜色（新建时按名字派生，可在设置里改）；点任务行标签即按该标签筛选，顶部出现可移除的筛选条；没有任务关联的标签也会出现在全部标签清单里；长标签名在 chip 内截断、不撑出视口 |
| 任务列表 | 虚拟滚动（只渲染可视区内的行，行宽横向占满视口），按优先级分组、组头带计数；行内左侧色条表示优先级，右侧显示标签、截止日期与累计专注时长 |
| 循环任务 | 编辑器内 6 档预设与完整自定义规则（间隔 N 天/周/月/年、周几多选、按月日期或第 N 个星期几、跳过周末、永不/截止日/满 N 次结束）；完成当期自动派生下一期并保留每期完成与专注历史；支持跳过本次、终止循环、取消完成撤回下一期、「仅本次 / 所有循环」编辑；行内 `↻` 标识（[REQ-0015](requirements/REQ-0015-task-recurrence.md)） |
| 设置窗口 | 独立吸附窗口（460×600），默认按主窗位置自动在左/右侧横向并排，可自由拖动、靠拢自动磁吸对齐；三个分区：常规（主题 / 置顶 / 显示已完成 / 窗口透明度滑杆 50–100%）、番茄钟（专注 / 短休 / 长休 / 长休间隔 / 系统通知）、标签（新建 / 改名 / 改色 / 删除）。改动即时保存并同步到主窗，无「保存」按钮 |
| 编辑与确认副窗口 | 任务编辑 / 新建、清单重命名 / 新建、导出选项、删除确认统一以独立吸附窗口打开（替代内嵌遮罩弹窗），与设置窗共享自动左/右并排、拖动磁吸与主窗跟随；`Esc` 或 `✕` 关闭，主窗收进托盘时一并关闭（[REQ-0014](requirements/REQ-0014-docked-secondary-windows.md)） |
| 深浅色主题 | 设置里三选一：跟随系统 / 浅色 / 深色。切换即时生效、无需重启；「跟随系统」读 Windows 的深浅色设置 |
| JSON 导入导出 | 将指定 vault 的全部**已完成**任务导出为 JSON（`format_version: 3`，标签带颜色；含时间戳、关联番茄钟记录与累计专注时长）；「导入 JSON」按跨版本兼容规则解析任意历史 / 未来版本文件（缺字段补默认值、未知字段忽略、v1 字符串标签兼容），按任务 id 幂等导入 |
| 番茄钟插件 | 默认收起的浮层，点标题栏 🍅 展开为右下角卡片；专注 / 短休 / 长休时长与长休间隔均可在设置里改；可从任务行「▶」关联任务发起专注；完成/放弃均落库，阶段结束弹 Windows 系统通知 |
| 系统托盘 | 托盘菜单：显示窗口 / 退出；左键单击托盘图标还原窗口；点 `✕` 或托盘「退出」退出时同步清理托盘图标不残留 |

## 下载

前往 [Releases](https://github.com/vfq/ticktick-lite/releases) 下载 `toktok.exe`（Windows 10/11，单文件免安装）。

首次运行会在 `HKCU\SOFTWARE\Classes\AppUserModelId\vfq.Toktok.Desktop` 写入应用标识，
用于让系统通知显示为「Toktok」而不是「Windows PowerShell」。数据落在 `%APPDATA%`，卸载直接删 exe 即可。

## 构建与运行

前置条件：Windows + Visual Studio Build Tools（C++ 工作负载）+ Windows SDK。Rust 工具链由 `rust-toolchain.toml` 锁定为 **1.100**。

```bash
cargo run -p toktok-app          # 调试运行（首次编译 gpui 约需 10+ 分钟）
cargo build --release              # 发布构建
cargo test -p toktok-core        # 设置解析等纯函数单测（不依赖 gpui，秒级）
cargo test -p toktok-store       # 读写层集成测试（临时 SQLite，不依赖 gpui）
cargo check --workspace            # 全工作区编译检查（含 app / 插件）
cargo check -p toktok-app --no-default-features   # 无番茄钟插件构建
```

> 本仓库的 CI 只覆盖**跨平台**部分（`cargo fmt` / core 与 store 的 clippy 与测试 / docs 校验），
> app 与插件依赖 gpui 的 Windows 后端，只能在 Windows 上编译。原因与取舍见
> [ADR-0002](adr/ADR-0002-ci-self-hosted-qc.md)。

数据文件位置：`%APPDATA%\toktok\Toktok\data\data.db`

## 导出 JSON 格式

```json
{
  "app": "toktok",
  "format_version": 3,
  "exported_at": "2026-11-02T09:30:00+08:00",
  "vault": { "id": "019a1c2e-…", "name": "工作" },
  "task_count": 1,
  "tasks": [
    {
      "id": "019a1c2f-…",
      "title": "写季度汇报",
      "note": "附 Q3 数据",
      "priority": "high",
      "tags": [
        { "name": "汇报", "color": "#2563EB" },
        { "name": "文档", "color": "#8E4EC6" }
      ],
      "created_at": "2026-10-28T10:00:00+08:00",
      "completed_at": "2026-11-01T16:40:00+08:00",
      "due_at": null,
      "pomodoros": [
        { "started_at": "2026-11-01T15:00:00+08:00", "planned_secs": 1500, "actual_secs": 1500, "finished": true }
      ],
      "total_focus_secs": 1500
    }
  ]
}
```

`format_version` 演进：`1` = `tags` 为字符串数组、无颜色；`2` = `tags` 为 `{name, color}` 对象数组（`#RRGGBB`）；
`3` = 结构同 `2`，仅来源标识变更（`app` 由 `ticktick-lite` 改为 `toktok`）。

**导入兼容（REQ-0010）**：读取端解析的是上述格式的**超集**，不按版本号做硬分支——
- 所有字段缺失时填默认值（空串 / `None` / 空数组 / 0）；整段缺失（`vault` / `tasks`）也接受
- 未知字段（顶层、清单、任务、标签、番茄记录内）直接忽略，不报错；`format_version` 更高也能读
- `tags` 同时接受 v1 字符串与 v2+ 对象，缺色 / 非法色按名字派生；未知元素忽略
- 时间接受 RFC3339、Unix 秒、13 位毫秒、`YYYY-MM-DD`；`priority` 未知值回落「无」
- 顶层必须是 JSON 对象；损坏 JSON / 数组会报错而不是静默导入空清单
- 导入按任务 `id` 幂等（已存在则跳过并计数），清单按名匹配或新建，标签按名复用并补色；
  番茄记录为空但 `total_focus_secs > 0` 时合成一条完成记录
- 写出端约定：新增字段必须带默认值、已有字段不改语义，保证旧版本文件永远可被新版本读取

## 项目结构

```
crates/
  core/      # 纯领域层：模型、设置解析/钳制、标签颜色派生、导出 DTO、插件契约
             # 无 IO、无 toasty、无 gpui —— 可脱离数据库单测
  store/     # 读写层：toasty 实体与全部查询、独立 tokio runtime、编译期内嵌迁移
             # 对外只有 async 方法与 core 的领域类型，toasty 类型不出这个 crate
  app/       # 显示层：gpui 窗口、视图、托盘、置顶、覆盖层、异步桥（bridge.rs）
plugins/
  pomodoro/  # 番茄钟插件：状态机 + 面板 UI，记录经 toktok-store 落库
```

依赖方向是单向的：`app → store → core`，`app → core`。反向依赖一律不允许。

## 设计说明

- **依赖策略**：唯一入口是 `gpui-kit = "=0.8.1"`（内部精确锁定 gpui-pre 快照），规避 gpui git rev 对齐问题；全部依赖版本集中在根 `Cargo.toml` 的 `[workspace.dependencies]`（见 [ADR-0007](adr/ADR-0007-workspace-dependencies.md)）
- **置顶实现**：gpui 无原生 always-on-top，经 raw-window-handle 取 HWND 后 `SetWindowPos(HWND_TOPMOST)` 实现
- **设置单一真相**：`SettingsStore` 是一个 `Entity`，主窗与设置窗共享同一实例；任何一侧 `edit()` 都走「内存生效 → 钳制 → 落库 → `emit`」，另一侧订阅后立即同步
- **界面规范**：`design/ui-spec.html`（可直接在浏览器打开）——含窗口信息层级、设计令牌（色板 / 字阶 / 间距 / 圆角）、交互态与可访问性要求，以及设置窗口与番茄钟浮层的形态；代码侧令牌集中在 `crates/app/src/theme_ext.rs`

### 界面设计要点

- **窄窗的取舍**：放弃左侧栏（会挤占任务区），改为顶部横向 chip 行切换清单，任务区获得完整宽度
- **优先级双编码**：分组头给文字与圆点、行上给左侧色条，避免仅靠颜色区分（色觉障碍可用）。
  行内不再重复画圆点——分组恒定存在，同一条信息画三遍只增加噪音（REQ-0007）
- **间距 / 圆角**：4px 基准刻度（4/8/12/16/24），控件 6px、卡片 12px、chip 全圆角
- **番茄钟收口**：不占常驻区域——默认收起，点标题栏 🍅 才以右下角 320px 浮层展开；收起不打断计时，倒计时改在标题栏显示
- **配置外置**：低频配置（置顶、显示已完成、窗口透明度、番茄钟四项时长、标签管理）不挤占小窗，全部收进独立设置窗口
- **托盘实现**：`tray-icon` crate + gpui 前台 executor 轮询桥（托盘代码隔离在 `tray.rs`）
- **数据访问**：显示层与读写层分离——`Store` 持独立 tokio runtime 与独占 `Db`，UI 只经 `bridge::submit` 派单、回调里更新状态；UI 线程上不做任何 IO（见 [ADR-0008](adr/ADR-0008-layered-store-toasty.md)）
- **刷新策略**：一次 `load_snapshot` 取回整份视图数据（清单 / 标签 / 计数 / 任务 / 专注统计），并用代数丢弃过期结果，避免慢查询覆盖新数据
