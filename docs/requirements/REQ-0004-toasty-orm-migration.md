---
id: REQ-0004
title: 数据层迁移到 toasty ORM，不再手写 SQL
status: accepted
updated: 2026-11-30
---

# REQ-0004 数据层迁移到 toasty ORM

## 1. 背景

现有数据层（`crates/core/src/db.rs` + `repo.rs`，约 800 行）是手写 SQL：
自建 `schema_meta` 版本表、手写 `CREATE TABLE`/`CREATE INDEX`、手写迁移函数
`migrate_to_v2`、手写 `EXISTS` 子查询做标签过滤。

问题：
- 表结构与 Rust 结构体两处维护，字段改名要同时改 DDL 与 `row.get()` 的索引
- 迁移靠手写版本号分支，加一个字段就要写一段 `if v < N`
- 复杂查询（标签 OR 过滤）以字符串 SQL 形式存在，编译器无法校验

## 2. 目标

**所有 SQLite 访问经 `toasty` ORM 完成，代码中不出现任何 SQL 字符串。**

允许的例外（需在 ADR 记录理由）：
- 框架自身生成的迁移 SQL 文件（由 `toasty-cli` 生成，只读）
- 启动时的 `PRAGMA`（若 toasty 未暴露对应配置）

## 3. 方案

采用 [ADR-0008](../adr/ADR-0008-layered-store-toasty.md) 的分层：新增 `crates/store`，
`Db` 与 tokio runtime 留在读写层线程内，显示层通过命令通道访问。

### 3.1 模型映射

| 现有表 | toasty 模型 | 主键 | 关键约束 |
|---|---|---|---|
| `vaults` | `Vault` | `id: String`（UUID v7） | `#[unique] name` |
| `tasks` | `Task` | `id: String` | `#[index] vault_id`、`#[belongs_to] vault` |
| `tags` | `Tag` | `id: String` | `#[unique] name` |
| `task_tags` | `TaskTag` | 复合 `(task_id, tag_id)` | 无（多对多中间表） |
| `pomodoro_sessions` | `PomodoroSession` | `id: String` | `#[index] task_id`、`#[belongs_to] task` |
| `settings` | `Setting` | `key: String` | 值为字符串，由 `AppSettings` 解析 |

`priority` / `status` / `kind` 等枚举在库中以字符串存（保持可读性与人工排查能力），
在 Rust 侧用 `from_db_str` 转换。

### 3.2 查询改写

| 现有 SQL 写法 | toasty 写法 |
|---|---|
| `WHERE vault_id = ?1 AND status = ?2` | `Task::filter(f.vault_id().eq(&id)).filter(f.status().eq("active"))` |
| `ORDER BY priority DESC, created_at ASC` | `.order_by((f.priority().desc(), f.created_at().asc()))` |
| 标签 OR 过滤（`EXISTS` 子查询） | 先查 `TaskTag::filter(f.tag_id().in_list(ids))` 得 task_ids，再 `Task::filter(f.id().in_list(ids))` |
| `INSERT` | `toasty::create!(Task { .. }).exec(&mut db)` |
| `UPDATE` | `task.update().field(v).exec(&mut db)` |

标签 OR 过滤从「一条带 EXISTS 的 SQL」变成两次查询。中间结果集是 id 列表，
在本地规模（单用户待办）下开销可忽略；换来的是类型安全与零 SQL 字符串。

### 3.3 迁移

用 `toasty-cli` 生成增量迁移，`embed_migrations!` 嵌进二进制，启动时
`MIGRATIONS.apply(&db).await`。迁移文件提交进仓库（`migrations/`）。

### 3.4 数据兼容

**破坏性变更**：v0.1.0 的 `schema_meta` 体系与 toasty 的 `__toasty_migrations` 不兼容。
启动时若检测到旧库（存在 `schema_meta` 但无 `__toasty_migrations`）：

- 把旧库重命名为 `data.v1.bak`（保留现场，不删），
- 新建空库并 push migrations，
- 在应用内提示「旧数据已备份至 xxx，未自动迁移」。

不写自动迁移逻辑：v0.1.0 只发布过一次、用户即开发者本人，
一次性迁移工具的维护成本高于手工导出/导入。

## 4. 验收标准

- [ ] AC-1 全仓 `grep -rn "SELECT \|INSERT \|UPDATE \|DELETE FROM " crates/ plugins/` 无命中（迁移 SQL 文件除外）
- [ ] AC-2 六张表由 `#[derive(Model)]` 定义，`db.push_schema()` 或 migration 能建出等价结构
- [ ] AC-3 创建/更新/删除任务、清单、标签、番茄记录全部可用，行为与 v0.1.0 一致
- [ ] AC-4 标签 OR 过滤结果与旧实现一致（同一组数据比对）
- [ ] AC-5 删除清单级联删除其任务；删除任务时**显式**清理 `task_tags`（spike 已证实 toasty 不自动清理）
- [ ] AC-6 标签重名返回 `Error::Conflict("标签「x」已存在")`，不是原始 `UNIQUE constraint failed`
- [ ] AC-7 设置读写经 `Setting` 模型，`AppSettings` 的钳制与默认值逻辑保留
- [ ] AC-8 导出 JSON `format_version` 升到 3（`app` 字段改为 `toktok`）
- [ ] AC-9 `crates/store` 的测试用 `#[tokio::test]` 直连临时库，不依赖 gpui，全部通过
- [ ] AC-10 旧库检测到后改名备份，应用正常启动且界面提示可见

## 5. 验证

- 自动：CI `test (store)` —— 新增 job，对临时 SQLite 跑完整 CRUD 与过滤用例
- 手动：真机建数据 → 关闭 → 重启 → 数据仍在；用 v0.1.0 的库启动 → 出现备份提示

## 6. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-11-30 | v1 | 初稿。基于 toasty 0.11 的实测结果（见 ADR-0008「实测依据」） |
