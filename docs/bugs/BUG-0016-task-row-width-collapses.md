---
id: BUG-0016
title: 已有任务的灰色外框没有横向占满视口宽度
status: fixed
updated: 2026-12-25
---

# BUG-0016 任务行宽度收缩成内容宽

## 1. 现象

任务列表里已有任务的卡片/外框（hover 底色与行框）宽度只有标题 + 行内按钮的内容宽
（约 250px，窗口视口宽 420px），右侧空出一大截，不够美观。用户反馈之前已经提过一次但没修好。

## 2. 根因

`task_list.rs` 用的是 `gpui-base` 的 `v_virtual_list`。看它的 `VirtualList::prepaint`
（`gpui-base-0.8.1/src/virtual_list.rs`）：

1. 它不是把所有行放进一个普通的 `flex_col` 父容器里走正常流式布局，而是**对每一行单独调用**
   `item.layout_as_root(AvailableSpace::Definite(content_width), AvailableSpace::Definite(row_h))`，
   再按 `item_origin` 手动 `prepaint_at`。
2. 在 Taffy 的 **root 节点**布局里，`width: auto`（不声明宽度）的节点不会触发父容器的
   `align_items: stretch` 拉伸，而是按 `max-content`（内容最大宽度）计算，再被 `available_space` 截断。
3. 之前的修复只在外层父容器（`render_main` / 列表外层）加了宽度或 `flex_1`，行根节点自己仍是
   `width: auto`，所以宽度依旧等于「勾选框 + 标题 + ▶ ✎ ✕」的内容宽度。外层加宽传不到
   `layout_as_root` 的根节点上——这就是「之前提过但没修正」的原因。

## 3. 修复

`crates/app/src/view/task_list.rs`：

- `render_task_row` 返回的行根 `Stateful<Div>` 显式加 `.w_full()`：在 `layout_as_root` 里
  百分比宽度会相对 `AvailableSpace::Definite(content_width)` 解析为整个视口宽。
- `render_group_header` 分组头根 `Div` 同样加 `.w_full()`，保证组头背景/悬停也占满一行。

行内部的标题区本来就带 `.flex_1().min_w_0()`，行撑满后标题剩余空间自然把右侧 `▶ ✎ ✕` 推到最右边。

## 4. 回归测试

- 真机截图：短标题任务（如「x波段雷达选址报告书」）的整行 hover 灰色背景、行内容器从视口最左延伸到最右，
  操作按钮 `▶ ✎ ✕` 靠右对齐；不同长度标题的行宽度一致。
- 真机：窗口宽度不变、切换清单筛选后各行仍满宽，无横向滚动条溢出。
