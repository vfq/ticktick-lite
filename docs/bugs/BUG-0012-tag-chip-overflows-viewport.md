---
id: BUG-0012
title: 标签 chip 过长时超出视口宽度
status: fixed
updated: 2026-12-24
---

# BUG-0012 任务标签 chip 撑出视口

## 1. 现象

标签名较长时，标签 chip（胶囊）会按文字内容无限伸展，宽度不受窗口约束：
首页快速添加的标签 pill、任务行元信息行的标签、标签筛选条、任务编辑器里的标签选择
都可能把一行撑出视口，出现横向截断或把右侧其它元素挤出可见区域。

## 2. 根因

这些 chip 都只设了内容自适应（`flex_shrink_0` 或默认不收缩），没有最大宽度，
内部文字也没有 `min_w_0 + truncate`：

- 首页选择行：`Tag` 内部是 `flex` 容器，子节点只有纯文本，父级不设上限时宽度 = 文字宽度。
- 任务行元信息行：外层 `div` 是 `flex_shrink_0`，整行虽 `overflow_hidden`，
  但单个 chip 自身仍可宽过视口，把后面的截止日期 / `+N` 顶掉。
- 筛选条 chip 与编辑器 `tag_picker` chip 同样只有 padding，没有宽度上限。

## 3. 修复

统一规则：**每个 chip 有限最大宽度 + 允许收缩 + 名称文本截断**。

| 位置 | 文件 | 约束 |
|---|---|---|
| 首页标签 pill | `app/view/mod.rs` `render_quick_picker` | `Tag` 加 `min_w_0 + max_w(150) + flex_shrink_1`，名称 span `min_w_0 + truncate`，× 保持 `flex_shrink_0` |
| 标签筛选条 | `app/view/mod.rs` `render_filter_bar` | chip 改 `min_w_0 + max_w(180) + flex_shrink_1`，内层 `truncate` |
| 任务行元信息 | `app/view/task_list.rs` | 外层 `min_w_0 + max_w(120) + flex_shrink_1`，`Tag` 与其文本内层均 `min_w_0`，文本 `truncate` |
| 编辑器标签多选 | `app/view/dialogs.rs` `tag_picker` | `Tag` 加 `min_w_0 + max_w(180)`，内层文本 `truncate` |
| 设置窗标签列表 | `app/view/settings_window.rs` | 名称已有 `flex_1 + min_w_0 + truncate`；删除确认文案补 `min_w_0 + truncate` |

`truncate` 需要放在可收缩的 flex 子项上才有意义，因此外层 / 内层成对加 `min_w_0`。

## 4. 回归测试

- 真机：新建 30 字以上的长标签，分别检查
  1. 首页快速添加选择行：pill 不超过 150px、名称省略号、× 仍可点；
  2. 勾选该标签的任务：行内 chip 不超过 120px、不把截止日期 / `+N` 顶出；
  3. 点 chip 进入筛选：筛选条 chip 不超过 180px、不撑出窗口；
  4. 打开任务编辑器：已选 / 可选标签 chip 不超宽；
  5. 设置窗标签列表：长名称截断、编辑 / 删除按钮保持可见。
- 现有交互回归：点 × 仍只删除不清空其它标签（BUG-0008 的兄弟热区方案不受影响）。
