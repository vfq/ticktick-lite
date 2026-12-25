---
id: BUG-0014
title: 点击导入/导出 JSON 后日志被 RefCell already borrowed 刷屏
status: fixed
updated: 2026-12-24
---

# BUG-0014 文件对话框重入 gpui 事件循环

## 1. 现象

在首页点击「导入 JSON」后，日志被 `RefCell already borrowed`
（`gpui_pre_util::log_err` 输出）以毫秒级速度刷屏；文件对话框有时不弹出或
表现为卡住。导出流程走同一套同步 rfd 调用，存在同样风险。

## 2. 根因

`rfd::FileDialog::pick_file()` / `save_file()` 是**同步阻塞** API：Windows 后端在
**调用线程**里调 `IFileDialog::Show(owner)`，它自己建一个模态消息循环泵消息。

调用发生在 gpui 的点击回调里（`window.update` 内部，窗口的 `RefCell` 正处于可变
借用中）。对话框的消息循环重入 gpui 的窗口过程，新的消息同样尝试 `update` 窗口，
于是 `BorrowMutError` 被 `log_err` 反复打成 `RefCell already borrowed`。

## 3. 修复

**对话框一律放到 gpui 后台线程弹**，UI 线程照常泵事件；对话框 owner 用窗口的原生
句柄快照传过去，保持模态、不被主窗盖住：

| 位置 | 改动 |
|---|---|
| `crates/app/src/platform.rs` | 新增 `DialogParent`（存 `Win32WindowHandle`，实现 `HasWindowHandle + HasDisplayHandle`；`RawWindowHandle` 整体不是 `Send`，不能整个带过去）与 `dialog_parent(window) -> Option<DialogParent>` |
| `crates/app/src/view/mod.rs` | `export_vault` / `import_json` 改为 `cx.background_spawn(async move { ...rfd...set_parent... })` 拿到 `Task<Option<PathBuf>>`，再在既有 `submit` 的工作闭包里 `dialog.await`；取消（`None`）静默返回 |
| `crates/app/src/view/dialogs.rs` | `ExportForm::start_export` 与导出对话框的按钮把 `window` 透传给 `export_vault` |

`cx.background_spawn` 返回的 `Task` 只是完成通知，在 UI 侧 await 它不会阻塞 UI；
真正的阻塞（模态对话框）发生在后台线程。

## 4. 回归测试

- 真机：点击「导入 JSON」→ 弹出 `#32770` 文件对话框（标题「导入 JSON」、owner 为主窗）
  → 选中 v1 样例文件 → 导入成功：新清单「旧版清单」、2 条任务（其中一条合成 25m 专注
  记录）、标签「旧标签」（派生色）落库，主窗列表刷新；全程日志无 `RefCell already
  borrowed` / `BorrowMutError`。
- 真机：取消对话框（Esc / 取消按钮）无任何 DB 变更、无错误日志。
- 导出对话框走同一后台弹框路径，不再重入事件循环。
