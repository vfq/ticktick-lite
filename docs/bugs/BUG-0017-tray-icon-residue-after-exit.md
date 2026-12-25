---
id: BUG-0017
title: 点击退出后系统托盘残留图标，鼠标移过去才消失
status: fixed
updated: 2026-12-25
---

# BUG-0017 退出后托盘图标残留（幽灵图标）

## 1. 现象

每次点窗口右上角 `✕` 退出程序后，系统托盘（溢出面板 / 通知区域）里还留着 Toktok 的图标；
把鼠标移过去后图标才自动消失。真机检查 Explorer 托盘工具栏（`ToolbarWindow32`）可见：
进程退出后工具栏按钮数**没有减少**，该图标项的 `dwData`（`TRAYDATA`）里的 `hWnd` 已经
`IsWindow == FALSE`（所属进程已不存在），即 Explorer 留下了一个指向死窗口的悬空条目。

## 2. 根因

Windows 通知区域**不会**在进程退出时立即扫描清理该进程的托盘图标：如果进程退出前没有调用
`Shell_NotifyIconW(NIM_DELETE, ...)`，残留图标会留在原位，直到鼠标悬停到该区域触发 Explorer
重新校验图标归属，才会把死图标清掉（与用户描述的「鼠标移过去后自动清除」完全吻合）。

项目里 `tray-icon` crate 本身有正确的清理逻辑：`impl Drop for TrayIcon` 会同步调用
`remove_tray_icon`（内部 `Shell_NotifyIconW(NIM_DELETE)`）并 `DestroyWindow` 销毁托盘隐藏窗口。
问题出在**这个 `Drop` 根本没机会执行**：

1. `tray::spawn_tray` 把建好的 `TrayIcon` 移进一个 `cx.spawn(async move |cx| { let _tray = tray; loop { timer(80ms).await ... } }).detach()` 的前台轮询任务里保活。
2. 这个 `loop` 只有在轮询到自己收到托盘菜单 `退出` 事件时才会 `break`。
3. 用户点窗口 `✕` 走的是 `RootView` 的 `cx.quit()`：gpui-pre-windows 只是再 spawn 一个任务去 `PostQuitMessage(0)`；
   消息循环退出后调 `App::shutdown()`，它只清理窗口、`block_with_timeout` 等待 `on_app_quit` future，
   **不会同步取消并 drop 仍在 `loop` 里挂起等待定时器的 detach 任务**。随后 `main()` 返回进入 CRT 退出流程，
   `_tray` 随进程终止被操作系统直接回收内存，`TrayIcon::drop` 从未运行，`NIM_DELETE` 从未发出。

## 3. 修复

把 `TrayIcon` 的所有权从异步任务局部变量收回**主线程显式持有**，并在所有退出入口**先同步删图标再退出**：

| 位置 | 改动 |
|---|---|
| `crates/app/src/tray.rs` | 新增 `thread_local! static TRAY: RefCell<Option<TrayIcon>>` 在主线程持有 `TrayIcon`；`pub fn remove_tray_icon()` 用 `.take()` 取出并 drop（同步触发 `Shell_NotifyIconW(NIM_DELETE)` + `DestroyWindow`），**幂等**，重复调用安全 |
| `crates/app/src/tray.rs` | `spawn_tray` 注册 `cx.on_app_quit`：`gpui` 的 `App::shutdown` 收集 `quit_observers` 时先同步执行 `on_quit(cx)` 构造 future，因此在非 `async` 的闭包体内直接调 `remove_tray_icon()` 保证在 `cx.shutdown` 阶段同步执行；`.detach()` 保活订阅 |
| `crates/app/src/tray.rs` | 托盘菜单 `MENU_ID_QUIT` 分支：先 `remove_tray_icon()` 再 `cx.update(\|cx\| cx.quit())` 并 `break` |
| `crates/app/src/view/titlebar.rs` | 主窗 `✕`（`btn-close`）点击处理里先 `crate::tray::remove_tray_icon()` 再 `cx.quit()`，图标在用户点击的当下立即消失 |
| `crates/app/src/main.rs` | `app.run(...)` 返回后、`main()` 退出前再调一次 `tray::remove_tray_icon()` 兜底（幂等，覆盖不经 `on_app_quit` 的循环退出路径） |

行为不变的部分：点 `—`（最小化到托盘）**不删**托盘图标——进程仍在后台计时/驻留，左键点托盘图标或
托盘菜单「显示窗口」照常还原主窗。

注：`taskkill /F` 等外部强杀（`TerminateProcess`）属于用户态代码无法执行的情形，任何 Windows 程序都会
由 Explorer 按系统默认策略在鼠标悬停后清理；本 bug 针对的是**用户点击退出**的正常退出路径。

## 4. 回归测试

真机用跨进程读取系统托盘 `ToolbarWindow32` 的 `TB_BUTTONCOUNT` / `TB_GETBUTTON` 脚本量化验证
（统计按钮总数与 `hWnd` 已 `IsWindow == FALSE` 的幽灵条目数，全程不移动鼠标）：

- 修复前复现：溢出托盘基线 `ghosts=6`（此前多轮测试累计），启动实例后点 `✕` 退出，进程退出码为 0 的同一瞬间
  `ghosts` 从 6 变成 **7**，静置 1.5s 不动鼠标仍为 7；打开溢出面板把鼠标划过这些位置后 `ghosts` 归 0、
  按钮总数随之回落——精确复现用户现象，并顺带清空了历史残留的 6 个幽灵图标。
- 修复后（release 构建，PE Subsystem=2）：
  - **场景 A（点 `✕` 退出，连续两轮）**：启动后按钮总数 `15→16`（1 个 Toktok 托盘图标）→ 点 `✕` →
    进程 `rc=0` 退出后 **0.05s 内不移动鼠标**即检查：按钮总数立即回落 `16→15`，`ghosts` 保持 `0`。两轮全过。
  - **场景 B（`—` 收进托盘）**：主窗 `IsWindowVisible=False`、进程仍存活、托盘图标**仍在**、`ghosts=0`；
    左键点击托盘图标后主窗重新可见；再点 `✕` 退出后 `ghosts=0`、按钮总数回到 15。
  - **场景 C（托盘右键菜单 → 退出）**：真实右键点击托盘图标弹出 `#32768` 菜单，键盘选「退出」，
    进程 `rc=0` 退出后按钮总数立即回到 15、`ghosts=0`，溢出面板正常关闭。
