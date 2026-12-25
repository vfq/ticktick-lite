---
id: REQ-0012
title: 记忆主窗最后位置，重启后回到原位
status: done
updated: 2026-12-24
---

# REQ-0012 窗口位置持久化

## 1. 需求

关闭软件再打开后，主窗应停留在上次的位置，而不是每次都在屏幕正中。

## 2. 方案

### 2.1 存储

- 键 `ui.window_x` / `ui.window_y`（逻辑像素，左上角，可为负——多显示器在主屏左侧/上方）。
- 与 `AppSettings` **分开读写**：位置由窗口边界变化即时写入，若与整包设置共用
  `save_settings`，拖动窗口会覆盖其他设置、或未刷新的设置值覆盖位置。
  `Store::save_window_pos` 只 `upsert` 这两个键；`load_window_pos` 缺键 / 非法 / 超出
  ±100000 返回 `None`。

### 2.2 记录（何时写）

- `cx.observe_window_bounds` 监听移动 / 缩放：仅在 `platform::is_window_visible(window)`
  为真时记录（排除创建期与隐藏到托盘时的边界），位置相对上次变化才安排写入。
- 防抖 400ms：拖动过程中不断重置 `_bounds_save` 任务（旧任务被 drop 即取消），
  停稳后写一次库。
- 隐藏到托盘前立刻写一次；`cx.on_app_quit` 退出前再补写一次，防止防抖窗口期内退出丢位置。

### 2.3 恢复（何时用）

启动时 `main_window_bounds(saved, cx)`：

- 有保存位置，且窗口矩形与 `cx.displays()` 中某块显示器的 `visible_bounds()`（已排除任务栏）
  重叠至少 **80×40** → 按保存坐标恢复；
- 否则（首次启动 / 拔掉副屏 / 分辨率变小导致窗口完全或几乎不可见）→ `WindowBounds::centered`
  并 `log::warn!`。

### 2.4 创建期坐标校正（BUG-0013）

`WindowBounds::Windowed` 按保存的逻辑坐标恢复后，gpui-pre-windows 会把无标题栏窗口的
高度边框偏移均分到上下两边（实际是上 0 下 8），客户区原点因此每次比期望高 4px
（100% DPI），反复重启一路向上漂。主窗创建完成后、在 `window_handle.update` 闭包
**之外**调用 `platform::move_client_origin_to(hwnd, scale, x, y)`：用
`ClientToScreen` 实测客户区原点，与逻辑坐标 × `scale` 求差后 `SetWindowPos` 平移校正。


## 3. 验收

- [x] 拖动窗口到任意位置 → 退出（✕）→ 重开，窗口回到同一位置
- [x] 拖动后隐藏到托盘（—）→ 重开 / 托盘还原，位置保持
- [x] 保存的位置在副屏、副屏断开后启动：回落到主屏居中
- [x] 保存的位置超出任何显示器可见区域：回落到居中
- [x] 首次启动（无键）：居中
- [x] 保存窗口位置不影响 `AppSettings` 中的其他设置，反之亦然
- [x] 手改数据库为非法值（非数字 / 超大）：视为无保存位置，回落居中

## 4. 回归测试

- `crates/core/src/settings.rs`：`window_pos_roundtrip_and_rejects_garbage`
- `crates/store/tests/store_flow.rs`：`window_position_round_trips_without_touching_settings`
- 真机：见 [release-checklist](../guides/release-checklist.md) §4

## 5. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-12-24 | v1 | 窗口位置存取、边界观察防抖落库、启动可见性校验 |
| 2026-12-24 | v2 | 创建期按实测客户区原点校正（修复重启向上漂移，BUG-0013） |
