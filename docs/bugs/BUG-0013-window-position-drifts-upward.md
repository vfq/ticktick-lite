---
id: BUG-0013
title: 窗口位置记忆后每次重启向上漂移 4px
status: fixed
updated: 2026-12-24
---

# BUG-0013 主窗重启后纵向漂移

## 1. 现象

REQ-0012 上线后，拖动主窗到任意位置 → 退出 → 重新打开，窗口虽然大致回到原位，
但**每次重启都比上次高 4 物理像素**（100% DPI 下）。反复重启会一路向上漂，
直到撞到屏幕上沿。

## 2. 根因

两层原因叠加：

1. **记录的是逻辑坐标**：`observe_window_bounds` 写回的是 `window.bounds().origin`
   （逻辑像素），启动时再按同一坐标以 `WindowBounds::Windowed` 复原，看似对称。
2. **gpui-pre-windows 的边框分配与实际不符**：`WindowBounds::Windowed` 创建窗口时，
   按 `height_offset / 2` 把无标题栏 `WS_THICKFRAME` 窗口的高度边框均分到上下两边；
   但实际窗口样式的偏移是「上 0、下 8」（100% DPI）。于是「逻辑 y = 客户区顶部」被
   当成外框顶部，恢复后客户区原点比期望高了 4px；下次再记录这个偏移后的值，
   形成每轮 -4px 的累积漂移。

## 3. 修复

在 `crates/app/src/platform.rs` 新增 `move_client_origin_to(hwnd, scale, x, y)`：

- 用 `ClientToScreen` 读当前**真实**客户区原点，用 `GetWindowRect` 取窗口外框；
- 目标物理坐标 = 保存的逻辑坐标 × 窗口自己的 `scale`；
- 两者求差后用 `SetWindowPos(SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)` 整体平移，
  不改变尺寸、不抢焦点。跨 DPI 显示器同样成立。

调用点在 `crates/app/src/main.rs`：创建主窗的 `window_handle.update` 闭包**返回之后**，
再取 `(hwnd, scale)` 调 `move_client_origin_to`。

> ⚠ 不能在 `window_handle.update` / `window.defer` 的闭包里调用：`SetWindowPos`
> 会同步派发 `WM_MOVE`，gpui 的边界观察者当场再借窗口，导致
> `RefCell already borrowed`（BorrowMutError）刷日志。

## 4. 回归测试

- 真机：拖动到非默认位置 → 退出 → 重启 3 次以上，每次重启后客户区屏幕坐标与上次一致
  （不再每轮 -4px）。
- 真机：隐藏到托盘（—）→ 托盘还原 / 重启，位置同样不漂移。
- `crates/core/src/settings.rs` `window_pos_roundtrip_and_rejects_garbage`、
  `crates/store/tests/store_flow.rs` `window_position_round_trips_without_touching_settings`
  继续通过（持久层未改，仅创建期坐标校正）。
