//! JSON 导出 / 导入结构：把**已经查好的数据**组装成导出结构，或把外部 JSON 解析回
//! 同一结构。
//!
//! 与存储层的边界：查询由 `crates/store` 完成，本模块只做纯数据变换，
//! 因此可以脱离数据库单测，也便于将来换导出格式。
//!
//! **前后兼容约定**（REQ-0010）：
//! - 导出字段只增不改语义；新增字段一律带 `#[serde(default)]`，旧文件缺字段时
//!   由默认值填充；
//! - 读取端**忽略未知字段**（serde 默认行为，不写 `deny_unknown_fields`），
//!   未来版本新增的字段不会让旧版本导入失败；
//! - `format_version` 1/2/3 与未来更高版本都能解析：`tags` 同时接受
//!   `["名称"]`（v1）与 `[{name, color}]`（v2+）；时间同时接受 RFC3339 与
//!   Unix 秒；优先级遇到未知值回落「无」。

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::error::Result;
use crate::model::{PomodoroKind, PomodoroSession, Priority, Task, Vault, tag_color_or_default};

/// 当前写出的导出格式版本。读取端不限于此版本（见模块注释）。
pub const EXPORT_FORMAT_VERSION: u32 = 3;

fn default_app() -> String {
    "toktok".to_string()
}

fn default_format_version() -> u32 {
    1
}

fn default_pomodoros() -> Vec<ExportPomodoro> {
    Vec::new()
}

fn default_opt() -> Option<String> {
    None
}

/// 读取端的时间字段：接受 RFC3339 字符串、Unix 秒整数、null，统一转成字符串；
/// 具体解析成时间戳由 [`parse_ts`] 在导入时完成。
fn de_opt_time<'de, D>(deserializer: D) -> std::result::Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let s = s.trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        }
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(other) => Some(other.to_string()),
    })
}

fn de_time_string<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(de_opt_time(deserializer)?.unwrap_or_default())
}

/// 任何标量都转字符串；优先字符串，其他按 JSON 字面量形式保留。
fn de_tolerant_string<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s,
        Some(other) => other.to_string(),
    })
}

fn de_opt_vec<'de, D, T>(deserializer: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportFile {
    /// 来源应用标识。读取时不校验（改名/未知 app 都接受），只用于展示。
    #[serde(default = "default_app")]
    pub app: String,
    /// 写出端格式版本；缺失视为 1。
    #[serde(default = "default_format_version")]
    pub format_version: u32,
    #[serde(default)]
    pub exported_at: String,
    #[serde(default)]
    pub vault: ExportVault,
    #[serde(default)]
    pub task_count: usize,
    #[serde(default)]
    pub tasks: Vec<ExportTask>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportVault {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportTask {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default, deserialize_with = "de_tolerant_string")]
    pub priority: String,
    /// v1 是纯字符串数组；v2+ 是 `{name, color}` 对象数组。两者都接受。
    #[serde(default, deserialize_with = "de_opt_vec")]
    pub tags: Vec<ExportTag>,
    #[serde(default, deserialize_with = "de_time_string")]
    pub created_at: String,
    /// 缺失时由 `default_opt` 填 `None`；`de_opt_time` 同时容忍 null / 数字 / 字符串。
    #[serde(default = "default_opt", deserialize_with = "de_opt_time")]
    pub completed_at: Option<String>,
    #[serde(default = "default_opt", deserialize_with = "de_opt_time")]
    pub due_at: Option<String>,
    #[serde(default = "default_pomodoros")]
    pub pomodoros: Vec<ExportPomodoro>,
    #[serde(default)]
    pub total_focus_secs: i64,
    /// 循环规则快照（v0.4.0 新增，REQ-0015）。`format_version` 仍为 3：
    /// 旧版读取忽略未知字段，新版读取旧文件缺省补 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<crate::repeat::RepeatRule>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportTag {
    pub name: String,
    /// `#RRGGBB`
    pub color: String,
}

impl<'de> Deserialize<'de> for ExportTag {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Name(String),
            Obj {
                #[serde(default)]
                name: String,
                #[serde(default)]
                color: Option<String>,
            },
            Other(serde::de::IgnoredAny),
        }

        let (name, color) = match Repr::deserialize(deserializer)? {
            Repr::Name(name) => (name, None),
            Repr::Obj { name, color } => (name, color),
            Repr::Other(_) => (String::new(), None),
        };
        // 写入路径统一规范化：缺色 / 非法色都按名字派生，保证后续导入不必再兜底
        let color = tag_color_or_default(color.as_deref(), &name);
        Ok(ExportTag { name, color })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportPomodoro {
    #[serde(default, deserialize_with = "de_time_string")]
    pub started_at: String,
    #[serde(default)]
    pub planned_secs: i64,
    #[serde(default)]
    pub actual_secs: i64,
    #[serde(default)]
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

/// 解析导出文件里的时间文本：RFC3339、Unix 秒（自动识别 13 位毫秒）、
/// 以及 `YYYY-MM-DD`（按本地时区零点）。无法识别返回 `None`。
pub fn parse_ts(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<i64>() {
        return Some(if n.abs() > 100_000_000_000 {
            n / 1000
        } else {
            n
        });
    }
    if let Ok(dt) = OffsetDateTime::parse(s, &Rfc3339) {
        return Some(dt.unix_timestamp());
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        let year: i32 = parts[0].trim().parse().ok()?;
        let month: u8 = parts[1].trim().parse().ok()?;
        let day: u8 = parts[2].trim().parse().ok()?;
        let month = time::Month::try_from(month).ok()?;
        let date = time::Date::from_calendar_date(year, month, day).ok()?;
        let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
        return date
            .with_hms(0, 0, 0)
            .ok()
            .map(|dt| dt.assume_offset(offset).unix_timestamp());
    }
    None
}

/// 解析导出文件里的优先级文本；未知值回落「无」（前向兼容）。
pub fn parse_priority(raw: &str) -> Priority {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" | "3" | "高" => Priority::High,
        "medium" | "mid" | "2" | "中" => Priority::Medium,
        "low" | "1" | "低" => Priority::Low,
        _ => Priority::None,
    }
}

/// 把之前导出的 pretty JSON 解析回结构。
///
/// 容忍 BOM、旧版本 `format_version`、缺失字段、未知字段；只有根本不是
/// JSON 对象 / 结构严重损坏时才返回错误。
pub fn parse_export(json: &str) -> Result<ExportFile> {
    let json = json.trim_start_matches('\u{feff}');
    let value: Value = serde_json::from_str(json)?;
    // serde 默认允许把结构体从数组按位置反序列化（`[]` 会被当成全默认的文件），
    // 这里显式要求顶层是对象，避免把无关 JSON 静默导入成空清单
    if !value.is_object() {
        return Err(crate::error::Error::Other(
            "导入文件顶层必须是 JSON 对象".to_string(),
        ));
    }
    Ok(serde_json::from_value(value)?)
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
            repeat: task.repeat_rule.clone(),
        });
    }

    ExportFile {
        app: "toktok".to_string(),
        format_version: EXPORT_FORMAT_VERSION,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::default_tag_color;

    #[test]
    fn parses_v1_string_tags_and_fills_defaults() {
        let json = r#"{
            "app": "ticktick-lite",
            "format_version": 1,
            "vault": { "id": "v1", "name": "工作" },
            "tasks": [
                {
                    "id": "t1",
                    "title": "旧任务",
                    "tags": ["汇报", "文档"],
                    "created_at": "2026-10-28T10:00:00+08:00"
                }
            ]
        }"#;
        let file = parse_export(json).expect("v1 应能解析");
        assert_eq!(file.format_version, 1);
        assert_eq!(file.tasks.len(), 1);
        let t = &file.tasks[0];
        assert!(t.note.is_none());
        assert_eq!(t.priority, "", "缺失优先级填空串，导入时回落无");
        assert_eq!(t.tags.len(), 2);
        assert_eq!(t.tags[0].name, "汇报");
        assert_eq!(t.tags[0].color, default_tag_color("汇报"));
        assert!(t.pomodoros.is_empty());
        assert_eq!(t.total_focus_secs, 0);
    }

    #[test]
    fn ignores_unknown_fields_and_accepts_future_version() {
        let json = r##"{
            "app": "toktok",
            "format_version": 99,
            "future_top_level": { "x": 1 },
            "vault": { "id": "v", "name": "默认", "extra": true },
            "tasks": [
                {
                    "id": "t1",
                    "title": "未来任务",
                    "priority": "urgent",
                    "tags": [{ "name": "新标签", "color": "#30A46C", "icon": "star" }],
                    "created_at": 1767225600,
                    "completed_at": 1767225600000,
                    "due_at": null,
                    "pomodoros": [{ "started_at": 1767225600, "planned_secs": 1500, "actual_secs": 900, "finished": true, "mood": "ok" }],
                    "new_field": [1, 2, 3]
                }
            ],
            "another_new_field": "ignored"
        }"##;
        let file = parse_export(json).expect("未来版本应能解析");
        assert_eq!(file.format_version, 99);
        let t = &file.tasks[0];
        assert_eq!(t.title, "未来任务");
        assert_eq!(t.priority, "urgent");
        assert_eq!(t.tags[0].name, "新标签");
        assert_eq!(t.tags[0].color, "#30A46C");
        assert_eq!(parse_ts(&t.created_at), Some(1_767_225_600));
        assert_eq!(
            parse_ts(t.completed_at.as_deref().unwrap_or_default()),
            Some(1_767_225_600)
        );
        assert_eq!(t.pomodoros.len(), 1);
        assert_eq!(t.pomodoros[0].actual_secs, 900);
    }

    #[test]
    fn missing_whole_sections_are_filled() {
        let file = parse_export(r#"{ "tasks": [{}] }"#).expect("缺字段也应解析");
        assert_eq!(file.app, "toktok");
        assert_eq!(file.format_version, 1);
        assert_eq!(file.vault.name, "");
        assert_eq!(file.tasks[0].title, "");
        assert!(file.tasks[0].tags.is_empty());
    }

    #[test]
    fn broken_json_is_an_error() {
        assert!(parse_export("{ not json").is_err());
        assert!(parse_export("[]").is_err());
    }

    #[test]
    fn timestamp_formats() {
        assert_eq!(parse_ts("1767225600"), Some(1_767_225_600));
        assert_eq!(parse_ts("1767225600000"), Some(1_767_225_600));
        assert_eq!(parse_ts("2026-01-01T00:00:00+00:00"), Some(1_767_225_600));
        assert!(parse_ts("").is_none());
        assert!(parse_ts("not a date").is_none());
        assert!(parse_ts("2026-01-01").is_some());
    }

    #[test]
    fn priority_tolerates_known_and_unknown() {
        assert_eq!(parse_priority("high"), Priority::High);
        assert_eq!(parse_priority("MEDIUM"), Priority::Medium);
        assert_eq!(parse_priority("low"), Priority::Low);
        assert_eq!(parse_priority("urgent"), Priority::None);
        assert_eq!(parse_priority(""), Priority::None);
    }

    fn sample_export() -> ExportFile {
        let tags = vec![ExportTag {
            name: "标签".into(),
            color: "#2563EB".into(),
        }];
        ExportFile {
            app: "toktok".into(),
            format_version: EXPORT_FORMAT_VERSION,
            exported_at: "2026-01-01T00:00:00+00:00".into(),
            vault: ExportVault {
                id: "v".into(),
                name: "工作".into(),
            },
            task_count: 1,
            tasks: vec![ExportTask {
                repeat: None,
                id: "t".into(),
                title: "任务".into(),
                note: Some("备注".into()),
                priority: "low".into(),
                tags,
                created_at: "2026-01-01T00:00:00+00:00".into(),
                completed_at: Some("2026-01-02T00:00:00+00:00".into()),
                due_at: None,
                pomodoros: vec![ExportPomodoro {
                    started_at: "2026-01-01T01:00:00+00:00".into(),
                    planned_secs: 1500,
                    actual_secs: 1500,
                    finished: true,
                }],
                total_focus_secs: 1500,
            }],
        }
    }

    #[test]
    fn roundtrip_keeps_structure() {
        let file = sample_export();
        let json = to_json(&file).unwrap();
        let back = parse_export(&json).unwrap();
        assert_eq!(back.format_version, EXPORT_FORMAT_VERSION);
        assert_eq!(back.tasks[0].title, "任务");
        assert_eq!(back.tasks[0].note.as_deref(), Some("备注"));
        assert_eq!(back.tasks[0].tags[0].color, "#2563EB");
        assert!(back.tasks[0].pomodoros[0].finished);
    }

    #[test]
    fn repeat_field_round_trips_and_is_omitted_for_non_repeat() {
        use crate::repeat::{RepeatFreq, RepeatRule};
        let mut file = sample_export();
        // 非循环任务：序列化不含 "repeat" 键
        let plain = to_json(&file).unwrap();
        assert!(
            !plain.contains("\"repeat\""),
            "plain task should omit repeat key"
        );

        // 循环任务：写入 repeat 后往返解析一致，format_version 仍是 3
        let rule = RepeatRule::preset(RepeatFreq::Weekly, 1_767_312_000);
        file.tasks[0].repeat = Some(rule.clone());
        let json = to_json(&file).unwrap();
        assert!(json.contains("\"repeat\""));
        let back = parse_export(&json).unwrap();
        assert_eq!(back.format_version, EXPORT_FORMAT_VERSION);
        assert_eq!(back.tasks[0].repeat, Some(rule));

        // 未知新字段继续被忽略（含 repeat 内部未知字段）
        let with_unknown =
            json.replace("\"freq\":\"weekly\"", "\"freq\":\"weekly\",\"future_k\":99");
        let back2 = parse_export(&with_unknown).unwrap();
        assert!(back2.tasks[0].repeat.is_some());
    }
}
