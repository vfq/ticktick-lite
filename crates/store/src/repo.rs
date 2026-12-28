//! 全部持久化操作。**这是代码中唯一与 toasty 查询构造器打交道的地方**。
//!
//! 每个函数都接收 `&mut toasty::Db`，由 `Store` 在自己的 tokio runtime 上调用。
//! 返回值一律是 `toktok_core` 的领域类型，toasty 的实体不出这个模块。

use std::collections::{HashMap, HashSet};

use toasty::Executor;
use toktok_core::export::{ExportFile, parse_priority, parse_ts};
use toktok_core::model::{
    PomodoroKind, PomodoroSession, Priority, Tag, Task, TaskStatus, Vault, new_id, now_ts,
    tag_color_or_default,
};
use toktok_core::repeat::{
    AdvanceKind, EditScope, InstancePayload, NextPlan, RepeatRule, apply_edit_rule, plan_next,
    today_end_of_day_ts,
};
use toktok_core::settings::{parse_window_pos, window_pos_pairs};
use toktok_core::{Error, Result};

use crate::entity;

// ---------------------------------------------------------------------------
// 错误映射
// ---------------------------------------------------------------------------

/// 把驱动错误翻译成领域错误。
///
/// 唯一约束是最需要翻译的一类：直接把 `UNIQUE constraint failed: tags.name`
/// 抛给用户毫无意义，调用方要的是「标签「x」已存在」这种可读文案。
fn db_err(e: toasty::Error) -> Error {
    let msg = e.to_string();
    if msg.contains("UNIQUE constraint failed") {
        return Error::Conflict(msg);
    }
    Error::Db(msg)
}

fn unique_err(e: toasty::Error, readable: impl FnOnce() -> String) -> Error {
    let msg = e.to_string();
    if msg.contains("UNIQUE constraint failed") {
        Error::Conflict(readable())
    } else {
        Error::Db(msg)
    }
}

// ---------------------------------------------------------------------------
// 实体 → 领域模型
// ---------------------------------------------------------------------------

impl From<entity::Vault> for Vault {
    fn from(r: entity::Vault) -> Self {
        Self {
            id: r.id,
            name: r.name,
            color: r.color,
            sort_order: r.sort_order,
            created_at: r.created_at,
        }
    }
}

impl From<entity::Tag> for Tag {
    fn from(r: entity::Tag) -> Self {
        Self {
            id: r.id,
            name: r.name,
            color: r.color,
        }
    }
}

impl From<entity::Task> for Task {
    fn from(r: entity::Task) -> Self {
        Self {
            id: r.id,
            vault_id: r.vault_id,
            title: r.title,
            note: r.note,
            priority: Priority::from_i64(r.priority),
            status: TaskStatus::from_db_str(&r.status),
            due_at: r.due_at,
            completed_at: r.completed_at,
            sort_order: r.sort_order,
            created_at: r.created_at,
            updated_at: r.updated_at,
            tags: Vec::new(),
            repeat_rule: r.repeat_rule.as_deref().and_then(RepeatRule::from_json),
            series_id: r.series_id,
            occurrence_index: r.occurrence_index,
        }
    }
}

impl From<entity::PomodoroSession> for PomodoroSession {
    fn from(r: entity::PomodoroSession) -> Self {
        Self {
            id: r.id,
            task_id: r.task_id,
            kind: PomodoroKind::from_db_str(&r.kind),
            planned_secs: r.planned_secs,
            actual_secs: r.actual_secs,
            started_at: r.started_at,
            ended_at: r.ended_at,
            finished: r.finished,
        }
    }
}

// ---------------------------------------------------------------------------
// 清单
// ---------------------------------------------------------------------------

pub(crate) async fn create_vault(
    db: &mut toasty::Db,
    name: &str,
    color: Option<&str>,
) -> Result<Vault> {
    let row = toasty::create!(entity::Vault {
        id: new_id(),
        name: name.trim().to_string(),
        color: color.map(str::to_string),
        sort_order: 0,
        created_at: now_ts(),
    })
    .exec(db)
    .await
    .map_err(|e| unique_err(e, || format!("清单「{}」已存在", name.trim())))?;
    Ok(row.into())
}

pub(crate) async fn list_vaults(db: &mut toasty::Db) -> Result<Vec<Vault>> {
    let rows = entity::Vault::all()
        .order_by(entity::Vault::fields().sort_order().asc())
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub(crate) async fn get_vault(db: &mut toasty::Db, id: &str) -> Result<Vault> {
    let rows = entity::Vault::filter(entity::Vault::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    rows.into_iter()
        .next()
        .map(Into::into)
        .ok_or_else(|| Error::NotFound(format!("清单 {id}")))
}

pub(crate) async fn rename_vault(db: &mut toasty::Db, id: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Other("清单名不能为空".into()));
    }
    let rows = entity::Vault::filter(entity::Vault::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("清单 {id}")));
    };
    row.update()
        .name(name.to_string())
        .exec(db)
        .await
        .map_err(|e| unique_err(e, || format!("清单「{name}」已存在")))?;
    Ok(())
}

/// 删除清单：先清掉它名下的任务、任务的标签关联、任务的番茄记录，再删清单本身。
///
/// 全部在一个事务里——中途失败会整体回滚，不会留下「清单没了但任务还在」的孤儿数据。
pub(crate) async fn delete_vault(db: &mut toasty::Db, id: &str) -> Result<()> {
    let task_ids = task_ids_of_vault(db, id).await?;

    let mut tx = db.transaction().await.map_err(db_err)?;
    if !task_ids.is_empty() {
        entity::TaskTag::filter(
            entity::TaskTag::fields()
                .task_id()
                .in_list(task_ids.clone()),
        )
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
        entity::PomodoroSession::filter(
            entity::PomodoroSession::fields()
                .task_id()
                .in_list(task_ids.clone()),
        )
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    }
    entity::Task::filter(entity::Task::fields().vault_id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    entity::Vault::filter(entity::Vault::fields().id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

async fn task_ids_of_vault(db: &mut toasty::Db, vault_id: &str) -> Result<Vec<String>> {
    let rows = entity::Task::filter(entity::Task::fields().vault_id().eq(vault_id))
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(|t| t.id).collect())
}

/// 每个清单的「进行中」任务数。
pub(crate) async fn active_counts_by_vault(db: &mut toasty::Db) -> Result<HashMap<String, i64>> {
    let rows = entity::Task::filter(entity::Task::fields().status().eq("active"))
        .exec(db)
        .await
        .map_err(db_err)?;
    let mut out: HashMap<String, i64> = HashMap::new();
    for t in rows {
        *out.entry(t.vault_id).or_insert(0) += 1;
    }
    Ok(out)
}

pub(crate) async fn total_active_count(db: &mut toasty::Db) -> Result<i64> {
    let rows = entity::Task::filter(entity::Task::fields().status().eq("active"))
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(rows.len() as i64)
}

// ---------------------------------------------------------------------------
// 任务
// ---------------------------------------------------------------------------

/// 新建任务的入参。与 `toktok_core` 无关，只在读写层的边界出现。
pub struct NewTask {
    pub vault_id: String,
    pub title: String,
    pub note: Option<String>,
    pub priority: Priority,
    pub due_at: Option<i64>,
    pub tag_names: Vec<String>,
    pub repeat_rule: Option<RepeatRule>,
}

/// 查询条件。`tag_ids` 之间是 **OR** 语义：命中任一标签即入选。
#[derive(Default, Clone)]
pub struct TaskFilter {
    pub vault_id: Option<String>,
    pub status: Option<TaskStatus>,
    pub tag_ids: Vec<String>,
}

pub(crate) async fn create_task(db: &mut toasty::Db, input: NewTask) -> Result<Task> {
    let title = input.title.trim().to_string();
    if title.is_empty() {
        return Err(Error::Other("任务标题不能为空".into()));
    }

    let ts = now_ts();
    let mut due_at = input.due_at;
    // 开启循环必须有到期日：未填截止日期时自动取今天 23:59:59（REQ-0015）
    let repeat_rule = input.repeat_rule.map(|r| {
        if due_at.is_none() {
            due_at = Some(today_end_of_day_ts(ts));
        }
        let anchor = due_at.unwrap_or(ts);
        let mut norm = r.normalized(anchor);
        norm.anchor_ts = anchor;
        norm.completed_count = 0;
        norm
    });
    let rule_str = repeat_rule.as_ref().and_then(RepeatRule::to_json);
    let (series_id, occ) = if rule_str.is_some() {
        (Some(new_id()), Some(1i64))
    } else {
        (None, None)
    };

    let mut tx = db.transaction().await.map_err(db_err)?;
    let tag_ids = ensure_tags_on(&mut tx, &input.tag_names).await?;
    let id = new_id();
    toasty::create!(entity::Task {
        id: id.clone(),
        vault_id: input.vault_id,
        title,
        note: input.note,
        priority: input.priority.as_i64(),
        status: TaskStatus::Active.as_str().to_string(),
        due_at,
        completed_at: None,
        sort_order: 0,
        created_at: ts,
        updated_at: ts,
        repeat_rule: rule_str,
        series_id,
        occurrence_index: occ,
    })
    .exec(&mut tx)
    .await
    .map_err(db_err)?;
    insert_task_tags_on(&mut tx, &id, &tag_ids).await?;
    let task = get_task_on(&mut tx, &id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(task)
}

pub(crate) async fn get_task(db: &mut toasty::Db, id: &str) -> Result<Task> {
    get_task_on(db, id).await
}

async fn get_task_on(db: &mut dyn Executor, id: &str) -> Result<Task> {
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    let mut task: Task = row.into();
    let mut map = tags_for_tasks_on(db, std::slice::from_ref(&task.id)).await?;
    task.tags = map.remove(&task.id).unwrap_or_default();
    Ok(task)
}

/// 列出任务：按优先级降序、同级按创建时间升序。
pub(crate) async fn list_tasks(db: &mut toasty::Db, filter: &TaskFilter) -> Result<Vec<Task>> {
    // 先按标签收窄，得到候选 id 集合；空集合直接返回，避免生成 `IN ()`
    let allowed_ids: Option<Vec<String>> = if filter.tag_ids.is_empty() {
        None
    } else {
        let links = entity::TaskTag::filter(
            entity::TaskTag::fields()
                .tag_id()
                .in_list(filter.tag_ids.clone()),
        )
        .exec(db)
        .await
        .map_err(db_err)?;
        let ids: Vec<String> = links
            .into_iter()
            .map(|l| l.task_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Some(ids)
    };

    let mut q = entity::Task::all();
    if let Some(vault_id) = &filter.vault_id {
        q = q.filter(entity::Task::fields().vault_id().eq(vault_id));
    }
    if let Some(status) = filter.status {
        q = q.filter(entity::Task::fields().status().eq(status.as_str()));
    }
    if let Some(ids) = allowed_ids {
        q = q.filter(entity::Task::fields().id().in_list(ids));
    }

    let rows = q
        .order_by((
            entity::Task::fields().priority().desc(),
            entity::Task::fields().created_at().asc(),
        ))
        .exec(db)
        .await
        .map_err(db_err)?;

    let mut tasks: Vec<Task> = rows.into_iter().map(Into::into).collect();
    let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
    let mut tag_map = tags_for_tasks_on(db, &ids).await?;
    for t in &mut tasks {
        t.tags = tag_map.remove(&t.id).unwrap_or_default();
    }
    Ok(tasks)
}

/// 编辑任务全字段（含标签整体替换）。
pub struct TaskEdit {
    pub title: String,
    pub note: Option<String>,
    pub priority: Priority,
    pub due_at: Option<i64>,
    pub vault_id: String,
    pub tag_names: Vec<String>,
    pub repeat_rule: Option<RepeatRule>,
}

pub(crate) async fn update_task(db: &mut toasty::Db, id: &str, edit: TaskEdit) -> Result<Task> {
    update_task_scoped(db, id, edit, EditScope::AllOccurrences).await
}

/// 按作用范围编辑任务（D6B：仅本次 / 后续所有循环），单事务原子提交。
pub(crate) async fn update_task_scoped(
    db: &mut toasty::Db,
    id: &str,
    edit: TaskEdit,
    scope: EditScope,
) -> Result<Task> {
    let title = edit.title.trim().to_string();
    if title.is_empty() {
        return Err(Error::Other("任务标题不能为空".into()));
    }

    let mut tx = db.transaction().await.map_err(db_err)?;
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };

    let ts = now_ts();
    let orig_rule = row.repeat_rule.as_deref().and_then(RepeatRule::from_json);
    let orig_due = row.due_at;
    let mut tag_map = tags_for_tasks_on(&mut tx, &[id.to_string()]).await?;
    let orig_tag_names = tag_map
        .remove(id)
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.name)
        .collect::<Vec<_>>();
    let orig_payload = InstancePayload {
        title: row.title.clone(),
        note: row.note.clone(),
        priority: Priority::from_i64(row.priority),
        vault_id: row.vault_id.clone(),
        tag_names: orig_tag_names,
    };
    let orig_due_ts = orig_due.unwrap_or(ts);

    let mut new_due = edit.due_at;
    let rule_to_store = if scope == EditScope::OnlyThis && orig_rule.is_some() {
        // 仅本次：保持当期规则非空（以便完成当期时仍触发系列推进并走模板还原）
        if new_due.is_none() {
            new_due = Some(ts.max(orig_due_ts));
        }
        apply_edit_rule(
            orig_rule.as_ref(),
            &orig_payload,
            orig_due_ts,
            edit.repeat_rule,
            new_due.unwrap_or(ts),
            EditScope::OnlyThis,
        )
    } else {
        let r = edit.repeat_rule.map(|r| {
            if new_due.is_none() {
                new_due = Some(today_end_of_day_ts(ts));
            }
            let anchor = new_due.unwrap_or(ts);
            let mut norm = r.normalized(anchor);
            norm.anchor_ts = anchor;
            norm.completed_count = orig_rule.as_ref().map(|o| o.completed_count).unwrap_or(0);
            norm
        });
        r
    };

    let rule_str = rule_to_store.as_ref().and_then(RepeatRule::to_json);
    let (series_id, occ) = if rule_str.is_some() {
        (
            row.series_id.clone().or_else(|| Some(new_id())),
            row.occurrence_index.or(Some(1)),
        )
    } else {
        (None, None)
    };

    let tag_ids = ensure_tags_on(&mut tx, &edit.tag_names).await?;
    row.update()
        .title(title)
        .note(edit.note)
        .priority(edit.priority.as_i64())
        .due_at(new_due)
        .vault_id(edit.vault_id)
        .repeat_rule(rule_str)
        .series_id(series_id)
        .occurrence_index(occ)
        .updated_at(ts)
        .exec(&mut tx)
        .await
        .map_err(db_err)?;

    set_task_tags_on(&mut tx, id, &tag_ids).await?;
    let task = get_task_on(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(task)
}

pub(crate) async fn set_task_status(
    db: &mut toasty::Db,
    id: &str,
    status: TaskStatus,
) -> Result<()> {
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    let completed_at = match status {
        TaskStatus::Completed => Some(now_ts()),
        TaskStatus::Active => None,
    };
    row.update()
        .status(status.as_str().to_string())
        .completed_at(completed_at)
        .updated_at(now_ts())
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// 勾选完成任务的结果（REQ-0015）。
#[derive(Debug, Clone)]
pub struct CompleteOutcome {
    /// 本次是否真正执行了完成（已完成任务的重复勾选幂等返回 `false`，绝不重复派生下一期）
    pub changed: bool,
    /// 新生成的下一期待办（非循环任务或循环已结束时为 `None`）
    pub next: Option<Task>,
    /// 本次完成后循环是否结束（规则到期或满 N 次）
    pub series_finished: bool,
}

/// 取消完成任务的结果（D4A：仅在下一期未改动且无专注记录时自动撤回下一期）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UncompleteOutcome {
    /// 已恢复为进行中（包括非循环任务与普通取消）
    Uncompleted,
    /// 下一期已被编辑或已有专注记录，拒绝强行撤回，库内数据未改动
    BlockedByNextModified,
}

async fn payload_of_row(db: &mut dyn Executor, row: &entity::Task) -> Result<InstancePayload> {
    let mut map = tags_for_tasks_on(db, std::slice::from_ref(&row.id)).await?;
    let tags = map.remove(&row.id).unwrap_or_default();
    Ok(InstancePayload {
        title: row.title.clone(),
        note: row.note.clone(),
        priority: Priority::from_i64(row.priority),
        vault_id: row.vault_id.clone(),
        tag_names: tags.into_iter().map(|t| t.name).collect(),
    })
}

async fn insert_next_instance_on(
    db: &mut dyn Executor,
    plan: &NextPlan,
    series_id: &str,
    occ: i64,
    sort_order: i64,
    now: i64,
) -> Result<Task> {
    let id = new_id();
    let tag_ids = ensure_tags_on(db, &plan.payload.tag_names).await?;
    toasty::create!(entity::Task {
        id: id.clone(),
        vault_id: plan.payload.vault_id.clone(),
        title: plan.payload.title.clone(),
        note: plan.payload.note.clone(),
        priority: plan.payload.priority.as_i64(),
        status: TaskStatus::Active.as_str().to_string(),
        due_at: Some(plan.due_ts),
        completed_at: None,
        sort_order,
        created_at: now,
        updated_at: now,
        repeat_rule: plan.rule.to_json(),
        series_id: Some(series_id.to_string()),
        occurrence_index: Some(occ),
    })
    .exec(db)
    .await
    .map_err(db_err)?;
    insert_task_tags_on(db, &id, &tag_ids).await?;
    get_task_on(db, &id).await
}

/// 完成循环任务：归档当期并克隆生成下一期（D1A），单事务执行，幂等防重。
pub(crate) async fn complete_task(db: &mut toasty::Db, id: &str) -> Result<CompleteOutcome> {
    let mut tx = db.transaction().await.map_err(db_err)?;
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    if row.status == TaskStatus::Completed.as_str() {
        tx.rollback().await.map_err(db_err)?;
        return Ok(CompleteOutcome {
            changed: false,
            next: None,
            series_finished: false,
        });
    }

    let ts = now_ts();
    let rule = row.repeat_rule.as_deref().and_then(RepeatRule::from_json);
    let cur_occ = row.occurrence_index.unwrap_or(1);
    let series_id = if rule.is_some() {
        Some(row.series_id.clone().unwrap_or_else(new_id))
    } else {
        None
    };

    row.update()
        .status(TaskStatus::Completed.as_str().to_string())
        .completed_at(Some(ts))
        .series_id(series_id.clone())
        .occurrence_index(if series_id.is_some() {
            Some(cur_occ)
        } else {
            None
        })
        .updated_at(ts)
        .exec(&mut tx)
        .await
        .map_err(db_err)?;

    let Some(rule) = rule else {
        tx.commit().await.map_err(db_err)?;
        return Ok(CompleteOutcome {
            changed: true,
            next: None,
            series_finished: false,
        });
    };
    let payload = payload_of_row(&mut tx, &row).await?;
    let cur_due_ts = row.due_at.unwrap_or(ts);
    let plan = plan_next(&rule, &payload, cur_due_ts, ts, AdvanceKind::Complete);
    match plan {
        None => {
            tx.commit().await.map_err(db_err)?;
            Ok(CompleteOutcome {
                changed: true,
                next: None,
                series_finished: true,
            })
        }
        Some(plan) => {
            let sid = series_id.unwrap_or_else(new_id);
            let next_occ = cur_occ + 1;
            // 双保险：事务内再查一次该期次是否已存在（配合数据库部分唯一索引兜底）
            let existing = entity::Task::filter(entity::Task::fields().series_id().eq(sid.clone()))
                .filter(entity::Task::fields().occurrence_index().eq(next_occ))
                .exec(&mut tx)
                .await
                .map_err(db_err)?;
            let next_task = match existing.into_iter().next() {
                Some(r) => {
                    let mut t: Task = r.into();
                    let mut m = tags_for_tasks_on(&mut tx, std::slice::from_ref(&t.id)).await?;
                    t.tags = m.remove(&t.id).unwrap_or_default();
                    t
                }
                None => {
                    insert_next_instance_on(&mut tx, &plan, &sid, next_occ, row.sort_order, ts)
                        .await?
                }
            };
            tx.commit().await.map_err(db_err)?;
            Ok(CompleteOutcome {
                changed: true,
                next: Some(next_task),
                series_finished: false,
            })
        }
    }
}

/// 取消完成（D4A）：非循环任务直接恢复；循环系列下一期未改动且无专注记录则一并撤回。
pub(crate) async fn uncomplete_task(db: &mut toasty::Db, id: &str) -> Result<UncompleteOutcome> {
    let mut tx = db.transaction().await.map_err(db_err)?;
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    if row.status != TaskStatus::Completed.as_str() {
        tx.rollback().await.map_err(db_err)?;
        return Ok(UncompleteOutcome::Uncompleted);
    }

    let ts = now_ts();
    let mut new_rule_json = row.repeat_rule.clone();
    if let (Some(sid), Some(cur_occ)) = (row.series_id.clone(), row.occurrence_index) {
        // 系列中所有比当期更晚的实例（正常只有自动派生的第 cur_occ+1 期）
        let series_rows = entity::Task::filter(entity::Task::fields().series_id().eq(sid))
            .exec(&mut tx)
            .await
            .map_err(db_err)?;
        let later: Vec<entity::Task> = series_rows
            .into_iter()
            .filter(|r| r.occurrence_index.unwrap_or(0) > cur_occ)
            .collect();

        if !later.is_empty() {
            // 只有「恰好只有紧挨着的下一期、且为未完成」才允许自动撤回，否则不动库
            if later.len() != 1
                || later[0].status != TaskStatus::Active.as_str()
                || later[0].occurrence_index != Some(cur_occ + 1)
            {
                tx.rollback().await.map_err(db_err)?;
                return Ok(UncompleteOutcome::BlockedByNextModified);
            }
            let next_row = later.into_iter().next().unwrap();
            let sessions = entity::PomodoroSession::filter(
                entity::PomodoroSession::fields()
                    .task_id()
                    .eq(next_row.id.clone()),
            )
            .exec(&mut tx)
            .await
            .map_err(db_err)?;
            if !sessions.is_empty() {
                tx.rollback().await.map_err(db_err)?;
                return Ok(UncompleteOutcome::BlockedByNextModified);
            }

            // 用当期完成时刻（completed_at）与完成前的规则计数重算当初的 NextPlan，
            // 与下一期现存字段逐项比对（不受秒级 updated_at 分辨率影响）
            let mut prev_rule = row.repeat_rule.as_deref().and_then(RepeatRule::from_json);
            if let Some(r) = prev_rule.as_mut() {
                r.completed_count = r.completed_count.saturating_sub(1);
            }
            let cur_payload = payload_of_row(&mut tx, &row).await?;
            let completed_at_ts = row.completed_at.unwrap_or(ts);
            let expected = prev_rule.as_ref().and_then(|r| {
                plan_next(
                    r,
                    &cur_payload,
                    row.due_at.unwrap_or(ts),
                    completed_at_ts,
                    AdvanceKind::Complete,
                )
            });
            let next_rule = next_row
                .repeat_rule
                .as_deref()
                .and_then(RepeatRule::from_json);
            let next_tags = tags_for_tasks_on(&mut tx, std::slice::from_ref(&next_row.id))
                .await?
                .remove(&next_row.id)
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.name)
                .collect::<HashSet<_>>();
            let untouched = match &expected {
                Some(p) => {
                    next_row.title == p.payload.title
                        && next_row.note == p.payload.note
                        && next_row.priority == p.payload.priority.as_i64()
                        && next_row.vault_id == p.payload.vault_id
                        && next_row.due_at == Some(p.due_ts)
                        && next_rule.as_ref() == Some(&p.rule)
                        && next_tags == p.payload.tag_names.iter().cloned().collect::<HashSet<_>>()
                }
                None => false,
            };
            if !untouched {
                tx.rollback().await.map_err(db_err)?;
                return Ok(UncompleteOutcome::BlockedByNextModified);
            }

            entity::TaskTag::filter(entity::TaskTag::fields().task_id().eq(next_row.id.clone()))
                .delete()
                .exec(&mut tx)
                .await
                .map_err(db_err)?;
            entity::Task::filter(entity::Task::fields().id().eq(next_row.id.clone()))
                .delete()
                .exec(&mut tx)
                .await
                .map_err(db_err)?;
            new_rule_json = prev_rule.as_ref().and_then(RepeatRule::to_json);
        }
    }

    row.update()
        .status(TaskStatus::Active.as_str().to_string())
        .completed_at(None)
        .repeat_rule(new_rule_json)
        .updated_at(ts)
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(UncompleteOutcome::Uncompleted)
}

/// 跳过本期循环（D5A）：不记完成、完成计数不变，删除当期未完成实例并生成下一期；
/// 若跳过导致下一期超出截止日期结束条件则循环结束（返回 `None`）。
pub(crate) async fn skip_task_occurrence(db: &mut toasty::Db, id: &str) -> Result<Option<Task>> {
    let mut tx = db.transaction().await.map_err(db_err)?;
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    let Some(row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    let Some(rule) = row.repeat_rule.as_deref().and_then(RepeatRule::from_json) else {
        tx.rollback().await.map_err(db_err)?;
        return Ok(None);
    };

    let ts = now_ts();
    let payload = payload_of_row(&mut tx, &row).await?;
    let cur_due_ts = row.due_at.unwrap_or(ts);
    let cur_occ = row.occurrence_index.unwrap_or(1);
    let sid = row.series_id.clone().unwrap_or_else(new_id);
    let plan = plan_next(&rule, &payload, cur_due_ts, ts, AdvanceKind::Skip);

    // 删除当期未完成实例（保留历史番茄钟会话与已完成记录，与现有 delete_task 一致）
    entity::TaskTag::filter(entity::TaskTag::fields().task_id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    entity::Task::filter(entity::Task::fields().id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;

    let next = match &plan {
        None => None,
        Some(p) => {
            Some(insert_next_instance_on(&mut tx, p, &sid, cur_occ + 1, row.sort_order, ts).await?)
        }
    };
    tx.commit().await.map_err(db_err)?;
    Ok(next)
}

/// 删除任务：连带清掉标签关联（toasty 不会自动清理中间表）。
pub(crate) async fn delete_task(db: &mut toasty::Db, id: &str) -> Result<()> {
    let mut tx = db.transaction().await.map_err(db_err)?;
    entity::TaskTag::filter(entity::TaskTag::fields().task_id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    entity::Task::filter(entity::Task::fields().id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 标签
// ---------------------------------------------------------------------------

pub(crate) async fn list_tags(db: &mut toasty::Db) -> Result<Vec<Tag>> {
    let rows = entity::Tag::all()
        .order_by(entity::Tag::fields().name().asc())
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// 带计数的标签：`active` 为关联的进行中任务数，`total` 为全部任务数。
#[derive(Debug, Clone)]
pub struct TagCount {
    pub tag: Tag,
    pub active: i64,
    pub total: i64,
}

pub(crate) async fn list_tags_with_counts(db: &mut toasty::Db) -> Result<Vec<TagCount>> {
    let tags = list_tags(db).await?;
    let links = entity::TaskTag::all().exec(db).await.map_err(db_err)?;
    let tasks = entity::Task::all().exec(db).await.map_err(db_err)?;
    let status: HashMap<String, String> = tasks.into_iter().map(|t| (t.id, t.status)).collect();

    let mut total: HashMap<String, i64> = HashMap::new();
    let mut active: HashMap<String, i64> = HashMap::new();
    for l in links {
        *total.entry(l.tag_id.clone()).or_insert(0) += 1;
        if status.get(&l.task_id).map(String::as_str) == Some("active") {
            *active.entry(l.tag_id).or_insert(0) += 1;
        }
    }
    Ok(tags
        .into_iter()
        .map(|tag| TagCount {
            active: active.get(&tag.id).copied().unwrap_or(0),
            total: total.get(&tag.id).copied().unwrap_or(0),
            tag,
        })
        .collect())
}

pub(crate) async fn create_tag(
    db: &mut toasty::Db,
    name: &str,
    color: Option<&str>,
) -> Result<Tag> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Other("标签名不能为空".into()));
    }
    if tag_name_taken(db, name, None).await? {
        return Err(Error::Conflict(format!("标签「{name}」已存在")));
    }
    let row = toasty::create!(entity::Tag {
        id: new_id(),
        name: name.to_string(),
        color: Some(tag_color_or_default(color, name)),
    })
    .exec(db)
    .await
    .map_err(|e| unique_err(e, || format!("标签「{name}」已存在")))?;
    Ok(row.into())
}

pub(crate) async fn rename_tag(db: &mut toasty::Db, id: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Other("标签名不能为空".into()));
    }
    if tag_name_taken(db, name, Some(id)).await? {
        return Err(Error::Conflict(format!("标签「{name}」已存在")));
    }
    let rows = entity::Tag::filter(entity::Tag::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("标签 {id}")));
    };
    row.update()
        .name(name.to_string())
        .exec(db)
        .await
        .map_err(|e| unique_err(e, || format!("标签「{name}」已存在")))?;
    Ok(())
}

pub(crate) async fn set_tag_color(
    db: &mut toasty::Db,
    id: &str,
    color: Option<&str>,
) -> Result<()> {
    let rows = entity::Tag::filter(entity::Tag::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("标签 {id}")));
    };
    let normalized = color.map(|c| tag_color_or_default(Some(c), &row.name));
    row.update()
        .color(normalized)
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// 删除标签：只切断关联，任务本身保留。
pub(crate) async fn delete_tag(db: &mut toasty::Db, id: &str) -> Result<()> {
    let mut tx = db.transaction().await.map_err(db_err)?;
    entity::TaskTag::filter(entity::TaskTag::fields().tag_id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    entity::Tag::filter(entity::Tag::fields().id().eq(id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

async fn tag_name_taken(db: &mut toasty::Db, name: &str, except_id: Option<&str>) -> Result<bool> {
    let rows = entity::Tag::filter(entity::Tag::fields().name().eq(name))
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .any(|t| except_id.is_none_or(|id| t.id != id)))
}

/// 按名称确保标签存在，返回对应的 id 列表（顺序与输入一致、已去重）。
pub(crate) async fn ensure_tags(db: &mut toasty::Db, names: &[String]) -> Result<Vec<String>> {
    ensure_tags_on(db, names).await
}

async fn ensure_tags_on(db: &mut dyn Executor, names: &[String]) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for raw in names {
        let name = raw.trim();
        if name.is_empty() || !seen.insert(name.to_string()) {
            continue;
        }
        let rows = entity::Tag::filter(entity::Tag::fields().name().eq(name))
            .exec(db)
            .await
            .map_err(db_err)?;
        let id = match rows.into_iter().next() {
            Some(t) => t.id,
            None => {
                let row = toasty::create!(entity::Tag {
                    id: new_id(),
                    name: name.to_string(),
                    color: Some(tag_color_or_default(None, name)),
                })
                .exec(db)
                .await
                .map_err(|e| unique_err(e, || format!("标签「{name}」已存在")))?;
                row.id
            }
        };
        ids.push(id);
    }
    Ok(ids)
}

/// 整体替换某任务的标签集合。
pub(crate) async fn set_task_tags(
    db: &mut toasty::Db,
    task_id: &str,
    tag_ids: &[String],
) -> Result<()> {
    let mut tx = db.transaction().await.map_err(db_err)?;
    set_task_tags_on(&mut tx, task_id, tag_ids).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

async fn set_task_tags_on(db: &mut dyn Executor, task_id: &str, tag_ids: &[String]) -> Result<()> {
    entity::TaskTag::filter(entity::TaskTag::fields().task_id().eq(task_id))
        .delete()
        .exec(db)
        .await
        .map_err(db_err)?;
    insert_task_tags_on(db, task_id, tag_ids).await
}

async fn insert_task_tags_on(
    db: &mut dyn Executor,
    task_id: &str,
    tag_ids: &[String],
) -> Result<()> {
    for tag_id in tag_ids {
        toasty::create!(entity::TaskTag {
            task_id: task_id.to_string(),
            tag_id: tag_id.clone(),
        })
        .exec(db)
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

/// 批量取任务的标签，用于列表渲染（避免逐行查询）。
pub(crate) async fn tags_for_tasks(
    db: &mut toasty::Db,
    task_ids: &[String],
) -> Result<HashMap<String, Vec<Tag>>> {
    tags_for_tasks_on(db, task_ids).await
}

async fn tags_for_tasks_on(
    db: &mut dyn Executor,
    task_ids: &[String],
) -> Result<HashMap<String, Vec<Tag>>> {
    if task_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let links = entity::TaskTag::filter(entity::TaskTag::fields().task_id().in_list(task_ids))
        .exec(db)
        .await
        .map_err(db_err)?;

    let tag_ids: Vec<String> = links
        .iter()
        .map(|l| l.tag_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if tag_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = entity::Tag::filter(entity::Tag::fields().id().in_list(tag_ids))
        .exec(db)
        .await
        .map_err(db_err)?;
    let tags: HashMap<String, Tag> = rows
        .into_iter()
        .map(|r| {
            let t: Tag = r.into();
            (t.id.clone(), t)
        })
        .collect();

    let mut out: HashMap<String, Vec<Tag>> = HashMap::new();
    for link in links {
        if let Some(tag) = tags.get(&link.tag_id) {
            out.entry(link.task_id).or_default().push(tag.clone());
        }
    }
    // 同一任务内按名称排序，保证渲染顺序稳定
    for v in out.values_mut() {
        v.sort_by(|a, b| a.name.cmp(&b.name));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 番茄钟记录
// ---------------------------------------------------------------------------

pub(crate) async fn insert_pomodoro_session(
    db: &mut toasty::Db,
    session: &PomodoroSession,
) -> Result<()> {
    toasty::create!(entity::PomodoroSession {
        id: session.id.clone(),
        task_id: session.task_id.clone(),
        kind: session.kind.as_str().to_string(),
        planned_secs: session.planned_secs,
        actual_secs: session.actual_secs,
        started_at: session.started_at,
        ended_at: session.ended_at,
        finished: session.finished,
    })
    .exec(db)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub(crate) async fn finish_pomodoro_session(
    db: &mut toasty::Db,
    id: &str,
    actual_secs: i64,
    finished: bool,
) -> Result<()> {
    let rows = entity::PomodoroSession::filter(entity::PomodoroSession::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("番茄记录 {id}")));
    };
    row.update()
        .actual_secs(actual_secs)
        .finished(finished)
        .ended_at(Some(now_ts()))
        .exec(db)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// 每个任务的累计专注秒数（只计已完成的 focus 阶段）。
pub(crate) async fn focus_totals(
    db: &mut toasty::Db,
    task_ids: &[String],
) -> Result<HashMap<String, i64>> {
    if task_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = entity::PomodoroSession::filter(
        entity::PomodoroSession::fields()
            .task_id()
            .in_list(task_ids),
    )
    .exec(db)
    .await
    .map_err(db_err)?;
    let mut out: HashMap<String, i64> = HashMap::new();
    for r in rows {
        // 只累计「完整完成的专注段」；休息段与中途放弃不计入
        if r.kind != PomodoroKind::Focus.as_str() || !r.finished {
            continue;
        }
        if let Some(task_id) = r.task_id {
            *out.entry(task_id).or_insert(0) += r.actual_secs;
        }
    }
    Ok(out)
}

pub(crate) async fn pomodoros_for_tasks(
    db: &mut toasty::Db,
    task_ids: &[String],
) -> Result<HashMap<String, Vec<PomodoroSession>>> {
    if task_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = entity::PomodoroSession::filter(
        entity::PomodoroSession::fields()
            .task_id()
            .in_list(task_ids),
    )
    .order_by(entity::PomodoroSession::fields().started_at().asc())
    .exec(db)
    .await
    .map_err(db_err)?;
    let mut out: HashMap<String, Vec<PomodoroSession>> = HashMap::new();
    for r in rows {
        let session: PomodoroSession = r.into();
        if let Some(task_id) = session.task_id.clone() {
            out.entry(task_id).or_default().push(session);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 设置
// ---------------------------------------------------------------------------

pub(crate) async fn load_settings(db: &mut toasty::Db) -> Result<HashMap<String, String>> {
    let rows = entity::Setting::all().exec(db).await.map_err(db_err)?;
    Ok(rows.into_iter().map(|r| (r.key, r.value)).collect())
}

/// 写单个设置键（upsert）。
async fn upsert_setting(db: &mut toasty::Db, key: &str, value: &str) -> Result<()> {
    let rows = entity::Setting::filter(entity::Setting::fields().key().eq(key))
        .exec(db)
        .await
        .map_err(db_err)?;
    match rows.into_iter().next() {
        Some(mut row) => {
            row.update()
                .value(value.to_string())
                .exec(db)
                .await
                .map_err(db_err)?;
        }
        None => {
            toasty::create!(entity::Setting {
                key: key.to_string(),
                value: value.to_string(),
            })
            .exec(db)
            .await
            .map_err(db_err)?;
        }
    }
    Ok(())
}

/// 全量写入给定的键值对（upsert 语义）。
pub(crate) async fn save_settings(
    db: &mut toasty::Db,
    pairs: &[(&'static str, String)],
) -> Result<()> {
    for (key, value) in pairs {
        upsert_setting(db, key, value).await?;
    }
    Ok(())
}

/// 读取主窗最后位置。缺键或值非法时返回 `None`（调用方回落居中）。
pub(crate) async fn load_window_pos(db: &mut toasty::Db) -> Result<Option<(i32, i32)>> {
    let pairs = load_settings(db).await?;
    Ok(parse_window_pos(&pairs))
}

/// 保存主窗最后位置。只写位置相关的两个键，不触碰其他设置。
pub(crate) async fn save_window_pos(db: &mut toasty::Db, x: i32, y: i32) -> Result<()> {
    for (key, value) in window_pos_pairs(x, y) {
        upsert_setting(db, key, &value).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 导入（JSON → 数据库）
// ---------------------------------------------------------------------------

/// 一次导入的结果，供 UI 提示用。
#[derive(Debug, Clone, Default)]
pub struct ImportSummary {
    pub vault_name: String,
    pub vault_created: bool,
    pub imported: usize,
    /// 因 id 已存在而跳过（重复导入幂等）
    pub skipped: usize,
    pub tags_created: usize,
    pub pomodoros: usize,
}

/// 把解析好的导出文件写回数据库。
///
/// 约定：
/// - 清单按**名称**匹配，不存在则新建；
/// - 任务 id 已存在则跳过——重复导入同一份文件不会产生副本，升级场景也不会
///   把库里原有任务再插一遍；
/// - 标签按名称复用；缺失颜色时按名称派生；
/// - 导出文件里的任务都是已完成项，这里按已完成写入（缺 `completed_at` 时用
///   `created_at` 补上，保证「已完成必有完成时间」的不变量）；
/// - 导出没有逐条番茄记录但带有 `total_focus_secs` 时，补一条合成的专注记录，
///   避免升级后专注时长统计归零。
pub(crate) async fn import_export(db: &mut toasty::Db, file: ExportFile) -> Result<ImportSummary> {
    let vault_name = {
        let n = file.vault.name.trim();
        if n.is_empty() { "导入" } else { n }.to_string()
    };
    let existing = entity::Vault::filter(entity::Vault::fields().name().eq(vault_name.as_str()))
        .exec(db)
        .await
        .map_err(db_err)?;
    let (vault_id, vault_created) = match existing.into_iter().next() {
        Some(v) => (v.id, false),
        None => (create_vault(db, &vault_name, None).await?.id, true),
    };

    let mut summary = ImportSummary {
        vault_name,
        vault_created,
        ..Default::default()
    };
    let now = now_ts();

    for task in file.tasks {
        let raw_id = task.id.trim();
        let id = if raw_id.is_empty() {
            new_id()
        } else {
            raw_id.to_string()
        };
        let exists = entity::Task::filter(entity::Task::fields().id().eq(id.as_str()))
            .exec(db)
            .await
            .map_err(db_err)?;
        if !exists.is_empty() {
            summary.skipped += 1;
            continue;
        }

        let title = {
            let t = task.title.trim();
            if t.is_empty() { "未命名任务" } else { t }.to_string()
        };
        let created_at = parse_ts(&task.created_at).unwrap_or(now);
        let completed_at = task
            .completed_at
            .as_deref()
            .and_then(parse_ts)
            .or(Some(created_at));
        let due_at = task.due_at.as_deref().and_then(parse_ts);

        toasty::create!(entity::Task {
            id: id.clone(),
            vault_id: vault_id.clone(),
            title,
            note: task.note.clone(),
            priority: parse_priority(&task.priority).as_i64(),
            status: TaskStatus::Completed.as_str().to_string(),
            due_at,
            completed_at,
            sort_order: 0,
            created_at,
            updated_at: now,
            // 导出携带的循环规则只作历史快照保留；导入的是已完成任务且不写 series_id，绝不派生循环待办
            repeat_rule: task.repeat.as_ref().and_then(RepeatRule::to_json),
            series_id: None,
            occurrence_index: None,
        })
        .exec(db)
        .await
        .map_err(db_err)?;

        let mut seen = HashSet::new();
        for tag in &task.tags {
            let name = tag.name.trim();
            if name.is_empty() || !seen.insert(name.to_string()) {
                continue;
            }
            let rows = entity::Tag::filter(entity::Tag::fields().name().eq(name))
                .exec(db)
                .await
                .map_err(db_err)?;
            let tag_id = match rows.into_iter().next() {
                Some(row) => row.id,
                None => {
                    let color = tag_color_or_default(Some(&tag.color), name);
                    let row = toasty::create!(entity::Tag {
                        id: new_id(),
                        name: name.to_string(),
                        color: Some(color),
                    })
                    .exec(db)
                    .await
                    .map_err(|e| unique_err(e, || format!("标签「{name}」已存在")))?;
                    summary.tags_created += 1;
                    row.id
                }
            };
            toasty::create!(entity::TaskTag {
                task_id: id.clone(),
                tag_id,
            })
            .exec(db)
            .await
            .map_err(db_err)?;
        }

        // 番茄记录：优先用逐条记录；只有汇总时长时补一条合成记录
        if task.pomodoros.is_empty() && task.total_focus_secs > 0 {
            let actual = task.total_focus_secs;
            let started_at = completed_at.unwrap_or(created_at);
            toasty::create!(entity::PomodoroSession {
                id: new_id(),
                task_id: Some(id.clone()),
                kind: PomodoroKind::Focus.as_str().to_string(),
                planned_secs: actual,
                actual_secs: actual,
                started_at,
                ended_at: Some(started_at + actual),
                finished: true,
            })
            .exec(db)
            .await
            .map_err(db_err)?;
            summary.pomodoros += 1;
        } else {
            for p in &task.pomodoros {
                let started_at =
                    parse_ts(&p.started_at).unwrap_or_else(|| completed_at.unwrap_or(created_at));
                let actual = p.actual_secs.max(0);
                toasty::create!(entity::PomodoroSession {
                    id: new_id(),
                    task_id: Some(id.clone()),
                    kind: PomodoroKind::Focus.as_str().to_string(),
                    planned_secs: p.planned_secs.max(0),
                    actual_secs: actual,
                    started_at,
                    ended_at: Some(started_at + actual),
                    finished: p.finished,
                })
                .exec(db)
                .await
                .map_err(db_err)?;
                summary.pomodoros += 1;
            }
        }

        summary.imported += 1;
    }

    Ok(summary)
}
