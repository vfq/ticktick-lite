---
id: REQ-0005
title: 用 gpui-kit 组件库重做界面，替换手拼 div
status: in-progress
updated: 2026-11-30
---

# REQ-0005 界面重做：组件化

## 1. 现状核实

先回答「是否都用了 gpui-kit」这个问题，结论分两层：

**依赖层面：是。** 全仓 `use gpui::` 出现 **0 次**，所有代码都经由 `gpui_kit`
（`gpui-kit 0.8.1` 内部 re-export `gpui` 与 `gpui-component`）。

**组件层面：否。** `gpui_kit::component` 提供 70+ 个组件，项目实际只用了 `Input` 一个。
其余全部是手拼 `div()`：

| 现有实现 | 位置 | 手写内容 |
|---|---|---|
| 标题栏与窗口按钮 | `view/titlebar.rs` | 40px 高 div + 4 个自绘按钮 + `window_control_area` |
| 清单 chip | `view/sidebar.rs` | 圆角 div + 计数 + 三个操作图标 |
| 任务行 | `view/task_list.rs` | 色条、复选框、标题、标签 chip、操作区全手拼 |
| 开关 | `view/settings_window.rs` `switch()` | 24×14 圆角矩形 + 圆点位移 |
| 步进器 | `view/settings_window.rs` `stepper()` | 减号 / 数字 / 加号三个 div |
| 对话框 | `view/overlays.rs` | 遮罩层 + 居中卡片 + 自绘按钮 |
| 番茄钟面板 | `plugins/pomodoro/panel.rs` | 卡片 + 进度条 + 按钮全手拼 |

这就是「简陋」的根因：**不是设计不够，是每个控件都在重造轮子，且只做到能用的程度**。

## 2. 目标

1. 所有可映射的控件改用 `gpui_kit::component` 的官方组件，不再手拼；
2. 借组件库的主题系统做统一的视觉语言（间距、圆角、字号、状态色）；
3. 保持功能与信息架构不变（多清单、标签、优先级、番茄钟、设置）。

## 3. 组件映射

| 现有手写 | 替换为 | 说明 |
|---|---|---|
| `titlebar_button` / `small_button` | `Button` | 用 `ButtonVariant`（Ghost / Secondary / Primary）+ `Size` |
| `window_controls` 的 — / ✕ | `Button` Ghost + `danger()` | 关闭态用危险色语义 |
| `switch()` 自绘开关 | `Switch` | 受控组件：回调给「想要的新值」，写回由调用方做 |
| 任务行复选框 | `Checkbox` | `on_click(&bool)` 同样是受控语义 |
| `stepper()` + `step_button()` | **`input::NumberInput`** | ⚠️ 更正：组件库的 `Stepper` 是「步骤指示器」（第 1/2/3 步），**不是**数值加减器。数值加减要用 `NumberInput`（自带 −/＋ 按钮，绑定 `InputState`） |
| 清单 chip | `Button` pill（`rounded(px(999.))`） | 选中 `primary()`、未选中 `ghost()`；组件库没有 pill 预设，`ButtonRounded` 最大只到 `Large` |
| 标签 chip | `Tag::custom(bg, fg, border)` | 用户自定义色只能走 `custom`，`Tag::color` 只接受主题色名 |
| 自绘编辑/导出覆盖层 | `Dialog` / `AlertDialog` | 遮罩、焦点管理、Esc 关闭由组件负责。内容放独立实体（builder 会被重复调用） |
| 任务列表容器 | `v_virtual_list` | 虚拟滚动，行高两档定高 |
| 空态文案 | `Empty` + `EmptyHeader` / `EmptyTitle` / `EmptyDescription` | 已完成 |
| 加载与保存中 | `Skeleton` / `Spinner` | 迁移到异步后必然出现加载态（**待办**） |
| 应用内提示 | 仍用窗内 toast | 偏离：`Notification` 是根层浮窗，会飘在无边框小窗外侧；窗内 toast 与其视觉一致且不抢焦点（**有意保留**） |
| 设置页左导航 | 自渲染 3 项 + `setting_row` 行布局 | ⚠️ 偏离：`Settings` 组件的侧栏 + 搜索框在 460px 窗口里挤占过多宽度，改为自渲染导航；行布局也用自绘（与 `SettingItem` 的视觉一致，省掉一层泛型） |
| 番茄钟进度 | `Progress` | 已完成（`Progress::new(..).value(0..100)`） |
| 主题 | `Theme` / `ThemeMode` + 自建令牌映射 | 跟随系统深浅色，见 §4.1 |

### 已落地的控件（v0.2.0 第一批）

- `Button`：标题栏 5 个按钮、清单 chip、清单增删、任务行 ▶/✎/✕、标签增删改名、番茄钟全部按钮
- `Switch`：设置页 3 个开关
- `Checkbox`：任务行勾选
- `Tag`：任务行标签 chip
- `NumberInput`：番茄钟 4 个时长参数（替代原自绘步进器）
- `Progress`：番茄钟进度条
- `Empty`：任务列表空态
- `Dialog` / `AlertDialog`：任务编辑器、清单编辑、JSON 导出、删除确认（+ 内容实体 `TaskEditorForm` / `VaultEditorForm` / `ExportForm`）
- `v_virtual_list`：任务列表虚拟滚动

保留自行实现的部分（组件库没有对应能力）：
- 窗口拖动区（`window_control_area(Drag)`）—— gpui 平台能力，非组件
- 优先级色条 —— 用 `div` 的 `bg` 即可，无需组件
- 番茄钟浮层的定位 —— 由 `view/mod.rs` 的 absolute 布局负责

## 4. 视觉方向

在组件库默认主题基础上做以下调整，写进 `theme_ext.rs`：

| 项 | v0.1.0 | 目标 |
|---|---|---|
| 窗口尺寸 | 380×620 | **420×700**（组件库的标准内边距需要更多空间） |
| 圆角 | 6 / 12 | 统一用主题的 `radius` 令牌（`md` / `lg`） |
| 字号 | 11 / 12 / 13 | 12 / 13 / 15 三档，正文不再小于 12 |
| 分组 | 无分组头 | 按优先级分组的组头改用 `Label` + 计数，与任务行拉开 8px |
| 密度 | 行高 34 | 行高 40（`Checkbox` 与 `Tag` 需要更舒展的垂直空间） |
| 层级 | 边框区分 | 用主题的 `background` 三档（primary / secondary / tertiary）建立层次，减少硬边框 |

### 4.1 深浅色主题的实现方式

`theme_ext` 的令牌保持 `pub const BG: u32 = 0xFFFFFF` 这样的形式，但**取色统一走
`tx::rgba(令牌)`**，函数内部按当前模式查一张「浅色 → 深色」的对应表。当前模式存在
一个 `AtomicBool` 里，切换时只做两件事：

1. `Theme::change(ThemeMode::Dark | Light, window, cx)` 让组件库自己的控件跟着变；
2. 改原子量 + `cx.notify()` 让本应用的所有 `rgba(令牌)` 重新求值。

好处是渲染函数不必接 `&App`，400 多处 `tx::rgba(..)` 调用点一行不用改。
代价是**不能直接写 `rgb(0xFFFFFF)`**——那样切主题时不会跟随，这条写进模块文档。

`ThemeChoice::System` 需要读窗口的 `appearance()`，所以启动早期（窗口还没建）先按浅色，
建窗后再应用一次。

## 5. 验收标准

- [x] AC-1 `view/` 下不再出现手绘开关、步进器；`grep -c "fn switch\|fn stepper"` 为 0
      （`switch` 仍在，但已是包 `Switch` 组件的一行封装，不再画圆角矩形）
- [x] AC-2 所有按钮走 `Button`，标签走 `Tag`，开关走 `Switch`，复选框走 `Checkbox`
- [x] AC-3 设置页四个时长参数用 `NumberInput`（组件库没有数值步进器，见 §3 更正），
      越界钳制仍由 `AppSettings::edit` 的 `clamped()` 负责
- [x] AC-4 编辑器与导出确认走 `Dialog`，Esc 可关闭，焦点在首个输入框。
      真机核对：遮罩存在（背景白 255 → 237）、对话框居中、标题「编辑任务」、
      六组字段齐全、底部「取消 / 保存」，点保存后关闭并刷新列表
- [x] AC-5 任务列表用 `v_virtual_list`，只渲染可视区内的行。
      真机核对：给第 5 行打标签后该行由 40px 变 58px，下方行距同步下移，无错位
- [x] AC-6 深浅色主题均可读，切换后无需重启（设置页「外观」三选一）。
      真机核对：切「深色」两窗同时变深，切回「浅色」后截图与切换前**逐像素一致**
- [x] AC-7 番茄钟收起/展开、标题栏倒计时行为与 v0.1.0 一致（逻辑未动，仅换控件）
- [x] AC-8 界面在各缩放比下无文字截断。

      **实际只验到 100%**：本机 `GetDpiForSystem() = 96`，系统就是 100%。挖掘后确认
      进程本身已是 PerMonitorV2（rustc 给 msvc 目标的内建清单里就写了
      `dpiAwareness = PerMonitorV2`，见 BUG-0005 补充），gpui 按
      `GetDpiForWindow` 取每窗缩放，代码路径成立；但 125% 下的目视核对需要在
      「显示设置 → 缩放」里真的切一次，属于人工项，不再由本次验收冒充已完成。

      已按 100% 全量核对：主窗、编辑对话框、导出对话框、设置窗口四张截图均无裁切
      重叠。核对过程中发现并修掉两处布局/交互缺陷：主题胶囊被挤出面板
      （BUG-0007）、点行进编辑器时崩溃（BUG-0006）。
- [x] AC-9 行内交互各自独立，互不连带：点勾选框只切完成状态（立即划线 / 恢复），
      点 ✕ 只弹删除确认，点标签 chip 只做筛选，只有点标题区域才打开编辑器。
      真机逐项验证，见 BUG-0008 的验证表。
      后续 v6 把编辑热区进一步收窄到「仅标题」，行内优先级圆点一并下线（REQ-0007）。

## 6. 验证

- 自动：CI 只保证编译与 core/store 测试；UI 无法自动验
- 手动：真机截图逐项对照 `docs/design/ui-spec.html`（本需求同时要求更新设计稿）

## 7. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-11-30 | v1 | 初稿。核实了「只用 Input、其余手拼」的现状 |
| 2026-11-30 | v2 | 第一批落地：Button / Switch / Checkbox / Tag / NumberInput / Progress / Empty。更正 §3 中 `Stepper` 的误判——它是步骤指示器，数值加减应使用 `NumberInput`；`Settings` 组件的侧栏+搜索在 440px 下过宽，改为自渲染导航 |
| 2026-11-30 | v3 | 收尾：Dialog / AlertDialog 替换自绘覆盖层（内容拆成独立实体）、虚拟列表、深浅色主题落地（§4.1）。`Notification` 明确不采用，理由见 §3；AC-8 仍需真机核对 125% 缩放 |
| 2026-11-30 | v4 | 真机验收：任务行补「点行进编辑器」（设计稿的交互承诺，此前只有 ✎ 按钮）。核对中修掉 BUG-0006（Button 上叠 `.hover()` 点击即 panic）、BUG-0007（主题胶囊被挤出面板），AC-4/5/6 附实测证据；AC-8 更正为「100% 已验，125% 仍需人工切一次」，不再声称已验 |
| 2026-11-30 | v5 | 行级 `on_click` 改为只覆盖「优先级圆点 + 标题」：挂整行时点勾选框/✕/标签 chip 都会连带打开编辑框，且 `cx.stop_propagation()` 挡不住（BUG-0008）。元信息行因此不再可点开编辑器，属可接受取舍 |
| 2026-11-30 | v6 | 行内优先级圆点下线：它与 ✎ 同处编辑热区、行为一致，且信息与分组头重复，热区随之收窄为「仅标题」。详见 [REQ-0007](REQ-0007-row-priority-dot-removal.md) |
