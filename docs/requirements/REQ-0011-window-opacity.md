---
id: REQ-0011
title: 主窗整体透明度，设置界面可调
status: done
updated: 2026-12-24
---

# REQ-0011 窗口透明度

## 1. 需求

整个主窗需要支持透明度，并可在设置界面调节；改动即时生效、无需重启。

## 2. 方案

- 设置键 `ui.opacity`（整数百分比，**50–100**，默认 **100** 不透明）。上限保证文字可读。
- 设置窗口「常规 → 窗口」新增「窗口透明度」：组件库 `Slider`（步长 1）+ 右侧百分比读数；
  拖动即写设置，`SettingsStore::edit` 统一 `clamp_opacity`。
- **怎么透明**：
  1. `platform::set_window_translucency(window, percent)` 在 `< 100` 时把窗口背景外观切到
     `WindowBackgroundAppearance::Transparent`（Windows 下 gpui 的 DirectComposition 交换链
     清屏 alpha 置 0），回到 100 时切回 `Opaque`。
  2. 主窗根元素按 `opacity / 100` 调 `.opacity(alpha)`，gpui 会把 alpha 乘到子树内所有图元上，
     于是整窗（含自绘标题栏、任务列表、浮层）一起透出桌面。
  3. 100% 时不给根元素叠 `opacity`、窗口保持 `Opaque`，保留亚像素文字渲染（透明模式下
     gpui 会退化为灰度抗锯齿）。
- 应用时机：`RootView::new` 启动时应用一次；设置订阅回调里只在「跨过 100% 边界」时切换
  DWM 合成属性，避免其他设置项改动引起无谓闪烁。
- 设置窗口本身保持不透明，只调节主窗；两只窗口共享同一个 `SettingsStore`，主窗订阅后即时响应。

## 3. 验收

- [x] 设置窗口「常规」有透明度滑杆，范围 50–100，显示当前百分比
- [x] 拖动滑杆主窗实时变透明 / 恢复，不需要重启
- [x] 重启后保持上次的透明度
- [x] 手改数据库越界值（如 10 或 200）读出来被钳制到 50 / 100
- [x] 100% 时窗口不透明，文字渲染与原行为一致
- [x] 设置窗口自身不跟随变透明

## 4. 回归测试

- `crates/core/src/settings.rs`：`opacity_defaults_clamps_and_roundtrips`、
  `clamps_out_of_range_values`、`roundtrip_through_pairs`
- `crates/store/tests/store_flow.rs`：`settings_round_trip`（含 opacity=70 落库再读出）
- 真机：见 [release-checklist](../guides/release-checklist.md) §4

## 5. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-12-24 | v1 | 新增 `ui.opacity` 设置、设置窗滑杆、透明背景 + 根元素 opacity |
