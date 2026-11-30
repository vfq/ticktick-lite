//! 全部持久化操作。**这是代码中唯一与 toasty 查询构造器打交道的地方**。
//!
//! 每个函数都接收 `&mut toasty::Db`，由 `Store` 在自己的 tokio runtime 上调用。
//! 返回值一律是 `toktok_core` 的领域类型，toasty 的实体不出这个模块。

use std::collections::{HashMap, HashSet};

use toktok_core::model::{
    PomodoroKind, PomodoroSession, Priority, Tag, Task, TaskStatus, Vault, new_id, now_ts,
    tag_color_or_default,
};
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

    let tag_ids = ensure_tags(db, &input.tag_names).await?;
    let ts = now_ts();
    let id = new_id();

    let row = toasty::create!(entity::Task {
        id: id.clone(),
        vault_id: input.vault_id,
        title,
        note: input.note,
        priority: input.priority.as_i64(),
        status: TaskStatus::Active.as_str().to_string(),
        due_at: input.due_at,
        completed_at: None,
        sort_order: 0,
        created_at: ts,
        updated_at: ts,
    })
    .exec(db)
    .await
    .map_err(db_err)?;

    set_task_tags(db, &id, &tag_ids).await?;
    get_task(db, &row.id).await
}

pub(crate) async fn get_task(db: &mut toasty::Db, id: &str) -> Result<Task> {
    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    let mut task: Task = row.into();
    let mut map = tags_for_tasks(db, std::slice::from_ref(&task.id)).await?;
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
    let mut tag_map = tags_for_tasks(db, &ids).await?;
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
}

pub(crate) async fn update_task(db: &mut toasty::Db, id: &str, edit: TaskEdit) -> Result<Task> {
    let title = edit.title.trim();
    if title.is_empty() {
        return Err(Error::Other("任务标题不能为空".into()));
    }
    let tag_ids = ensure_tags(db, &edit.tag_names).await?;

    let rows = entity::Task::filter(entity::Task::fields().id().eq(id))
        .exec(db)
        .await
        .map_err(db_err)?;
    let Some(mut row) = rows.into_iter().next() else {
        return Err(Error::NotFound(format!("任务 {id}")));
    };
    row.update()
        .title(title.to_string())
        .note(edit.note)
        .priority(edit.priority.as_i64())
        .due_at(edit.due_at)
        .vault_id(edit.vault_id)
        .updated_at(now_ts())
        .exec(db)
        .await
        .map_err(db_err)?;

    set_task_tags(db, id, &tag_ids).await?;
    get_task(db, id).await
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
    entity::TaskTag::filter(entity::TaskTag::fields().task_id().eq(task_id))
        .delete()
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    for tag_id in tag_ids {
        toasty::create!(entity::TaskTag {
            task_id: task_id.to_string(),
            tag_id: tag_id.clone(),
        })
        .exec(&mut tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(())
}

/// 批量取任务的标签，用于列表渲染（避免逐行查询）。
pub(crate) async fn tags_for_tasks(
    db: &mut toasty::Db,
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

/// 全量写入给定的键值对（upsert 语义）。
pub(crate) async fn save_settings(
    db: &mut toasty::Db,
    pairs: &[(&'static str, String)],
) -> Result<()> {
    for (key, value) in pairs {
        let rows = entity::Setting::filter(entity::Setting::fields().key().eq(*key))
            .exec(db)
            .await
            .map_err(db_err)?;
        match rows.into_iter().next() {
            Some(mut row) => {
                row.update()
                    .value(value.clone())
                    .exec(db)
                    .await
                    .map_err(db_err)?;
            }
            None => {
                toasty::create!(entity::Setting {
                    key: (*key).to_string(),
                    value: value.clone(),
                })
                .exec(db)
                .await
                .map_err(db_err)?;
            }
        }
    }
    Ok(())
}
