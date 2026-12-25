---
id: REQ-0013
title: 首页标签 pill 带 × 直接删除
status: done
updated: 2026-12-24
---

# REQ-0013 首页标签直接删除

## 1. 需求

标签维护除了在设置页面可调之外，首页（快速添加选择行的标签区）的每个标签要变成
「名称 + ×」的 span 组合，点 × 直接删除该标签。

## 2. 方案

快速添加选择行的标签 pill 由 `Tag::custom` 承载，内部拆成**两个兄弟热区**：

- **名称 span**（`id = quick-tag-<tag_id>`）：点按切换该标签的选中状态（与原来一致），
  完成后把焦点还给快速添加输入框；`min_w_0 + truncate`。
- **× span**（`id = quick-tag-del-<tag_id>`）：`flex_shrink_0`，悬停变警示色，
  点按调用 `RootView::delete_tag_now(tag_id, tag_name)`：
  1. 从 `filter_tags`（按 id）与 `quick_tags`（按名）里移除；
  2. `store.delete_tag(tag_id)`——只切断标签与任务的关联，任务本身保留；
  3. 成功 toast「已删除标签「x」」并 `notify_changed` 广播（主窗重拉快照、设置窗标签列表同步）；
     失败 toast 并 `reload` 回滚界面状态。
- 整个 pill 仍受 `.max_w(150)` 约束（见 [BUG-0012](../bugs/BUG-0012-tag-chip-overflows-viewport.md)）。

**为什么不把 `on_click` 挂在 Tag 上再 `stop_propagation`**：gpui 的点击事件会向祖先冒泡，
`cx.stop_propagation()` 在当前版本拦不住祖先的监听（[BUG-0008](../bugs/BUG-0008-row-click-opens-editor.md)）；
拆成两个互不嵌套的 span 热区，点 × 不会触发名称的选中切换。

设置窗口「标签」分区的新建 / 改名 / 改色 / 删除（二次确认）保持不变。

## 3. 验收

- [x] 首页标签区每个标签显示为「名称 ×」
- [x] 点名称：切换该标签的快速添加选中态（亮起 / 变灰），不影响其他标签
- [x] 点 ×：标签从首页、任务行、筛选条、设置窗标签列表消失；关联任务保留；toast 提示
- [x] 删除的标签当时处于选中 / 筛选状态：对应选择与筛选自动清除
- [x] 设置窗口里仍能新建 / 改名 / 改色 / 二次确认删除

## 4. 回归测试

- 真机：创建标签 → 首页出现带 × 的 pill → 点 × 删除 → 关联任务仍在且不再带该标签；
  设置窗标签列表同步消失
- 数据层：`crates/store/tests/store_flow.rs::tag_filter_is_or_semantics`、
  `deleting_task_keeps_other_links_intact` 覆盖删除标签只断关联

## 5. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-12-24 | v1 | 首页标签 pill 增加 × 热区，直接删除并同步各处状态 |
