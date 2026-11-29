---
id: BUG-0004
title: 清单 chip 的标签与计数被竖着摞成圆形
status: fixed
severity: major
owner: vfq
created: 2026-11-29
updated: 2026-11-29
affects: 0.1.0
related: [BUG-0002]
---

# BUG-0004 清单 chip 的标签与计数被竖着摞成圆形

## 1. 现象

主窗顶部清单切换行里，每个 chip 被撑成一个近似**圆形**的胶囊：

- 「全部」两个字在第一行、计数 `2` 单独掉到第二行；
- chip 高度从 24px 涨到约 48px，超出 36px 的行高，把整行撑高；
- 选中态（蓝底蓝字）下尤其明显，看起来像两个叠起来的圆。

与 BUG-0002（chip 被压窄、文字溢出被遮挡）是同一处控件的两个不同层次的问题：
0002 修的是**宽度**（`flex_shrink`），0004 是**主轴方向**。

## 2. 复现

1. 启动应用，观察顶部「全部 / 默认（各带计数）」一行。
2. 用 5 倍放大截图确认：标签文字与计数不在同一行。

必现，与清单数量、窗口宽度无关。

## 3. 根因

`crates/app/src/view/sidebar.rs` 的 `vault_chip()` 里，chip 容器是裸 `div()`：

```rust
let mut chip = div()
    .id(id)
    .cursor_pointer()
    .flex_shrink_0()
    .px_2()
    .py_1()
    ...
    .child(div().text_xs().truncate().child(label.to_string()));

if let Some(count) = count {
    chip = chip.child(div().flex_shrink_0().text_xs().child(format!(" {count}")));
}
```

**gpui 的 `div()` 默认 `flex_direction` 是 `Column`**（不是 Web 的 `row`）。
于是两个 `.child()` 被纵向排列：标签一行、计数一行——正是截图里的圆形胶囊。

BUG-0002 的修复只加了 `flex_shrink_0()`，解决了"横向被压窄导致文字换行"，
但没有改变主轴方向，所以纵向排列的问题一直存在，直到真机首次运行才暴露。

## 4. 修复

显式声明横向主轴：

```rust
let mut chip = div()
    .id(id)
    .cursor_pointer()
    .flex()
    .flex_row()        // ← 关键
    .items_center()
    .gap_1()
    .flex_shrink_0()
    ...
```

`items_center` 让 12px 文字与计数在同一基线上垂直居中，`gap_1` 提供 4px 间距
（原先靠计数文案前导空格 `" {count}"` 撑开，现在两处都保留也不冲突）。

## 5. 回归测试

- [ ] chip 内「全部」与计数在同一行，chip 高度贴合 24px（行高 36px 内居中）
- [ ] 选中态与未选中态都单行
- [ ] 清单名很长时 chip 变宽而不是换行，超出部分由横向滚动承接（BUG-0002）
- [ ] 新建清单后新增 chip 仍是单行

## 6. 排查同类问题

gpui 默认纵向主轴是**易错点**，不只 chip。本节记录排查方法：

- 凡是「一行里放多个子元素」的容器，必须同时有 `.flex_row()`；
- 单 child 容器不受影响（纵向、横向结果一致）；
- 本仓库已逐文件核对：`titlebar.rs` / `task_list.rs` / `overlays.rs` /
  `panel.rs` / `settings_window.rs` 的横向容器均已显式 `flex_row`。

## 7. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-11-29 | v1 | 真机首次运行截图发现；`vault_chip` 补 `flex/flex_row/items_center/gap_1`。 |
