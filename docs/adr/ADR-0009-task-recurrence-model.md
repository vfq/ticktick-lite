---
id: ADR-0009
title: 循环任务的数据模型、实例推进与「仅本次」模板快照
status: accepted
created: 2026-12-28
updated: 2026-12-28
related: [REQ-0015, ADR-0008, REQ-0010, REQ-0004]
---

# ADR-0009 循环任务的数据模型与实例推进

## 背景

给任务增加循环执行能力（REQ-0015），参照 TickTick 规则。需要在「任务行如何表示一个循环」上做出长期稳定的架构选择，并同时满足：
- 每期完成历史、番茄钟专注归属与导出准确；
- 快速连点、异步回调下绝不重复派生下一期；
- 支持 TickTick 风格的「按到期时间 / 按完成日期」、结束条件以及「仅本次 / 所有循环」编辑（D6B）；
- 非破坏性迁移：老库平滑升级、导入导出 `format_version` 不升级也能前后兼容。

## 决策

### 1. 按需单实例推进（D1A），拒绝原地滚动与预生成未来多期

- 每条循环待办在库中只有**当期一条 `active` 任务行**；勾选完成时，在**同一个 `toasty` 事务**内：
  1. 把当期置为 `completed` 并写 `completed_at`（保留当期标题、标签与关联番茄钟会话）；
  2. 按规则计算并插入下一期新的 `active` 任务行（新 `id`、`completed_at = NULL`、`created_at = updated_at = now`）。
- **理由**：
  - 番茄钟统计（`focus_totals`）按 `task_id` 聚合，每期独立 `id` 让「上一期投入的时间」留在已完成期上，下一期从 0 累计；原地滚动会让番茄钟跨期累加，是错误口径。
  - 未完成计数只统计 `active` → 完成当期(-1) + 新下一期(+1)，清单未完成计数保持稳定；预生成未来多期会让清单计数严重虚高并给列表灌入大量未来项。
  - 导出 `export_vault` 只导出已完成任务 → 每期完成自然成为一条干净的导出记录，附带它自己的番茄钟。

### 2. 三个独立的标识与计数分工

| 概念 | 存放位置 | 作用与规则 |
|---|---|---|
| `series_id: Option<String>`（列，索引） | `tasks.series_id` | 同系列共享 UUID；新建循环或首次完成旧循环时分配；非循环或解除循环为 `NULL` |
| `occurrence_index: Option<i64>`（列） | `tasks.occurrence_index` | 期次序号，从 1 起；**完成或跳过都 +1**；用于事务内配对查重，配部分唯一索引 `(series_id, occurrence_index) WHERE series_id IS NOT NULL` 兜底防重 |
| `completed_count: u32`（JSON 字段） | `repeat_rule` JSON 内 | **只统计实际完成次数**；跳过不变；用于 `AfterCount` 结束条件判定与进度展示 |

完成操作的幂等由三层保证：事务内当期已 `completed` 则直接幂等返回；插入前按 `(series_id, occurrence_index)` 查已存在实例则复用；SQLite 部分唯一索引在数据库层拒绝重复。

### 3. 规则以 JSON 存单个可空列，不拆多列

- `RepeatRule` 各字段全部 `#[serde(default)]`，用 `serde_json` 序列化进 `tasks.repeat_rule TEXT NULL`（core 提供 `to_json` / `from_json`，`store` crate 无需直接依赖 `serde_json`）。
- **理由**：系统从不按 `weekdays` / `month_days` 等子字段做 SQL 过滤（所有日期推算都在 `core/repeat.rs` 纯函数完成），拆成十几列只会把迁移与 toasty 映射搞复杂，且未来加规则参数还要再迁移。单列 JSON + 全字段默认值天然满足 REQ-0010 式非破坏演进。

### 4. 「满 N 次结束」的日期按完成日偏移（D3B）

- 统一由 `RepeatRule::effective_basis()` 决定：`end` 为 `AfterCount` 时强制返回 `CompletionDate`（忽略 `basis=DueDate` 与固定周几/月号），否则返回 `basis`。
- 对应 TickTick 官方 FAQ「每月 1 号循环设 Ends After，3 号完成 → 下一次为下月 3 号」。日期计算与结束条件判定虽共用 `plan_next` 入口，但结束条件只读 `AfterCount` 计数或比较 `OnDate` 时间戳，职责单一、可在纯函数层完整单测。

### 5. 「仅本次」用规则内嵌模板快照实现，不加数据库列（D6B）

- 编辑循环任务保存时若有实质改动，弹出独立确认副窗口（初始居中浮于编辑器上方、owner 为编辑器所以不遮挡主窗列表，保留自由拖动与靠拢磁吸、不阻塞消息循环）：`取消 / 仅本次 / 所有循环`；表单无实质改动或普通任务不弹。
- `AllOccurrences`：当期字段与规则直接更新，清除模板覆盖快照，下一期直接克隆当期最新字段与规则（`anchor_ts` 对齐新截止日期）。
- `OnlyThis`：构造（或沿用已有的）`SeriesTemplate` 快照（原标题/备注/优先级/清单/标签 + 未覆盖的 `base_rule`（含原 `anchor_ts`）+ 原当期 `prev_due_ts`）存进当期 `repeat_rule.template`；当期展示写入用户修改后的值，但 `repeat_rule` 列保持非空（完成当期时仍触发系列推进）。
- 完成/跳过当期生成下一期时，`plan_next` 发现 `template.is_some()` → **字段、`base_rule`、`prev_due_ts` 全部从快照取**，并把下一期的 `template` 清为 `None`（覆盖只活一期），同时 `completed_count` 正常累加，保证系列进度计数连续。

### 6. 跳过、删除与取消完成的边界（D5A / D4A）

- **跳过本次**：事务内删除当期未完成实例（保留历史番茄钟会话与已完成历史，与现有 `delete_task` 一致）→ 按 `AdvanceKind::Skip` 生成下一期（`completed_count` 不变、`occurrence_index + 1`）。
- **终止循环**：复用现有 `delete_task` 删除当期且不生成下一期（单实例推进下「当期消失 = 没有后续触发源」），已完成历史不受影响。
- **取消完成（反勾）**：非循环任务直接恢复；循环系列检查所有比当期更晚的实例——仅当「恰好只有紧挨着的下一期且为 `active`」、无关联番茄钟会话、且用当期 `completed_at` 重算的 `plan_next` 与下一期现存字段/标签/规则/到期日**逐项相等**时，删除该下一期并恢复当期（`completed_count` 减 1）；否则返回 `BlockedByNextModified`，库内零改动并由 UI toast 告知。绝不使用秒级 `updated_at` 比较判断是否编辑过（同一秒内修改会漏判）。

### 7. 导入导出与跨版本兼容

- `ExportTask` 增加 `#[serde(default, skip_serializing_if = "Option::is_none")] repeat: Option<RepeatRule>`，`format_version` **保持 3**：非循环任务 JSON 不含 `repeat` 键；旧版读新 JSON 忽略未知字段；新版读旧文件缺省为 `None`。
- 导入的是已完成历史快照：写入 `repeat_rule` 供追溯，但强制 `series_id = NULL`、`occurrence_index = NULL`，**绝不派生循环待办**。

## 后果

- 已完成列表随循环期数自然增长（与 TickTick 一致；默认 `show_completed=false` 不占主列表视野）。
- 主列表排序仍为「优先级降序 + `created_at` 升序」，新生成的下一期出现在同优先级分组内，不额外修改排序规则。
- 所有日期推算集中在 `core/repeat.rs` 纯函数（37 个 core 测试覆盖），生命周期事务集中在 `repo`（20 个 store 集成测试覆盖，含真实 `0000` 迁移建老库升级与旧版 `MigrationSet` 对升级库 `apply` 的降级测试）。
