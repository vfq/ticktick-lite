//! 持久化实体：与 `toktok_core` 的领域模型一一对应。
//!
//! 刻意**不声明** `#[has_many]` / `#[belongs_to]` 关系：
//!
//! - 声明关系会在结构体里塞进 `toasty::Deferred<_>` 字段，导致实体无法用字面量构造，
//!   也让 `Debug` / 序列化输出掺入框架类型；
//! - 本项目需要的级联语义（删清单连带删任务、删任务连带删标签关联）固定只有两条，
//!   在事务里显式删除比依赖框架的隐式行为更可预测、也更便于写测试。
//!
//! 因此这里只声明主键、索引与唯一约束；关系由 `repo` 模块的查询显式表达。

/// 清单。`Task.vault_id` 指向它，删除时需在事务里先删任务。
#[derive(Debug, toasty::Model)]
pub(crate) struct Vault {
    #[key]
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub sort_order: i64,
    pub created_at: i64,
}

/// 任务。`priority` 存 0..=3，`status` 存 `active` / `completed`。
#[derive(Debug, toasty::Model)]
pub(crate) struct Task {
    #[key]
    pub id: String,
    #[index]
    pub vault_id: String,
    pub title: String,
    pub note: Option<String>,
    pub priority: i64,
    pub status: String,
    pub due_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub sort_order: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// 循环规则 JSON（`RepeatRule`），非循环任务为 `NULL`（REQ-0015）
    pub repeat_rule: Option<String>,
    /// 循环系列 ID：同系列各期共享，非循环任务为 `NULL`
    #[index]
    pub series_id: Option<String>,
    /// 系列内期次序号（从 1 起，完成或跳过均推进）
    pub occurrence_index: Option<i64>,
}

/// 标签。`name` 唯一，重名插入会返回 `UNIQUE constraint failed`，由 repo 映射成用户可读文案。
#[derive(Debug, toasty::Model)]
pub(crate) struct Tag {
    #[key]
    pub id: String,
    #[unique]
    pub name: String,
    pub color: Option<String>,
}

/// 任务与标签的多对多中间表。复合主键，无额外列。
///
/// 注意：toasty 不会在删除任一端时自动清理这里（已实测），必须在事务里显式删。
#[derive(Debug, toasty::Model)]
pub(crate) struct TaskTag {
    #[key]
    pub task_id: String,
    #[key]
    pub tag_id: String,
}

/// 番茄钟记录。`kind` 存 `focus` / `short_break` / `long_break`。
#[derive(Debug, toasty::Model)]
pub(crate) struct PomodoroSession {
    #[key]
    pub id: String,
    #[index]
    pub task_id: Option<String>,
    pub kind: String,
    pub planned_secs: i64,
    pub actual_secs: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub finished: bool,
}

/// 设置键值对。值的解析（类型、钳制、默认值）在 `toktok_core::settings` 里。
#[derive(Debug, toasty::Model)]
pub(crate) struct Setting {
    #[key]
    pub key: String,
    pub value: String,
}
