---
id: BUG-0003
title: release 启动后主窗口不显示
status: fixed
severity: critical
owner: vfq
created: 2026-11-29
updated: 2026-11-29
affects: 0.1.0
related: [BUG-0001]
---

# BUG-0003 release 启动后主窗口不显示

## 1. 现象

`target/release/ticktick.exe` 双击启动后：

- 进程正常存活（`ticktick.exe`，约占 100 MB 内存、22 个线程），不崩溃、无控制台报错；
- 托盘图标出现；
- **但屏幕上没有窗口**，任务栏也没有条目。

首次在真机跑二进制时发现（此前各阶段只做 `cargo check`，没实际启动过）。

## 2. 复现

1. `cargo build --release -p ticktick-app`
2. 运行 `target/release/ticktick.exe`
3. 用 Win32 枚举该进程的顶层窗口：

```
hwnd=0x27506fc  class=Zed::Window  visible=False  rect=820,194 396x628
```

窗口对象**已创建**、尺寸位置都对（380×620 逻辑像素 → 396×628 物理像素），
`IsWindowVisible()` 返回 `False`，窗口样式 `0x04CF0000` 里没有 `WS_VISIBLE(0x10000000)`。

对照实验：从外部调用 `ShowWindow(hwnd, SW_SHOW)` 后立刻变为可见且渲染正常，
说明**创建/绘制链路没问题，只是没被显示**。

## 3. 根因

`gpui-pre-windows-0.3.10/src/window.rs:577-585`：

```rust
if params.show {
    let mut placement = placement;
    if !params.focus {
        placement.showCmd = SW_SHOWNOACTIVATE.0 as u32;
    }
    unsafe { SetWindowPlacement(hwnd, &placement)? };
}
```

其中 `placement` 来自 `retrieve_window_placement()`（同文件 `1578-1607`）：

```rust
let mut placement = WINDOWPLACEMENT { length: ..., ..Default::default() };
GetWindowPlacement(hwnd, &mut placement)?;   // 刚创建的窗口：showCmd = SW_HIDE (0)
// ...只覆盖 rcNormalPosition ...
Ok(placement)
```

`SetWindowPlacement` 会**同时应用 `showCmd`**，而这里读回来的 `showCmd` 是
`SW_HIDE`，所以"显示窗口"这一步实际执行的是"隐藏窗口"。

只有在 `params.focus == false` 时才被覆盖成 `SW_SHOWNOACTIVATE` 从而获得显示——
即"不抢焦点反而能显示"。本项目 `WindowOptions` 用默认 `focus: true`，正好踩中。

补充：`Window::activate_window()` 也救不回来，它内部走 `set_window_placement()`，
同样依赖那个 `showCmd`（同文件 `815-822`）。

## 4. 修复

在 `crates/app/src/main.rs` 创建主窗后显式补一次显示：

```rust
let (window_handle, _root) = gpui_kit::open_window(options, cx, move |window, cx| {
    cx.new(|cx| view::RootView::new(window, cx, db2, settings2))
})
.expect("无法创建主窗口");

// gpui-pre-windows 0.3.10 的 show=true 分支会 SetWindowPlacement(showCmd=SW_HIDE)，
// 窗口建好却不显示；显式 ShowWindow 兜住（BUG-0003）。
let _ = window_handle.update(cx, |_, window, _| platform::show_window(window));
```

`platform::show_window()` 内部是 `ShowWindow(hwnd, SW_SHOW)` + `SetForegroundWindow(hwnd)`，
与托盘「显示窗口」走同一条路径，行为一致、不引入新状态。

**没有选的做法**：把 `WindowOptions.focus` 设为 `false`。那能借 `SW_SHOWNOACTIVATE` 绕开，
但会改变焦点语义（启动后不聚焦输入框），属于用副作用换结果。

## 5. 回归测试

- [ ] `target/release/ticktick.exe` 双击启动后窗口立即出现且可交互
- [ ] 启动后窗口位于屏幕居中，尺寸 380×620
- [ ] 从托盘「隐藏 / 显示」一次，窗口能重新出现（不得因显式 show 变成不可隐藏）
- [ ] 设置窗口（另一条 `open_window` 路径）能正常显示——若它也复现，同样补 show
- [ ] `cargo check -p ticktick-app --no-default-features` 仍 0 警告（`platform` 在无插件时也被引用）

## 6. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-11-29 | v1 | 本地出 release 包时实测发现；定位到 `SetWindowPlacement` 的 `showCmd=SW_HIDE`，在 `main.rs` 补显式 `show_window`。待真机回归 §5。 |
