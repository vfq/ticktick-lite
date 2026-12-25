---
id: BUG-0011
title: 新建但未关联任务的标签，首页快速添加选不到
status: fixed
updated: 2026-12-24
---

# BUG-0011 无任务关联的标签在首页选不到

## 1. 现象

在设置窗口新建一个标签（还没有任何任务打上它），回到主窗的快速添加选择行，
「标签」一组里**看不到这个新标签**，也就无法在创建任务时直接选它。
但只要该标签被某条任务关联过（比如在任务编辑器里），首页就能看到。

## 2. 根因

**刷新通知缺失 + 主窗标签清单的来源不是「全部标签表」。**

- 数据层本身没问题：`load_snapshot` 的 `tags` 来自 `repo::list_tags`（全表），
  不过滤「有没有任务关联」；`Store::create_tag` 建完后新标签就在表里。
- 主窗的 `all_tags` 只由 `reload()` 从快照赋值，而 `reload()` 除了本窗自己的操作外，
  靠订阅 `SettingsStore` 发出的 `SettingsChanged` 事件触发。
- 设置窗口 `create_tag` 成功后只调用 `reload_tags(cx)` 刷新**设置窗自己的列表**，
  没有 `notify_changed` 广播。主窗收不到事件、`all_tags` 仍是旧快照，新标签就「不存在」。
- 而任务编辑器保存任务时会给任务 `ensure_tags` 并触发主窗 `reload`，
  所以「打上过任务的标签」下次能出现——这正是「无关联任务就选不到」的观感来源。

同类缺口：`set_tag_color`、`delete_tag` 成功后也只刷了设置窗自身（`commit_rename` 已有广播），
在设置窗改色 / 删除标签后主窗 chip 颜色和列表不会立刻更新。

## 3. 修复

`crates/app/src/view/settings_window.rs`：

- `create_tag` 成功：`this.settings.update(cx, |store, cx| store.notify_changed(cx))`
- `set_tag_color` 成功：同上
- `delete_tag` 成功：同上

`notify_changed` 广播 `SettingsChanged` → 主窗订阅回调 `reload(cx)` 重拉快照更新 `all_tags`
（设置窗自身也刷新一次标签列表，重复拉取无副作用）。首页快速添加的标签循环本来就遍历
`all_tags`，因此新标签立即出现、可点选。

## 4. 回归测试

- 数据层：`crates/store/tests/store_flow.rs::snapshot_includes_tags_without_tasks`——
  `create_tag("孤立标签")` 后 `load_snapshot` 的 `tags` 必须包含它（证明不是查询过滤问题）。
- 真机：
  1. 设置 → 标签 → 新建「孤立」→ 关闭设置窗；
  2. 主窗快速添加选择行的「标签」组出现「孤立」；
  3. 点选「孤立」→ 输入标题回车 → 新任务带「孤立」标签且标签筛选可筛到它；
  4. 设置窗改「孤立」颜色 / 删除「孤立」→ 主窗 chip 颜色 / 列表立即同步。
