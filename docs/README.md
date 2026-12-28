# Toktok

Rust + gpui 构建的桌面悬浮小窗 Todo 应用（Windows 10/11）：多清单、标签四层（选择 / 管理 / 筛选 / 导出带色）、优先级色标、JSON 导入导出（跨版本兼容）、窗口透明度与位置记忆、番茄钟浮层、独立设置窗口、系统托盘。

**本目录是全项目唯一存放文档的地方**——仓库根目录不含任何 `.md` / `.html`（见 [ADR-0006](adr/ADR-0006-docs-only-in-docs.md)）。

- 功能清单、架构与构建方式 → [overview.md](overview.md)
- 版本变更 → [CHANGELOG.md](CHANGELOG.md)
- 协作约定与命令约束 → [AGENTS.md](AGENTS.md)
- 界面规范（可浏览器打开） → [design/ui-spec.html](design/ui-spec.html)

---

# 文档索引

本目录是项目的**单一事实来源**：任何需求、缺陷、技术决策都必须在此留档。
代码可以重写，结论必须可追溯。

## 索引

| ID | 类型 | 标题 | 状态 | 关联代码 |
|---|---|---|---|---|
| [REQ-0001](requirements/REQ-0001-tag-system.md) | 需求 | 标签系统（选择 / 管理 / 筛选 / 导出） | implemented | `core/{model,export}.rs`、`store/src/repo.rs`、`app/view/{overlays,task_list,settings_window}.rs` |
| [REQ-0002](requirements/REQ-0002-settings-window.md) | 需求 | 独立设置窗口 | implemented | `app/view/settings_window.rs`、`app/settings_store.rs`、`core/settings.rs` |
| [REQ-0003](requirements/REQ-0003-pomodoro-floating.md) | 需求 | 番茄钟浮层化 + 时长可配 + 系统通知 | implemented | `plugins/pomodoro/panel.rs`、`app/view/{mod,titlebar}.rs` |
| [REQ-0004](requirements/REQ-0004-toasty-orm-migration.md) | 需求 | 数据层迁移到 toasty ORM，不手写 SQL | implemented | `crates/store`、`core/{model,settings,export}.rs` |
| [REQ-0005](requirements/REQ-0005-ui-component-redesign.md) | 需求 | 用 gpui-kit 组件库重做界面 + 虚拟列表 + 深浅色主题 | in-progress | `crates/app/view/{dialogs,task_list,settings_window}.rs`、`theme_ext.rs` |
| [REQ-0006](requirements/REQ-0006-rename-toktok-icon.md) | 需求 | 更名为 Toktok + 品牌图标与 exe 资源 | implemented | `crates/app/{build.rs,assets,tray.rs}` |
| [REQ-0007](requirements/REQ-0007-row-priority-dot-removal.md) | 需求 | 任务行去掉冗余的优先级圆点 | done | `app/view/task_list.rs` |
| [REQ-0008](requirements/REQ-0008-quick-add-picker.md) | 需求 | 快速添加时可选清单与标签（常驻选择行） | done | `app/view/mod.rs` |
| [REQ-0009](requirements/REQ-0009-close-quits-app.md) | 需求 | 关闭按钮即退出 + 单实例 | done | `app/src/{main,single_instance}.rs`、`app/view/titlebar.rs` |
| [REQ-0010](requirements/REQ-0010-json-import-export-compat.md) | 需求 | JSON 导入导出前后兼容（旧文件补默认值、未知字段忽略） | done | `core/export.rs`、`store/src/repo.rs`、`app/view/mod.rs` |
| [REQ-0011](requirements/REQ-0011-window-opacity.md) | 需求 | 主窗整体透明度，设置界面可调 | done | `core/settings.rs`、`app/src/platform.rs`、`app/view/{mod,settings_window}.rs` |
| [REQ-0012](requirements/REQ-0012-window-position-persistence.md) | 需求 | 记忆主窗最后位置，重启后回到原位 | done | `core/settings.rs`、`store/src/{repo,lib}.rs`、`app/src/{main,view/mod}.rs` |
| [REQ-0013](requirements/REQ-0013-home-tag-delete.md) | 需求 | 首页标签 pill 带 × 直接删除 | done | `app/view/mod.rs` |
| [REQ-0014](requirements/REQ-0014-docked-secondary-windows.md) | 需求 | 副窗口自动左右横向并排、自由拖动与磁吸吸附（设置 / 编辑 / 确认等全部副窗） | done | `core/src/dock.rs`、`app/src/{platform.rs,view/dock.rs}`、`app/view/{settings_window,dialogs,mod}.rs` |
| [REQ-0015](requirements/REQ-0015-task-recurrence.md) | 需求 | 任务循环执行能力（参照 TickTick） | implemented | `core/src/{repeat,model,export}.rs`、`store/src/{entity,repo}.rs`、`app/view/{dialogs,task_list,mod}.rs` |
| [BUG-0001](bugs/BUG-0001-window-not-draggable.md) | 缺陷 | 主窗自绘标题栏无法拖动 | fixed | `app/view/titlebar.rs` |
| [BUG-0002](bugs/BUG-0002-vault-chip-clipped.md) | 缺陷 | 清单 chip 被压窄、溢出被遮挡 | fixed | `app/view/sidebar.rs` |
| [BUG-0003](bugs/BUG-0003-main-window-not-shown.md) | 缺陷 | release 启动后主窗口不显示 | fixed | `app/src/main.rs` |
| [BUG-0004](bugs/BUG-0004-vault-chip-stacked-vertically.md) | 缺陷 | 清单 chip 标签与计数竖排成圆形 | fixed | `app/view/sidebar.rs` |
| [BUG-0005](bugs/BUG-0005-manifest-conflicts-with-rustc.md) | 缺陷 | build.rs 的 DPI 清单与 rustc 内建清单冲突（CVT1100） | fixed | `app/build.rs`、`app/src/platform.rs` |
| [BUG-0006](bugs/BUG-0006-button-hover-panic.md) | 缺陷 | 在 `Button` 上叠 `.hover()` 导致 panic（hover style already set） | fixed | `app/view/*.rs` |
| [BUG-0007](bugs/BUG-0007-theme-pills-clipped.md) | 缺陷 | 设置页「主题」三选一被面板裁掉 | fixed | `app/view/settings_window.rs` |
| [BUG-0008](bugs/BUG-0008-row-click-opens-editor.md) | 缺陷 | 点勾选框连带弹出编辑框 | fixed | `app/view/task_list.rs` |
| [BUG-0009](bugs/BUG-0009-console-window-in-release.md) | 缺陷 | release 版启动先弹控制台黑框 | fixed | `app/src/main.rs` |
| [BUG-0010](bugs/BUG-0010-multiple-instances-tray-icons.md) | 缺陷 | 重复启动产生多进程多托盘图标，观感「关不掉」 | fixed | `app/src/main.rs`、`app/view/titlebar.rs` |
| [BUG-0011](bugs/BUG-0011-unlinked-tag-missing-in-quick-picker.md) | 缺陷 | 新建但未关联任务的标签，首页快速添加选不到 | fixed | `app/view/settings_window.rs`、`store/tests/store_flow.rs` |
| [BUG-0012](bugs/BUG-0012-tag-chip-overflows-viewport.md) | 缺陷 | 标签 chip 过长时超出视口宽度 | fixed | `app/view/{mod,task_list,dialogs,settings_window}.rs` |
| [BUG-0013](bugs/BUG-0013-window-position-drifts-upward.md) | 缺陷 | 窗口位置记忆后每次重启向上漂移 4px | fixed | `app/src/{main,platform}.rs` |
| [BUG-0014](bugs/BUG-0014-file-dialog-refcell-reentrancy.md) | 缺陷 | 点击导入/导出 JSON 后日志被 RefCell already borrowed 刷屏 | fixed | `app/src/platform.rs`、`app/view/{mod,dialogs}.rs` |
| [BUG-0015](bugs/BUG-0015-quick-tag-selected-state-indistinguishable.md) | 缺陷 | 首页标签选中态与灰色标签/未选中同色，看似选不中 | fixed | `app/view/mod.rs` |
| [BUG-0016](bugs/BUG-0016-task-row-width-collapses.md) | 缺陷 | 虚拟列表任务行收缩成内容宽、灰色外框不占满视口 | fixed | `app/view/task_list.rs` |
| [BUG-0017](bugs/BUG-0017-tray-icon-residue-after-exit.md) | 缺陷 | 点击退出后系统托盘残留图标，鼠标划过才消失 | fixed | `app/src/{tray,main}.rs`、`app/view/titlebar.rs` |
| [ADR-0001](adr/ADR-0001-rust-2024.md) | 决策 | 迁移到 Rust 2024 edition | accepted | `Cargo.toml`、`rust-toolchain.toml` |
| [ADR-0002](adr/ADR-0002-ci-self-hosted-qc.md) | 决策 | CI 使用自建 runner `qc`，本机只做格式校验 | accepted | `.github/workflows/`、`AGENTS.md` |
| [ADR-0003](adr/ADR-0003-settings-storage.md) | 决策 | 设置统一存 `settings` KV 表 + 类型化 `AppSettings` | accepted | `core/settings.rs`、`app/settings_store.rs` |
| [ADR-0004](adr/ADR-0004-tag-color-and-filter.md) | 决策 | 标签颜色派生与筛选语义 | accepted | `core/model.rs`、`core/repo.rs` |
| [ADR-0005](adr/ADR-0005-toast-notification.md) | 决策 | Windows 系统通知走 AUMID 注册 + notify-rust | accepted | `app/platform.rs`、`plugins/pomodoro/panel.rs` |
| [ADR-0006](adr/ADR-0006-docs-only-in-docs.md) | 决策 | 所有文档一律放 `docs/`，根目录不放 `.md` / `.html` | accepted | 全仓库 |
| [ADR-0007](adr/ADR-0007-workspace-dependencies.md) | 决策 | 依赖版本与特性统一在根 `Cargo.toml` 管理 | accepted | `Cargo.toml`、各 crate 清单 |
| [ADR-0008](adr/ADR-0008-layered-store-toasty.md) | 决策 | 显示层 / 读写层分离，读写层用 toasty + 独立 tokio runtime | accepted | `crates/store`、`crates/core` |
| [ADR-0009](adr/ADR-0009-task-recurrence-model.md) | 决策 | 循环任务数据模型：按需实例推进、`series_id` 与期次防重、仅本次模板快照、次数模式按完成日 | accepted | `core/src/repeat.rs`、`store/src/{entity,repo}.rs`、`app/view/dialogs.rs` |

## 根级文档（非 REQ/BUG/ADR）

| 文件 | 职责 |
|---|---|
| [overview.md](overview.md) | 项目概览：功能表、架构、构建与运行、导出格式 |
| [CHANGELOG.md](CHANGELOG.md) | 面向使用者的版本变更记录（Keep a Changelog 格式） |
| [AGENTS.md](AGENTS.md) | 给自动化代理与协作者的硬约束：命令白名单、文档义务 |
| [design/ui-spec.html](design/ui-spec.html) | 界面规范与可交互原型 |
| [README.md](README.md) | 本文件：项目门面 + 文档索引 |

这五个文件都在 `docs/` 下，不属于 `requirements/` `bugs/` `adr/` 三类的命名与 front matter 体系
（CI 只校验 `docs/*/*.md`），因此无需 `id` / `status` / `updated` 字段。

## 命名规则

| 类型 | 目录 | 文件名 | 序号 |
|---|---|---|---|
| 需求 | `requirements/` | `REQ-四位序号-短横线英文名.md` | 全局单调递增 |
| 缺陷 | `bugs/` | `BUG-四位序号-短横线英文名.md` | 全局单调递增 |
| 决策 | `adr/` | `ADR-四位序号-短横线英文名.md` | 全局单调递增 |
| 指南 | `guides/` | `主题.md` | 无序号 |

序号**不复用**。文件改名必须同步改 front matter 的 `id` 与本文索引表。

## Front matter 规范

每个文档开头必须是 YAML front matter，CI 会校验以下四个字段存在：

```yaml
---
id: REQ-0001
title: 标签系统（选择 / 管理 / 筛选 / 导出）
status: in-progress
updated: 2026-11-26
---
```

`status` 取值：
- 需求：`draft` / `accepted` / `in-progress` / `implemented` / `superseded`
- 缺陷：`open` / `investigating` / `fixed` / `wontfix`
- 决策：`proposed` / `accepted` / `superseded`

## 何时必须写什么

| 场景 | 必须新增 / 更新 |
|---|---|
| 新功能、行为变更 | `requirements/REQ-xxxx.md`（含验收标准 AC） |
| 缺陷修复 | `bugs/BUG-xxxx.md`（**必须**写「根因」与「回归测试」） |
| 引入依赖、跨模块技术选择 | `adr/ADR-xxxx.md` |
| 每次改动 | 本索引表对应行 + 文档 `updated` 字段 |

## 关联指南

- [构建与运行](guides/build-and-run.md)
- [CI 与 runner](guides/ci-and-runner.md)
- [发布检查清单](guides/release-checklist.md)
