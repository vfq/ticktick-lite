---
id: REQ-0010
title: JSON 导入导出前后兼容（旧文件补默认值、未知字段忽略）
status: done
updated: 2026-12-24
---

# REQ-0010 导入导出前后兼容

## 1. 背景

用户要求：**每次更新不可引入破坏性更新**，要有完善的升级方案；导入导出可以作为迁移手段，
但必须保证旧版本文件导入新版本时缺少的字段自动补齐，新版本文件导入旧版本时也不至于直接失败。

现状：此前只有「导出 JSON」（仅已完成任务，`format_version: 3`），**没有导入入口**；
读取端不存在的字段直接报错，格式随版本演进时旧文件无法导入。

## 2. 契约（跨版本兼容规则）

1. **字段只增不改语义**：已有字段的名字与含义不随版本变化；新增字段一律带
   `#[serde(default)]`（或等价默认值函数），旧文件缺少时由默认值填充。
2. **读取端忽略未知字段**：不写 `deny_unknown_fields`；旧版本读到新版本多出来的字段
   直接跳过，不报错。`format_version` 高于当前（如 99）同样按已知字段尽力解析。
3. **类型容错**（读取端）：
   - `tags`：v1 的 `["名称"]` 与 v2+ 的 `[{name, color}]` 都接受；未知元素忽略；
     缺色或非法色按标签名派生（`tag_color_or_default`）。
   - 时间：RFC3339 字符串、Unix 秒、13 位毫秒、`YYYY-MM-DD`（本地零点）都接受；
     缺失 / 非法回落到导入时刻。
   - `priority`：大小写不敏感接受 `high/medium/mid/low`、数字、中文，
     未知值（如未来版本的 `urgent`）回落「无」，不导致导入失败。
   - 整段缺失（`vault` / `tags` / `pomodoros` / 任务数组）按默认值补齐。
4. **导入不破坏现有数据**：按任务 `id` 幂等——已存在的跳过并计入 `skipped`，
   重复导入同一文件不会翻倍；清单按名称匹配，不存在则新建；标签按名复用。

## 3. 实现

| 位置 | 改动 |
|---|---|
| `crates/core/src/export.rs` | DTO 全部 `Serialize + Deserialize` + 默认值；`ExportTag` 自定义反序列化兼容 v1 字符串 / v2+ 对象；`parse_ts` / `parse_priority` / `parse_export` 纯函数；`build_export` 写出 `format_version: 3` |
| `crates/store/src/repo.rs` | `import_export`：清单 / 标签 / 任务 / 番茄记录写入，返回 `ImportSummary`；番茄明细缺失但 `total_focus_secs > 0` 时合成一条完成记录 |
| `crates/store/src/lib.rs` | 透出 `Store::import_export` |
| `crates/app/src/view/mod.rs` | 工具条新增「导入 JSON」：选文件 → 后台解析导入 → toast 汇报导入 / 跳过数量 → 刷新；导入 / 导出对话框在 gpui 后台线程弹出（避免同步 rfd 重入事件循环，BUG-0014） |

`parse_export` 额外要求顶层必须是 JSON 对象：serde 默认允许把结构体从数组按位置反序列化
（`[]` 会被当成全默认文件），显式拒绝可避免把无关 JSON 静默导入成空清单。

> 导出仍保持「按清单导出已完成任务」的原语义，不改变 `format_version: 3` 结构；
> 导入端是超集，兼容 v1 / v2 / v3 及未来版本。

## 4. 验收

- [x] v1 文件（字符串标签、无优先级 / 番茄钟）可导入，缺字段由默认值补齐
- [x] v3 文件导出后原样导入：标题、备注、优先级、标签与颜色、专注时长一致
- [x] 未知字段（顶层 / 清单 / 任务 / 标签 / 番茄记录内）与未知 `priority` 不导致失败
- [x] 数字时间戳（秒 / 毫秒）与 RFC3339 都能解析
- [x] 重复导入同一文件：`imported = 0`、`skipped = N`，任务不翻倍
- [x] `[]` 或损坏 JSON 报错并 toast，不产生空清单
- [x] 主窗工具条有「导入 JSON」入口，完成后有 toast 反馈

## 5. 回归测试

- `crates/core/src/export.rs`：`parses_v1_string_tags_and_fills_defaults`、
  `ignores_unknown_fields_and_accepts_future_version`、`missing_whole_sections_are_filled`、
  `broken_json_is_an_error`、`timestamp_formats`、`priority_tolerates_known_and_unknown`、
  `roundtrip_keeps_structure`
- `crates/store/tests/store_flow.rs`：`import_export_restores_tasks_and_is_idempotent`、
  `import_fills_missing_fields_from_old_and_future_files`

## 6. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-12-24 | v1 | 新增导入入口；读取端容错反序列化与幂等导入 |
| 2026-12-24 | v2 | 导入/导出文件对话框改在后台线程弹出（BUG-0014） |
