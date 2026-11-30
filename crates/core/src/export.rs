//! JSON 导出：把**已经查好的数据**组装成导出结构。
//!
//! 与存储层的边界：查询由 `crates/store` 完成，本模块只做纯数据变换，
//! 因此可以脱离数据库单测，也便于将来换导出格式。

use std::collections::HashMap;

use serde::Serialize;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::error::Result;
use crate::model::{PomodoroKind, PomodoroSession, Task, Vault};

#[derive(Debug, Serialize)]
pub struct ExportFile {
    pub app: &'static str,
    pub format_version: u32,
    pub exported_at: String,
    pub vault: ExportVault,
    pub task_count: usize,
    pub tasks: Vec<ExportTask>,
}

#[derive(Debug, Serialize)]
pub struct ExportVault {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct ExportTask {
    pub id: String,
    pub title: String,
    pub note: Option<String>,
    pub priority: String,
    /// v2 起为对象数组，带颜色；v1 是纯字符串数组
    pub tags: Vec<ExportTag>,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub due_at: Option<String>,
    pub pomodoros: Vec<ExportPomodoro>,
    pub total_focus_secs: i64,
}

#[derive(Debug, Serialize)]
pub struct ExportTag {
    pub name: String,
    /// `#RRGGBB`
    pub color: String,
}

#[derive(Debug, Serialize)]
pub struct ExportPomodoro {
    pub started_at: String,
    pub planned_secs: i64,
    pub actual_secs: i64,
    pub finished: bool,
}

/// 将 unix 秒格式化为带本地时区偏移的 RFC3339（失败时退化为 UTC）。
pub fn format_ts(ts: i64) -> String {
    let utc = OffsetDateTime::from_unix_timestamp(ts).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let local = UtcOffset::current_local_offset()
        .map(|off| utc.to_offset(off))
        .unwrap_or(utc);
    local.format(&Rfc3339).unwrap_or_else(|_| ts.to_string())
}

/// 组装导出结构。
///
/// `tasks` 应当是「该清单的全部已完成任务」且已填充 `tags`；
/// `pomodoros` 以 task_id 为键，缺失视为没有记录。
pub fn build_export(
    vault: &Vault,
    tasks: &[Task],
    pomodoros: &HashMap<String, Vec<PomodoroSession>>,
) -> ExportFile {
    let mut export_tasks = Vec::with_capacity(tasks.len());
    for task in tasks {
        let sessions = pomodoros.get(&task.id).cloned().unwrap_or_default();
        let total_focus_secs: i64 = sessions
            .iter()
            .filter(|s| s.kind == PomodoroKind::Focus && s.finished)
            .map(|s| s.actual_secs)
            .sum();
        let pomodoros = sessions
            .iter()
            .map(|s| ExportPomodoro {
                started_at: format_ts(s.started_at),
                planned_secs: s.planned_secs,
                actual_secs: s.actual_secs,
                finished: s.finished,
            })
            .collect();
        export_tasks.push(ExportTask {
            id: task.id.clone(),
            title: task.title.clone(),
            note: task.note.clone(),
            priority: task.priority.as_str().to_string(),
            tags: task
                .tags
                .iter()
                .map(|t| ExportTag {
                    name: t.name.clone(),
                    color: t.color_hex_string(),
                })
                .collect(),
            created_at: format_ts(task.created_at),
            completed_at: task.completed_at.map(format_ts),
            due_at: task.due_at.map(format_ts),
            pomodoros,
            total_focus_secs,
        });
    }

    ExportFile {
        app: "toktok",
        format_version: 3,
        exported_at: format_ts(crate::model::now_ts()),
        vault: ExportVault {
            id: vault.id.clone(),
            name: vault.name.clone(),
        },
        task_count: export_tasks.len(),
        tasks: export_tasks,
    }
}

/// 序列化为 pretty JSON。
pub fn to_json(file: &ExportFile) -> Result<String> {
    Ok(serde_json::to_string_pretty(file)?)
}
