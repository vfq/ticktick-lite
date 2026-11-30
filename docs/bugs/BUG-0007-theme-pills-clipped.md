---
id: BUG-0007
title: 设置页「主题」三选一胶囊超出面板，深色被裁掉
status: fixed
severity: major
owner: vfq
created: 2026-11-30
updated: 2026-11-30
---

# BUG-0007 分段控件被左右两栏布局挤出面板

## 现象

打开设置 → 常规，「外观 / 主题」一行只有「跟随系统」「浅色」完整可见，
第三个「深色」被右侧窗口边缘裁掉，只剩半个字。同一行还有 476px 窗口里明显的
横向溢出。

## 根因

`setting_row` 是左右两栏布局：

```rust
div().flex().flex_row().items_center().justify_between().gap_3()
    .child(标题 + 说明)   // 说明文字很长，约 200px
    .child(control)      // 不收缩
```

开关（`Switch`）窄，塞得下；三个中文胶囊叠起来约 210px，加上左侧文字与间距
超过内容区宽度（476 − 104 导航 − 32 内边距 ≈ 340）。`flex_row` 默认
`flex_wrap: nowrap`，两个子项都不许收缩，于是整行溢出，右侧被容器裁掉。

## 修复

新增 `setting_row_stacked`：标题 + 说明占一行，控件整行铺在下面，只给「控件较宽」
的行用（目前只有主题）。没有靠 `flex_wrap` 兜底——折行后 `justify_between` 会把
控件丢到行首，还不如明确分层。

```rust
div().flex().flex_col().gap_2().py_2()
    .child(标题块.min_w_0())
    .child(control)
```

另外给 `theme_row` 自己加了 `.flex_wrap()`：窗口再窄时胶囊换行，而不是被切掉。
`setting_row` 的标题块也补了 `.min_w_0()`，长说明文字改为可收缩，避免同样的问题
在别的行复现。

## 回归验证

真机截图（476×608）：外观区改为「主题 / 说明文字」一行 + 「跟随系统 浅色 深色」
下一行，三个胶囊完整可见；选中态为强调蓝填充、白字。
