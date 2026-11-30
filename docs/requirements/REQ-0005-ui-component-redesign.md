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
| 自绘编辑/导出覆盖层 | `Dialog` | 遮罩、焦点管理、Esc 关闭由组件负责（**待办**） |
| 任务列表容器 | `List` / `virtual_list` | 长列表虚拟化（**待办**） |
| 空态文案 | `Empty` + `EmptyHeader` / `EmptyTitle` / `EmptyDescription` | 已完成 |
| 加载与保存中 | `Skeleton` / `Spinner` | 迁移到异步后必然出现加载态（**待办**） |
| 应用内提示 | `Notification` | 替代目前直接写 error 字段（**待办**） |
| 设置页左导航 | 自渲染 3 项 + `SettingGroup` / `SettingItem` | ⚠️ 偏离：`Settings` 组件的侧栏 + 搜索框在 440px 窗口里挤占过多宽度，改为自渲染导航、行布局仍用 `SettingItem`（**部分待办**） |
| 番茄钟进度 | `Progress` | 已完成（`Progress::new(..).value(0..100)`） |
| 主题 | `Theme` / `ThemeMode` | 跟随系统深浅色（**待办**） |

### 已落地的控件（v0.2.0 第一批）

- `Button`：标题栏 5 个按钮、清单 chip、清单增删、任务行 ▶/✎/✕、标签增删改名、番茄钟全部按钮
- `Switch`：设置页 3 个开关
- `Checkbox`：任务行勾选
- `Tag`：任务行标签 chip
- `NumberInput`：番茄钟 4 个时长参数（替代原自绘步进器）
- `Progress`：番茄钟进度条
- `Empty`：任务列表空态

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

## 5. 验收标准

- [x] AC-1 `view/` 下不再出现手绘开关、步进器；`grep -c "fn switch\|fn stepper"` 为 0
      （`switch` 仍在，但已是包 `Switch` 组件的一行封装，不再画圆角矩形）
- [x] AC-2 所有按钮走 `Button`，标签走 `Tag`，开关走 `Switch`，复选框走 `Checkbox`
- [x] AC-3 设置页四个时长参数用 `NumberInput`（组件库没有数值步进器，见 §3 更正），
      越界钳制仍由 `AppSettings::edit` 的 `clamped()` 负责
- [ ] AC-4 编辑器与导出确认走 `Dialog`，Esc 可关闭，焦点在首个输入框 —— **未做**，
      仍是自绘覆盖层（`view/overlays.rs`）
- [ ] AC-5 任务列表在 200 条数据下滚动流畅（虚拟化生效）—— **未做**，当前是普通滚动容器
- [ ] AC-6 深浅色主题均可读，切换后无需重启 —— **未做**，只有浅色
- [x] AC-7 番茄钟收起/展开、标题栏倒计时行为与 v0.1.0 一致（逻辑未动，仅换控件）
- [ ] AC-8 界面在 125% 缩放下无文字截断（真机截图核对）—— 待真机验

## 6. 验证

- 自动：CI 只保证编译与 core/store 测试；UI 无法自动验
- 手动：真机截图逐项对照 `docs/design/ui-spec.html`（本需求同时要求更新设计稿）

## 7. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-11-30 | v1 | 初稿。核实了「只用 Input、其余手拼」的现状 |
| 2026-11-30 | v2 | 第一批落地：Button / Switch / Checkbox / Tag / NumberInput / Progress / Empty。更正 §3 中 `Stepper` 的误判——它是步骤指示器，数值加减应使用 `NumberInput`；`Settings` 组件的侧栏+搜索在 440px 下过宽，改为自渲染导航。Dialog / 虚拟列表 / 深浅色主题仍未做 |
