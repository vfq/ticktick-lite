---
id: BUG-0006
title: 在 Button 上叠 gpui 的 .hover() 导致点击即 panic（hover style already set）
status: fixed
severity: blocker
owner: vfq
created: 2026-11-30
updated: 2026-11-30
---

# BUG-0006 Button 上再叠 `.hover()` 会 panic

## 现象

点任务行打开编辑对话框，进程立刻退出：

```
thread 'main' panicked at gpui-pre-0.3.10/src/elements/div.rs:867:9: hover style already set
```

回溯里这一帧指向组件库：

```
15: InteractiveElement::hover<gpui_base::button::Button, ...>  at div.rs:867
16: gpui_component::button::button::impl$13::render             at button/button.rs:751
```

主窗本身渲染正常，只有**第一次把这段 UI 画出来**时才炸——所以启动、列表、
导出对话框都没事，唯独任务编辑器一打开就死。

## 根因

`Button::render` 内部无条件注册一次 hover 样式（组件库里带着注释说明这是刻意
为之：GPUI 只有在存在 hover 样式时才会刷新 hover 状态的缓存）：

```rust
// gpui-component-0.8.1/src/button/button.rs:749
.hover(|this| {
    // Always register the hover style: GPUI only refreshes the cached
    // hover state while one is present. ...
    ...
})
```

而 gpui 的 `InteractiveElement::hover` 对同一个 `Div` **只允许设置一次**，第二次
直接 `panic!("hover style already set")`。

任务编辑器的「选中的优先级胶囊」为了把自己染成优先级色，写了：

```rust
button.bg(color).text_color(white).hover(|s| s.bg(color)).border_color(color)
```

——`.hover()` 打在 `Button` 上，与组件内部那次撞车。`Button` 不是普通 `div`，
这个写法从一开始就不成立。

## 修复

改用组件库给的口子 `ButtonCustomVariant`，hover / active / 前景色一并配在变体里，
需要不透明的底再在实例上补 `.bg()`（实例样式最后 refine，优先级最高）：

```rust
let color = tx::priority_color(p);
let solid: Hsla = color.into();
button
    .custom(
        ButtonCustomVariant::new(cx)
            .color(solid)
            .foreground(rgb(0xFFFFFF).into())
            .hover(solid)
            .active(solid),
    )
    .bg(color)
    .text_color(rgb(0xFFFFFF))
    .border_color(color)
```

设置窗口里「主题」三选一胶囊的选中态（原本用 `primary()`，底色偏黑）也一并
换成同样的写法，改成强调蓝，与 `docs/design/ui-spec.html` 的「主色填充」一致。

## 排查要点

- 症状是「某块 UI 第一次渲染时整个进程消失」，日志里只有一行 panic，不看回溯
  很容易误判成数据库或线程问题
- `div.rs:867` 这条 panic 的触发者是**组件库内部**，栈帧 16 才是真凶所在文件
- 同类陷阱不止 `Button`：凡是组件库内部已经调过 `.hover()` 的组件（`Button`、
  `Checkbox`、`Switch`、`Tag` 的交互态等），都不能再从外面叠 `.hover()`

## 回归验证

- `cargo build -p toktok-app` 通过
- 真机点任务行 → 编辑对话框正常弹出，标题/备注/标签/截止日期/优先级/所属清单
  六组字段齐全，选中的「高」为实心红胶囊
- 点标签「内部」→ 已选区出现 `内部 ✕`；点「保存」→ 对话框关闭，列表该行多出
  标签 chip 且行高由 40 变 58
- 深浅色来回切两遍，截图与切换前逐像素一致（无残留）
