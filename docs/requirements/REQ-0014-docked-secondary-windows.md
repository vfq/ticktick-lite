---
id: REQ-0014
title: 副窗口与主窗自动横向并排、自由拖动与磁吸吸附
status: done
updated: 2026-12-25
---

# REQ-0014 副窗口横向并排与磁吸模式

## 1. 原始需求

> 1. 设置页面目前为独立悬浮框，我需要它默认与主窗口横向并排，同时根据主窗口位置，自动计算是左并排还是右并排，也要保留可拖动的能力，在人手动拖动完后再手动向主窗口靠拢复原时提供一个隐式的吸附能力，保证靠齐时默认对齐并排；
> 2. 除了设置页面外，其他例如编辑任务详情等需要额外打开窗体的交互都统一按上述的方式来实现，都采用吸附窗口的模式。

## 2. 范围与交互定义

所有「额外打开的窗体」统一采用**独立 gpui 窗口 + 并排磁吸模式**：

| 窗口 | 打开入口 | 默认尺寸（逻辑 px） | 可调尺寸 | 窗口标题（Win32） |
|---|---|---|---|---|
| 设置 | 标题栏 ⚙（`settings_window::open_or_focus`） | 460×600 | 可调（最小高 420） | `设置 - Toktok` |
| 编辑 / 新建任务 | 任务行标题 / `✎`（`dialogs::open_task_editor`） | 420×575 | 可调（最小高 420） | `编辑任务 - Toktok` / `新建任务 - Toktok` |
| 新建 / 重命名清单 | 清单栏 `＋` / `✎`（`dialogs::open_vault_editor`） | 360×180 | 固定 | `新建清单 - Toktok` / `重命名清单 - Toktok` |
| 导出已完成任务选项 | 工具条「导出 JSON」（`dialogs::open_export`） | 420×240 | 固定 | `导出已完成任务 - Toktok` |
| 删除任务 / 删除清单确认 | 任务行 `✕` / 清单栏 `✕`（`dialogs::confirm_delete_*`） | 380×190 | 固定 | `删除任务 - Toktok` / `删除清单 - Toktok` |

**不再使用的旧形态**：编辑任务、清单编辑、导出选项、删除确认以前是主窗内部的
`window.open_dialog` / `open_alert_dialog` 遮罩弹层，本需求把它们全部改为独立可拖动窗口。

行为规则：

1. **初始并排方向（按主窗位置自动算）**：在 `main_client_rect`（主窗实测客户区）所在显示器的可见工作区
   `visible` 内，计算左右剩余空间：`right_room = visible.right - main.right`，`left_room = main.x - visible.x`。
   - 右侧放得下副窗宽 → **右并排**（`x = main.right`）；
   - 右侧放不下、左侧放得下 → **左并排**（`x = main.x - win_w`）；
   - 两侧都放不下 → 放更宽一侧，并把目标位置夹回可见工作区。
   - 纵向统一 `y = main.y`（顶边对齐），超高则夹回可见区底部内。目标位置用 Win32 `ClientToScreen` 实测，
     保证两个窗口客户区**零缝隙贴合、顶边像素级对齐**（不受 `gpui-pre-windows` 边框偏移均分影响，BUG-0013 同源问题）。
2. **自由拖动**：保留自绘标题栏 `window_control_area(WindowControlArea::Drag)`（走系统 `WM_NCHITTEST → HTCAPTION`），
   鼠标按住左键拖动期间**绝不**执行吸附或跟随移动，不抢光标。拖动到远处（距并排目标 > 12px 松手后也超出
   磁吸阈值 36px）窗口就停在用户放下的位置。
3. **靠拢隐式磁吸**：拖动松开左键后，位置连续 2 次轮询（轮询间隔 100ms，即稳定约 200ms）未变，且当前位置距
   左并排或右并排目标在 `SNAP_X ≤ 36px`、`SNAP_Y ≤ 64px` 内 → 自动平移到精确并排目标 `(target_x, main.y)`。
   若被屏幕边缘夹回的目标会与主窗横向重叠（窄屏边缘假目标），`snap_candidate` 跳过该侧不吸。
4. **吸附态跟随与脱开（迟滞）**：
   - 初始并排打开即为已吸附状态（`docked = Some(side)`）。吸附状态下主窗被拖动，副窗自动跟随平移，保持
     左/右并排贴合。
   - 用户按住左键把副窗拉离当前并排目标超过 `DETACH_THRESHOLD = 12px` → 立即脱开（`docked = None`）。
     12px（脱开）< 36px（重新吸附）构成迟滞，避免边界抖动。
5. **Z 序、置顶与关闭**：
   - 副窗以 `WindowKind::Normal` + `titlebar: None` 创建（无系统标题栏、不禁用主窗），调用
     `window.set_window_title` 写入 Win32 标题方便任务栏 / Alt+Tab 区分，自绘 34px 标题栏（拖动区 + 右侧 `✕`）。
   - 调 `SetWindowLongPtrW(GWLP_HWNDPARENT, main_hwnd)` 把副窗设为**主窗的 owner 从属窗**：Win32 保证
     owned 窗口在 Z 序上始终高于 owner，不需全局置顶也不会掉到主窗后面；主窗置顶（`ui.topmost`）开启时副窗同步置顶。
   - 主窗隐藏到托盘（`—`）：先关闭全部副窗口再隐藏主窗（沿用 REQ-0002 AC-7 的理由：托盘入口只召回主窗，
     不留孤儿副窗）。退出主程序（`✕` → `cx.quit()`）所有窗口随之退出。
   - 同类窗口只保留一个（`RootView` 分槽位持有 `AnyWindowHandle`）：重复点击编辑同一/另一任务等入口时先关旧窗再开新窗；
     设置窗已开则 `activate_window()` 提到前台，不强行拉回并排位置（尊重用户已拖好的位置）。
   - 表单窗支持 `Esc` 关闭与「取消」按钮；「保存」校验失败留在本窗口显示错误，成功发起保存后关闭本窗并刷新主窗。
6. **rfd 文件对话框 owner 固定为主窗**：导出选项窗口点击「选择位置并导出」后立即关闭副窗；若文件保存框仍用
   副窗 HWND 当 owner 会在对话框打开期间失去 owner。改为 `RootView::main_dialog_parent`（启动时捕获主窗
   `DialogParent`），导入与导出 rfd 都挂在主窗下（沿用 BUG-0014 后台线程弹框，不刷屏 `RefCell`）。

## 3. 技术结构

| 层 | 文件 | 职责 |
|---|---|---|
| 纯几何 + 状态机（无 gpui/Win32） | `crates/core/src/dock.rs` | `Rect` / `DockSide` / `choose_side` / `side_by_side_pos` / `initial_dock_pos` / `snap_candidate` / `DockMachine::tick`；6 个单元测试随 `toktok-core` 在 CI 跑 |
| Win32 辅助 | `crates/app/src/platform.rs` | `client_rect_logical`（`ClientToScreen`+`GetClientRect`）、`left_button_down`（`GetAsyncKeyState(VK_LBUTTON)`，新增 `windows` crate feature `Win32_UI_Input_KeyboardAndMouse`）、`set_window_owner`（`GWLP_HWNDPARENT`）、`move_client_origin_to` 增加 `IsWindow` 守卫 |
| 副窗底座 | `crates/app/src/view/dock.rs` | `DockedSpec`、`secondary_header`（通用拖动标题栏）、`open_docked`（建窗、主题、显式显示、owner、初始精确落位、启动轮询）、`attach_docking`（100ms 轮询驱动 `DockMachine`） |
| 接入 | `settings_window.rs` / `dialogs.rs` / `mod.rs` | 设置窗走 `open_docked`；表单与确认窗改为 5 个独立窗口根视图，复用原表单状态与保存逻辑 |

### 关键坑（实现期已踩并解决）

1. **打开副窗时不能调 `main_handle.update(...)` 读主窗坐标**：调用入口都在主窗按钮点击回调里，主窗窗口与
   根视图 `RefCell` 已借出，`main_handle.update` 会返回 `Err`；若静默 `.ok()` 当成 `None` 走「屏幕居中 + 默认右
   吸附」兜底，就会把副窗放到错误方向再被吸附器拉到贴边错位位置（实测落在 `x=1460` 压住主窗）。
   修法：由调用方把主窗 `&Window` 直接传进 `open_docked` / `open_or_focus`，在 `&Window` 上直接 `hwnd_of` +
   `client_rect_logical` 读坐标，完全不借 `RefCell`。
2. **`SetWindowPos` / 改 owner 必须在 `window.update` / 点击闭包外**：`open_docked` 的首次 owner 设置与精确
   落位放到前台 `cx.spawn` 一次性任务里执行（同 BUG-0013）；`attach_docking` 的轮询本身就在前台 spawn 的
   定时器任务里，且所有 `.update` 读取闭包结束返回后才调 `move_client_origin_to`。
3. **轮询任务生命周期**：`attach_docking` 返回的 `Task` 直接 `.detach()`，循环内用
   `own_handle.update` 判活，副窗关闭后 `update` 返回 `Err` 循环自然退出，无泄漏任务、不需要每个视图存字段。
4. **表单输入实体必须在副窗的 `build` 闭包里创建**：`InputState::new(window, cx)` 要用副窗的 `window`；
   首帧焦点通过 `focus_handle.focus(window, cx)` 在副窗内设置，避免抢到主窗或落空。

## 4. 验收标准与真机验证结果

- [x] 主窗贴屏幕右边缘（客户区 `x=1500, w=420`，屏幕宽 1920）时打开设置 → 设置窗自动左并排，
      客户区精确落在 `(1040, 273)`（`1500 - 460`）、`y=273` 与主窗顶边齐平，截图无缝贴合。
- [x] 主窗拖到屏幕左侧（客户区 `x=80, y=180`）再打开设置 → 自动选**右并排**，精确落在 `(500, 180)`（`80 + 420`）。
- [x] 设置窗自由拖动：拖远至 `(490, 353)` 松手后保持不动，不被强拉回主窗。
- [x] 靠拢磁吸：把设置窗拖到 `(1058, 300)`（距左目标偏 `+18, +27`）松手，约 200ms 后自动精确吸回 `(1040, 273)`。
- [x] 吸附跟随：吸附状态下把主窗从 `(1500, 273)` 拖到 `(800, 353)`，设置窗自动跟随到 `(340, 353)`（`800 - 460`）。
- [x] 任务编辑窗（编辑已有任务）默认在右侧并排 `(500, 180)` 打开，575 高度下 6 个字段与「所属清单」chip 完整显示；
      拖远（包括拖到主窗上方重叠区）不吸回，拖回右侧附近自动吸到 `(500, 180)`，`Esc` 可关闭。
- [x] 删除确认窗在 `(500, 180)` 右侧并排弹出，点「删除」成功删任务并关闭窗口、DB 同步删除；点「取消」/ `Esc` 不删数据。
- [x] 导出已完成任务窗、新建清单窗均在 `(500, 180)` 右侧并排弹出，控件完整无裁切；导出发起后文件保存框挂主窗 owner。
- [x] `core` 23 个单测全过（含 6 个新增 dock 几何/状态机测试）。
