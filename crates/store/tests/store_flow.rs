//! 读写层集成测试：直连临时 SQLite，不依赖 gpui。
//!
//! 覆盖 REQ-0004 的验收点：CRUD、标签 OR 过滤、级联删除、唯一冲突的
//! 可读报错、设置往返、导出结构（`format_version = 3`）、视图快照。
//!
//! 用 `Store::open_async` 而不是 `Store::open`：后者内部 `block_on`，
//! 在 `#[tokio::test]` 的异步上下文里调用会 panic。

use std::collections::HashMap;

use tempfile::TempDir;
use toktok_core::model::{PomodoroKind, PomodoroSession, Priority, TaskStatus, new_id, now_ts};
use toktok_core::repeat::{EditScope, RepeatEnd, RepeatFreq, RepeatRule};
use toktok_core::{AppSettings, Error, PomodoroConfig};
use toktok_store::{NewTask, Store, TaskEdit, TaskFilter, UncompleteOutcome};

/// 临时目录必须在测试结束前一直存活，否则 Windows 上文件被占用删不掉。
async fn setup() -> (TempDir, Store) {
    let dir = tempfile::tempdir().expect("创建临时目录");
    let store = Store::open_async(&dir.path().join("test.db"))
        .await
        .expect("打开测试库");
    (dir, store)
}

fn new_task(vault_id: &str, title: &str) -> NewTask {
    NewTask {
        vault_id: vault_id.to_string(),
        title: title.to_string(),
        note: None,
        priority: Priority::None,
        due_at: None,
        tag_names: Vec::new(),
        repeat_rule: None,
    }
}

#[tokio::test]
async fn vault_and_task_crud() {
    let (_dir, store) = setup().await;

    let vault = store
        .create_vault("工作".into(), None)
        .await
        .expect("建清单");
    assert_eq!(vault.name, "工作");

    let mut low = new_task(&vault.id, "低优先级");
    low.priority = Priority::Low;
    let mut high = new_task(&vault.id, "高优先级");
    high.priority = Priority::High;
    high.note = Some("备注".into());
    high.tag_names = vec!["紧急".into(), "后端".into()];

    let low = store.create_task(low).await.expect("建任务 A");
    let high = store.create_task(high).await.expect("建任务 B");
    assert_eq!(high.tags.len(), 2, "标签应随创建一起落库");
    assert_eq!(high.note.as_deref(), Some("备注"));

    // 排序：优先级降序、同级按创建时间升序
    let tasks = store
        .list_tasks(TaskFilter {
            vault_id: Some(vault.id.clone()),
            ..Default::default()
        })
        .await
        .expect("列任务");
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].id, high.id, "高优先级排在最前");
    assert_eq!(tasks[1].id, low.id);

    // 更新：改标题、优先级，并把标签换成另一组
    let updated = store
        .update_task(
            high.id.clone(),
            TaskEdit {
                title: "改过的标题".into(),
                note: None,
                priority: Priority::Medium,
                due_at: Some(1_800_000_000),
                vault_id: vault.id.clone(),
                tag_names: vec!["设计".into()],
                repeat_rule: None,
            },
        )
        .await
        .expect("更新任务");
    assert_eq!(updated.title, "改过的标题");
    assert_eq!(updated.priority, Priority::Medium);
    assert_eq!(updated.due_at, Some(1_800_000_000));
    assert_eq!(updated.note, None, "清空备注应写入 NULL");
    assert_eq!(updated.tags.len(), 1);
    assert_eq!(updated.tags[0].name, "设计");

    // 完成 / 取消完成
    store
        .set_task_status(high.id.clone(), TaskStatus::Completed)
        .await
        .expect("置为已完成");
    let done = store.get_task(high.id.clone()).await.expect("取任务");
    assert!(done.is_completed());
    assert!(done.completed_at.is_some(), "完成时间应被写入");

    store
        .set_task_status(high.id.clone(), TaskStatus::Active)
        .await
        .expect("取消完成");
    let back = store.get_task(high.id.clone()).await.expect("取任务");
    assert!(!back.is_completed());
    assert!(back.completed_at.is_none(), "取消完成应清空完成时间");

    // 只查进行中
    let active = store
        .list_tasks(TaskFilter {
            vault_id: Some(vault.id.clone()),
            status: Some(TaskStatus::Active),
            tag_ids: Vec::new(),
        })
        .await
        .expect("列进行中");
    assert_eq!(active.len(), 2);

    store.delete_task(low.id.clone()).await.expect("删任务");
    assert!(matches!(
        store.get_task(low.id).await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn tag_filter_is_or_semantics() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("默认".into(), None).await.unwrap();

    let mut a = new_task(&vault.id, "只有 A");
    a.tag_names = vec!["A".into()];
    let mut b = new_task(&vault.id, "只有 B");
    b.tag_names = vec!["B".into()];
    let mut both = new_task(&vault.id, "A 和 B");
    both.tag_names = vec!["A".into(), "B".into()];
    let plain = new_task(&vault.id, "无标签");

    for t in [a, b, both, plain] {
        store.create_task(t).await.unwrap();
    }

    let tags = store.list_tags().await.unwrap();
    let id_of = |name: &str| {
        tags.iter()
            .find(|t| t.name == name)
            .map(|t| t.id.clone())
            .unwrap_or_else(|| panic!("缺少标签 {name}"))
    };
    let (ta, tb) = (id_of("A"), id_of("B"));

    // 命中任一标签即入选（OR，不是 AND）
    let either = store
        .list_tasks(TaskFilter {
            vault_id: Some(vault.id.clone()),
            status: None,
            tag_ids: vec![ta.clone(), tb.clone()],
        })
        .await
        .unwrap();
    assert_eq!(either.len(), 3, "A、B、A+B 三条都应命中，无标签的不入选");

    let only_a = store
        .list_tasks(TaskFilter {
            vault_id: Some(vault.id.clone()),
            status: None,
            tag_ids: vec![ta],
        })
        .await
        .unwrap();
    assert_eq!(only_a.len(), 2);

    // 空筛选 = 不筛选
    let all = store
        .list_tasks(TaskFilter {
            vault_id: Some(vault.id.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(all.len(), 4);

    // 不存在的标签 id 不能变成「全表命中」
    let none = store
        .list_tasks(TaskFilter {
            vault_id: Some(vault.id.clone()),
            status: None,
            tag_ids: vec![new_id()],
        })
        .await
        .unwrap();
    assert!(none.is_empty());
}

#[tokio::test]
async fn duplicate_tag_reports_readable_conflict() {
    let (_dir, store) = setup().await;
    store.create_tag("工作".into(), None).await.unwrap();

    match store.create_tag("工作".into(), None).await {
        Err(Error::Conflict(msg)) => {
            assert!(msg.contains("工作"), "报错里要带上名字: {msg}");
            assert!(
                !msg.contains("UNIQUE constraint failed"),
                "不能把驱动原文抛给用户: {msg}"
            );
        }
        other => panic!("应返回 Conflict，实际: {other:?}"),
    }
}

#[tokio::test]
async fn deleting_vault_cascades_tasks_links_and_pomodoros() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("临时".into(), None).await.unwrap();

    let mut t = new_task(&vault.id, "带标签的任务");
    t.tag_names = vec!["重要".into()];
    let task = store.create_task(t).await.unwrap();

    let session = PomodoroSession {
        id: new_id(),
        task_id: Some(task.id.clone()),
        kind: PomodoroKind::Focus,
        planned_secs: 1500,
        actual_secs: 1500,
        started_at: now_ts(),
        ended_at: Some(now_ts()),
        finished: true,
    };
    store
        .insert_pomodoro_session(session)
        .await
        .expect("写番茄记录");

    let ids = vec![task.id.clone()];
    assert_eq!(
        store.pomodoros_for_tasks(ids.clone()).await.unwrap().len(),
        1
    );

    store.delete_vault(vault.id.clone()).await.expect("删清单");

    assert!(store.list_vaults().await.unwrap().is_empty());
    assert!(matches!(
        store.get_task(task.id.clone()).await,
        Err(Error::NotFound(_))
    ));
    // 中间表与番茄记录都必须跟着清掉（toasty 不会自动清理，见 ADR-0008 实测）
    assert!(
        store.tags_for_tasks(ids.clone()).await.unwrap().is_empty(),
        "task_tags 残留"
    );
    assert!(
        store.pomodoros_for_tasks(ids).await.unwrap().is_empty(),
        "番茄记录残留"
    );
    // 标签本身是全局的，不该被删
    assert_eq!(store.list_tags().await.unwrap().len(), 1);
}

#[tokio::test]
async fn deleting_task_keeps_other_links_intact() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("默认".into(), None).await.unwrap();

    let mut a = new_task(&vault.id, "任务 A");
    a.tag_names = vec!["共享".into()];
    let mut b = new_task(&vault.id, "任务 B");
    b.tag_names = vec!["共享".into()];
    let a = store.create_task(a).await.unwrap();
    let b = store.create_task(b).await.unwrap();

    store.delete_task(a.id.clone()).await.unwrap();

    let map = store
        .tags_for_tasks(vec![a.id, b.id.clone()])
        .await
        .unwrap();
    assert_eq!(map.len(), 1, "只剩 B 的关联");
    assert_eq!(map[&b.id].len(), 1);
    assert_eq!(map[&b.id][0].name, "共享");
}

#[tokio::test]
async fn settings_round_trip() {
    let (_dir, store) = setup().await;

    // 空库读出来应是默认值，而不是报错
    assert_eq!(store.load_settings().await.unwrap(), AppSettings::default());

    let wanted = AppSettings {
        topmost: true,
        show_completed: true,
        theme: toktok_core::ThemeChoice::Dark,
        opacity: 70,
        pomodoro: PomodoroConfig {
            focus_mins: 45,
            short_break_mins: 10,
            long_break_mins: 30,
            rounds_per_long_break: 3,
            notify: false,
        },
    };
    store.save_settings(wanted).await.expect("保存设置");
    assert_eq!(store.load_settings().await.unwrap(), wanted);

    // 覆盖写：改一个字段，其他字段不能被抹掉
    let mut next = wanted;
    next.topmost = false;
    store.save_settings(next).await.unwrap();
    let reloaded = store.load_settings().await.unwrap();
    assert!(!reloaded.topmost);
    assert_eq!(reloaded.pomodoro.focus_mins, 45);
}

#[tokio::test]
async fn export_contains_completed_tasks_only() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("工作".into(), None).await.unwrap();

    let mut done = new_task(&vault.id, "已完成");
    done.tag_names = vec!["周报".into()];
    let done = store.create_task(done).await.unwrap();
    let pending = store
        .create_task(new_task(&vault.id, "未完成"))
        .await
        .unwrap();

    store
        .set_task_status(done.id.clone(), TaskStatus::Completed)
        .await
        .unwrap();
    store
        .insert_pomodoro_session(PomodoroSession {
            id: new_id(),
            task_id: Some(done.id.clone()),
            kind: PomodoroKind::Focus,
            planned_secs: 1500,
            actual_secs: 1500,
            started_at: now_ts(),
            ended_at: Some(now_ts()),
            finished: true,
        })
        .await
        .unwrap();

    let export = store.export_vault(vault.id.clone()).await.expect("导出");
    assert_eq!(export.app, "toktok");
    assert_eq!(export.format_version, 3);
    assert_eq!(export.vault.name, "工作");
    assert_eq!(export.task_count, 1);
    assert_eq!(export.tasks[0].id, done.id);
    assert_eq!(export.tasks[0].tags[0].name, "周报");
    assert!(export.tasks[0].tags[0].color.starts_with('#'));
    assert_eq!(export.tasks[0].total_focus_secs, 1500);
    assert_eq!(export.tasks[0].pomodoros.len(), 1);
    assert_ne!(export.tasks[0].id, pending.id, "未完成任务不进导出");

    // 导出的 JSON 能序列化且带来源标识
    let json = toktok_core::export::to_json(&export).unwrap();
    assert!(json.contains("\"format_version\": 3"));
    assert!(json.contains("\"app\": \"toktok\""));
}

#[tokio::test]
async fn snapshot_matches_individual_queries() {
    let (_dir, store) = setup().await;
    let work = store.create_vault("工作".into(), None).await.unwrap();
    let home = store.create_vault("生活".into(), None).await.unwrap();

    store
        .create_task(new_task(&work.id, "写周报"))
        .await
        .unwrap();
    let done = store.create_task(new_task(&home.id, "买菜")).await.unwrap();
    store
        .set_task_status(done.id, TaskStatus::Completed)
        .await
        .unwrap();

    let snapshot = store
        .load_snapshot(TaskFilter {
            status: Some(TaskStatus::Active),
            ..Default::default()
        })
        .await
        .expect("取快照");

    assert_eq!(snapshot.vaults.len(), 2);
    assert_eq!(snapshot.total_active, 1);
    assert_eq!(snapshot.active_counts.get(&work.id), Some(&1));
    assert_eq!(snapshot.tasks.len(), 1, "只含进行中");
    assert_eq!(snapshot.tasks[0].title, "写周报");
    // 没有番茄记录时是空表，不是缺键
    assert!(snapshot.focus_totals.is_empty());
    let _: &HashMap<String, i64> = &snapshot.focus_totals;
}

#[tokio::test]
async fn ensure_tags_is_idempotent() {
    let (_dir, store) = setup().await;
    let ids = store
        .ensure_tags(vec!["甲".into(), "甲".into(), "  ".into(), "乙".into()])
        .await
        .expect("去重建标签");
    assert_eq!(ids.len(), 2, "重复与空白名应被折叠");

    let again = store
        .ensure_tags(vec!["甲".into(), "乙".into()])
        .await
        .unwrap();
    assert_eq!(again, ids, "同名标签应复用已有 id");
    assert_eq!(store.list_tags().await.unwrap().len(), 2);
}

#[tokio::test]
async fn import_export_restores_tasks_and_is_idempotent() {
    use toktok_core::export::{parse_export, to_json};

    let (_dir_a, source) = setup().await;
    let vault = source.create_vault("工作".into(), None).await.unwrap();
    let mut task = new_task(&vault.id, "要迁移的任务");
    task.tag_names = vec!["周报".into()];
    task.priority = Priority::High;
    let task = source.create_task(task).await.unwrap();
    source
        .set_task_status(task.id.clone(), TaskStatus::Completed)
        .await
        .unwrap();
    source
        .insert_pomodoro_session(PomodoroSession {
            id: new_id(),
            task_id: Some(task.id.clone()),
            kind: PomodoroKind::Focus,
            planned_secs: 1500,
            actual_secs: 1500,
            started_at: now_ts(),
            ended_at: Some(now_ts()),
            finished: true,
        })
        .await
        .unwrap();
    let file = source.export_vault(vault.id.clone()).await.unwrap();
    let json = to_json(&file).unwrap();

    // 导入到一台「新版本」的空库
    let (_dir_b, target) = setup().await;
    let parsed = parse_export(&json).expect("解析导出");
    let summary = target.import_export(parsed).await.expect("导入");
    assert!(summary.vault_created, "不存在的清单按名称新建");
    assert_eq!(summary.vault_name, "工作");
    assert_eq!(summary.imported, 1);
    assert_eq!(summary.skipped, 0);
    assert_eq!(summary.tags_created, 1);
    assert_eq!(summary.pomodoros, 1);

    let vaults = target.list_vaults().await.unwrap();
    let imported_vault = vaults.iter().find(|v| v.name == "工作").expect("清单已建");
    let tasks = target
        .list_tasks(TaskFilter {
            vault_id: Some(imported_vault.id.clone()),
            status: Some(TaskStatus::Completed),
            tag_ids: Vec::new(),
        })
        .await
        .unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "要迁移的任务");
    assert_eq!(tasks[0].priority, Priority::High);
    assert_eq!(tasks[0].tags.len(), 1);
    assert_eq!(tasks[0].tags[0].name, "周报");
    let totals = target
        .focus_totals(vec![tasks[0].id.clone()])
        .await
        .unwrap();
    assert_eq!(totals.get(&tasks[0].id), Some(&1500));

    // 重复导入：按 id 幂等跳过，不产生副本
    let again = target
        .import_export(parse_export(&json).unwrap())
        .await
        .unwrap();
    assert_eq!(again.imported, 0);
    assert_eq!(again.skipped, 1);
    let all = target.list_tasks(TaskFilter::default()).await.unwrap();
    assert_eq!(all.len(), 1);
}

#[tokio::test]
async fn import_fills_missing_fields_from_old_and_future_files() {
    use toktok_core::export::parse_export;

    let (_dir, store) = setup().await;

    // v1：标签是字符串数组、没有颜色/优先级/番茄钟；同时混入未来版本的新字段
    let old_json = r##"{
        "app": "ticktick-lite",
        "format_version": 1,
        "vault": { "id": "old-vault", "name": "旧清单" },
        "tasks": [
            { "id": "old-task", "title": "老任务", "tags": ["旧标签"], "created_at": "2026-01-01T00:00:00+00:00" },
            { "id": "future-task", "title": "未来任务", "priority": "urgent", "tags": [{"name": "未来标签", "color": "#30A46C", "extra": 1}], "future_field": true }
        ],
        "future_top": 42
    }"##;
    let summary = store
        .import_export(parse_export(old_json).unwrap())
        .await
        .expect("旧/未来格式都该能导入");
    assert_eq!(summary.imported, 2);
    assert_eq!(summary.skipped, 0);

    let tasks = store.list_tasks(TaskFilter::default()).await.unwrap();
    assert_eq!(tasks.len(), 2);
    let old = tasks.iter().find(|t| t.title == "老任务").unwrap();
    assert!(old.is_completed(), "导出任务按已完成导入");
    assert_eq!(old.priority, Priority::None, "未知/缺失优先级回落无");
    assert_eq!(old.tags[0].name, "旧标签");
    assert!(old.tags[0].color.is_some(), "缺颜色的标签按名字派生");

    let future = tasks.iter().find(|t| t.title == "未来任务").unwrap();
    assert_eq!(future.priority, Priority::None, "未知优先级不导致失败");
    assert_eq!(future.tags[0].name, "未来标签");
    assert_eq!(future.tags[0].color.as_deref(), Some("#30A46C"));
}

#[tokio::test]
async fn snapshot_includes_tags_without_tasks() {
    let (_dir, store) = setup().await;
    // BUG-0011 的数据层前提：没有任何任务关联的标签也必须出现在快照里
    store.create_tag("孤立标签".into(), None).await.unwrap();
    let snapshot = store
        .load_snapshot(TaskFilter::default())
        .await
        .expect("取快照");
    assert!(
        snapshot.tags.iter().any(|t| t.name == "孤立标签"),
        "未关联任务的标签不能被 list_tags 过滤掉"
    );
}

#[tokio::test]
async fn window_position_round_trips_without_touching_settings() {
    let (_dir, store) = setup().await;
    assert_eq!(store.load_window_pos().await.unwrap(), None);

    let wanted = AppSettings {
        opacity: 80,
        ..AppSettings::default()
    };
    store.save_settings(wanted).await.unwrap();
    store.save_window_pos(-1280, 360).await.unwrap();
    assert_eq!(store.load_window_pos().await.unwrap(), Some((-1280, 360)));
    assert_eq!(
        store.load_settings().await.unwrap(),
        wanted,
        "保存窗口位置不应覆盖其他设置"
    );

    store.save_window_pos(100, 200).await.unwrap();
    assert_eq!(store.load_window_pos().await.unwrap(), Some((100, 200)));
}

// ---------------------------------------------------------------------------
// 任务循环执行（REQ-0015，审阅结论 D1A / D2A / D3B / D4A / D5A / D6B / D7A）
// ---------------------------------------------------------------------------

fn recurring_input(vault_id: &str, title: &str, rule: RepeatRule) -> NewTask {
    NewTask {
        vault_id: vault_id.to_string(),
        title: title.to_string(),
        note: Some("固定备注".into()),
        priority: Priority::Medium,
        due_at: None, // 故意留空，验证自动补今天到期日
        tag_names: vec!["例行".into(), "工作".into()],
        repeat_rule: Some(rule),
    }
}

fn filter_active(vault_id: &str) -> TaskFilter {
    TaskFilter {
        vault_id: Some(vault_id.to_string()),
        status: Some(TaskStatus::Active),
        tag_ids: Vec::new(),
    }
}

fn filter_done(vault_id: &str) -> TaskFilter {
    TaskFilter {
        vault_id: Some(vault_id.to_string()),
        status: Some(TaskStatus::Completed),
        tag_ids: Vec::new(),
    }
}

#[tokio::test]
async fn recurrence_complete_archives_current_and_spawns_next_idempotently() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("例行".into(), None).await.unwrap();
    // 用按完成日期基准避免测试当天跨零点时日期不稳定；这里 Daily 按到期时间固定间隔 1
    let anchor = toktok_core::repeat::today_end_of_day_ts(now_ts());
    let rule = RepeatRule::preset(RepeatFreq::Daily, anchor);

    let t1 = store
        .create_task(recurring_input(&vault.id, "每日复盘", rule))
        .await
        .unwrap();
    assert!(t1.repeat_rule.is_some());
    assert!(t1.series_id.is_some());
    assert_eq!(t1.occurrence_index, Some(1));
    let first_due = t1.due_at.expect("开启循环自动补截止日期");
    assert!(first_due >= now_ts() - 60, "默认首次到期日应取今天");

    // 完成第 1 期 → 当期进已完成，下一期 active 出现，清单未完成计数不变（1）
    let out1 = store.complete_task(t1.id.clone()).await.unwrap();
    assert!(out1.changed);
    assert!(!out1.series_finished);
    let n1 = out1.next.expect("应生成下一期");
    assert_eq!(n1.series_id, t1.series_id);
    assert_eq!(n1.occurrence_index, Some(2));
    assert_eq!(n1.title, "每日复盘");
    assert_eq!(n1.priority, Priority::Medium);
    assert_eq!(n1.note.as_deref(), Some("固定备注"));
    assert_eq!(n1.tags.len(), 2);
    assert!(!n1.is_completed());
    assert!(n1.due_at.unwrap() > first_due, "下一期到期日严格晚于当期");

    // 对同一个旧 id 再点一次完成（连点/延迟回调）→ 幂等不重复派生
    let out_dup = store.complete_task(t1.id.clone()).await.unwrap();
    assert!(!out_dup.changed);
    assert!(out_dup.next.is_none());

    let active = store.list_tasks(filter_active(&vault.id)).await.unwrap();
    assert_eq!(active.len(), 1, "只应存在当期这一条未完成循环任务");
    assert_eq!(active[0].id, n1.id);
    assert_eq!(store.total_active_count().await.unwrap(), 1);
    let done = store.list_tasks(filter_done(&vault.id)).await.unwrap();
    assert_eq!(done.len(), 1, "当期完整保留在已完成列表");
    assert!(done[0].completed_at.is_some());
    assert_eq!(done[0].tags.len(), 2);

    // 完成循环任务后当期的番茄钟仍挂在旧期，新一期专注为 0
    let pomo = PomodoroSession {
        id: new_id(),
        task_id: Some(t1.id.clone()),
        kind: PomodoroKind::Focus,
        planned_secs: 1500,
        actual_secs: 1500,
        started_at: now_ts(),
        ended_at: Some(now_ts()),
        finished: true,
    };
    store.insert_pomodoro_session(pomo).await.unwrap();
    let snap_old = store.load_snapshot(filter_done(&vault.id)).await.unwrap();
    assert_eq!(snap_old.focus_totals.get(&t1.id).copied(), Some(1500));
    let snap_new = store.load_snapshot(filter_active(&vault.id)).await.unwrap();
    assert_eq!(snap_new.focus_totals.get(&n1.id).copied(), None);
}

#[tokio::test]
async fn recurrence_skip_and_terminate_keep_completed_history() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("例行".into(), None).await.unwrap();
    let rule = RepeatRule::preset(RepeatFreq::Daily, now_ts());
    let t1 = store
        .create_task(recurring_input(&vault.id, "喝水", rule))
        .await
        .unwrap();

    // 完成一次产生 1 条已完成历史 + 当期（第 2 期）
    let n1 = store
        .complete_task(t1.id.clone())
        .await
        .unwrap()
        .next
        .unwrap();
    // 跳过第 2 期 → 生成第 3 期，已完成历史仍只有 1 条，completed_count 不增加
    let n2 = store
        .skip_task_occurrence(n1.id.clone())
        .await
        .unwrap()
        .expect("跳过应生成下一期");
    assert_eq!(n2.occurrence_index, Some(3));
    assert_eq!(
        n2.repeat_rule.unwrap().completed_count,
        1,
        "跳过不增加完成次数（完成 1 次后跳过仍为 1）"
    );
    assert!(
        store.get_task(n1.id.clone()).await.is_err(),
        "被跳过的当期已移除"
    );
    assert_eq!(
        store
            .list_tasks(filter_done(&vault.id))
            .await
            .unwrap()
            .len(),
        1
    );

    // 终止循环：删掉当期且不生成下一期；已完成历史保留
    store.delete_task(n2.id.clone()).await.unwrap();
    assert_eq!(
        store
            .list_tasks(filter_active(&vault.id))
            .await
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        store
            .list_tasks(filter_done(&vault.id))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn recurrence_uncomplete_reverts_clean_next_and_blocks_modified_next() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("例行".into(), None).await.unwrap();
    let rule = RepeatRule::preset(RepeatFreq::Daily, now_ts());
    let t1 = store
        .create_task(recurring_input(&vault.id, "复盘", rule))
        .await
        .unwrap();

    // 场景 1：下一期未改动 → 取消完成自动撤回下一期、恢复当期
    let n1 = store
        .complete_task(t1.id.clone())
        .await
        .unwrap()
        .next
        .unwrap();
    let un = store.uncomplete_task(t1.id.clone()).await.unwrap();
    assert_eq!(un, UncompleteOutcome::Uncompleted);
    assert!(
        store.get_task(n1.id.clone()).await.is_err(),
        "未改动的下一期已撤回"
    );
    let cur = store.get_task(t1.id.clone()).await.unwrap();
    assert!(!cur.is_completed());
    assert_eq!(cur.repeat_rule.unwrap().completed_count, 0, "完成计数回退");

    // 场景 2：下一期被修改过 → 拒绝强行撤回
    let n2 = store
        .complete_task(t1.id.clone())
        .await
        .unwrap()
        .next
        .unwrap();
    let edit = TaskEdit {
        title: "改过下一期标题".into(),
        note: None,
        priority: Priority::Low,
        due_at: n2.due_at,
        vault_id: vault.id.clone(),
        tag_names: vec![],
        repeat_rule: n2.repeat_rule.clone(),
    };
    store.update_task(n2.id.clone(), edit).await.unwrap();
    let un2 = store.uncomplete_task(t1.id.clone()).await.unwrap();
    assert_eq!(un2, UncompleteOutcome::BlockedByNextModified);
    assert!(
        store.get_task(t1.id.clone()).await.unwrap().is_completed(),
        "被拒绝时当期仍保持已完成"
    );
    assert_eq!(
        store.get_task(n2.id.clone()).await.unwrap().title,
        "改过下一期标题"
    );

    // 场景 3：下一期未改标题但有关联番茄钟会话 → 同样拒绝
    let t_b = store
        .create_task(recurring_input(
            &vault.id,
            "读书",
            RepeatRule::preset(RepeatFreq::Daily, now_ts()),
        ))
        .await
        .unwrap();
    let nb = store
        .complete_task(t_b.id.clone())
        .await
        .unwrap()
        .next
        .unwrap();
    store
        .insert_pomodoro_session(PomodoroSession {
            id: new_id(),
            task_id: Some(nb.id.clone()),
            kind: PomodoroKind::Focus,
            planned_secs: 1500,
            actual_secs: 1500,
            started_at: now_ts(),
            ended_at: Some(now_ts()),
            finished: true,
        })
        .await
        .unwrap();
    assert_eq!(
        store.uncomplete_task(t_b.id).await.unwrap(),
        UncompleteOutcome::BlockedByNextModified
    );
}

#[tokio::test]
async fn recurrence_edit_scope_only_this_vs_all_occurrences() {
    let (_dir, store) = setup().await;
    let vault_a = store.create_vault("A".into(), None).await.unwrap();
    let vault_b = store.create_vault("B".into(), None).await.unwrap();
    let anchor = toktok_core::repeat::today_end_of_day_ts(now_ts());
    let rule = RepeatRule::preset(RepeatFreq::Daily, anchor);
    let t1 = store
        .create_task(recurring_input(&vault_a.id, "健身", rule.clone()))
        .await
        .unwrap();

    // 「仅本次」改成「临时出差任务」，换清单 B、换标签，改规则为每周
    let mut weekly = RepeatRule::preset(RepeatFreq::Weekly, now_ts());
    weekly.weekdays = vec![3];
    let edited_once = store
        .update_task_scoped(
            t1.id.clone(),
            TaskEdit {
                title: "临时出差任务".into(),
                note: Some("单次覆盖".into()),
                priority: Priority::Low,
                due_at: t1.due_at,
                vault_id: vault_b.id.clone(),
                tag_names: vec!["出差".into()],
                repeat_rule: Some(weekly),
            },
            EditScope::OnlyThis,
        )
        .await
        .unwrap();
    assert_eq!(edited_once.title, "临时出差任务");
    assert!(edited_once.repeat_rule.as_ref().unwrap().template.is_some());

    // 完成当期 → 下一期必须回到系列原模板（健身 / 清单 A / 每日 / 原标签），覆盖标记清空
    let out = store.complete_task(t1.id.clone()).await.unwrap();
    let next = out.next.unwrap();
    assert_eq!(next.title, "健身");
    assert_eq!(next.vault_id, vault_a.id);
    assert_eq!(next.priority, Priority::Medium);
    assert_eq!(next.note.as_deref(), Some("固定备注"));
    assert_eq!(next.tags.len(), 2);
    assert_eq!(next.repeat_rule.as_ref().unwrap().freq, RepeatFreq::Daily);
    assert!(next.repeat_rule.as_ref().unwrap().template.is_none());

    // 再对下一期选「所有循环」改标题与规则 → 后续期都用新模板
    let all_rule = RepeatRule::preset(RepeatFreq::Monthly, now_ts());
    store
        .update_task_scoped(
            next.id.clone(),
            TaskEdit {
                title: "月度复盘".into(),
                note: None,
                priority: Priority::High,
                due_at: next.due_at,
                vault_id: vault_a.id.clone(),
                tag_names: vec!["复盘".into()],
                repeat_rule: Some(all_rule),
            },
            EditScope::AllOccurrences,
        )
        .await
        .unwrap();
    let next2 = store
        .complete_task(next.id.clone())
        .await
        .unwrap()
        .next
        .unwrap();
    assert_eq!(next2.title, "月度复盘");
    assert_eq!(next2.priority, Priority::High);
    assert_eq!(
        next2.repeat_rule.as_ref().unwrap().freq,
        RepeatFreq::Monthly
    );
    assert!(next2.repeat_rule.as_ref().unwrap().template.is_none());

    // 「不重复」+ AllOccurrences → 解除系列，后续完成不再生成新待办
    store
        .update_task(
            next2.id.clone(),
            TaskEdit {
                title: "单次任务".into(),
                note: None,
                priority: Priority::None,
                due_at: next2.due_at,
                vault_id: vault_a.id.clone(),
                tag_names: vec![],
                repeat_rule: None,
            },
        )
        .await
        .unwrap();
    let fin = store.complete_task(next2.id.clone()).await.unwrap();
    assert!(fin.next.is_none() && !fin.series_finished);
}

#[tokio::test]
async fn recurrence_after_count_and_end_date_stop_correctly() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("计数".into(), None).await.unwrap();
    let mut rule = RepeatRule::preset(RepeatFreq::Daily, now_ts());
    rule.end = RepeatEnd::AfterCount { count: 2 };
    let t1 = store
        .create_task(recurring_input(&vault.id, "十次挑战的两步", rule))
        .await
        .unwrap();

    let r1 = store.complete_task(t1.id.clone()).await.unwrap();
    assert!(r1.next.is_some() && !r1.series_finished);
    let t2_id = r1.next.unwrap().id;
    let r2 = store.complete_task(t2_id).await.unwrap();
    assert!(r2.series_finished && r2.next.is_none());
    assert_eq!(
        store
            .list_tasks(filter_active(&vault.id))
            .await
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        store
            .list_tasks(filter_done(&vault.id))
            .await
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn recurrence_export_import_preserves_snapshot_without_spawning() {
    let (_dir, store) = setup().await;
    let vault = store.create_vault("导出源".into(), None).await.unwrap();
    let rule = RepeatRule::preset(RepeatFreq::Weekly, now_ts());
    let t1 = store
        .create_task(recurring_input(&vault.id, "周报", rule))
        .await
        .unwrap();
    store.complete_task(t1.id.clone()).await.unwrap();

    let export = store.export_vault(vault.id.clone()).await.unwrap();
    assert_eq!(export.format_version, 3);
    let completed_exported = export.tasks.iter().find(|t| t.id == t1.id).unwrap();
    assert!(
        completed_exported.repeat.is_some(),
        "已完成循环期导出带规则快照"
    );
    let json = toktok_core::export::to_json(&export).unwrap();
    assert!(json.contains("\"repeat\""));

    // 导入到干净库：已完成历史保留规则快照，但绝不派生任何 active 待办
    let (_dir2, store2) = setup().await;
    store2.import_export(export).await.unwrap();
    let active2 = store2.list_tasks(TaskFilter::default()).await.unwrap();
    assert!(
        active2.iter().all(|t| t.is_completed()),
        "导入后不得出现 active 循环待办"
    );
    let imported_done = store2.get_task(t1.id.clone()).await.unwrap();
    assert!(imported_done.is_completed());
    assert!(imported_done.repeat_rule.is_some());
    assert!(imported_done.series_id.is_none());

    // 未知字段（含未知顶层/任务字段）继续被忽略不报错（format_version 仍为 3）
    let with_unknown = json.replace("\"repeat\":", "\"some_future_field\":");
    let parsed = toktok_core::export::parse_export(&with_unknown).unwrap();
    assert_eq!(parsed.format_version, 3);
    assert!(parsed.tasks.iter().all(|t| t.repeat.is_none()));
}

#[tokio::test]
async fn v030_db_upgrades_and_old_migration_set_opens_upgraded_db() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    let url = format!("sqlite:{}", path.display());

    // 1) 用与 v0.3.0 二进制内嵌字节完全相同的 MigrationSet 建老库并应用 0000
    const OLD_MIGS: &[toasty::migration::MigrationFile] = &[toasty::migration::MigrationFile::new(
        3644891012651503043,
        "0000_init.sql",
        include_str!("../toasty/migrations/0000_init.sql"),
    )];
    const OLD_SET: toasty::migration::MigrationSet = toasty::migration::MigrationSet::new(OLD_MIGS);
    let db = toktok_store::connect_for_cli(&url).await.unwrap();
    OLD_SET.apply(&db).await.unwrap();

    // 插入 v0.3.0 风格的老任务（只写老列，不含循环三列）与设置
    let mut db_for_sql = db;
    toasty::sql::statement("INSERT INTO vaults (id, name, color, sort_order, created_at) VALUES ('v-old', '旧清单', NULL, 0, 1700000000)")
        .exec(&mut db_for_sql)
        .await
        .unwrap();
    toasty::sql::statement("INSERT INTO tasks (id, vault_id, title, note, priority, status, due_at, completed_at, sort_order, created_at, updated_at) VALUES ('t-old', 'v-old', '老任务', '旧备注', 0, 'active', NULL, NULL, 0, 1700000000, 1700000000)")
        .exec(&mut db_for_sql)
        .await
        .unwrap();
    drop(db_for_sql);

    // 2) 用新版 Store 打开 → 自动应用 0001 → 老任务原样保留、循环字段为 None
    let store = Store::open_async(&path).await.unwrap();
    let old_task = store.get_task("t-old".into()).await.unwrap();
    assert_eq!(old_task.title, "老任务");
    assert_eq!(old_task.note.as_deref(), Some("旧备注"));
    assert!(old_task.repeat_rule.is_none() && old_task.series_id.is_none());

    // 3) 老行上更新 / 建普通任务正常工作（省略新列的 SQL INSERT 也能跑）
    let mut new_n = new_task(&"v-old".to_string(), "新版普通任务");
    new_n.due_at = Some(now_ts());
    store.create_task(new_n).await.unwrap();
    assert_eq!(
        store
            .list_tasks(filter_active("v-old"))
            .await
            .unwrap()
            .len(),
        2
    );

    // 4) 降级门禁：把「只含 0000 的旧版迁移集合」再 apply 到已升级库上 → 必须成功不报错！
    let db_again = toktok_store::connect_for_cli(&url).await.unwrap();
    let report = OLD_SET
        .apply(&db_again)
        .await
        .expect("旧版迁移集合应能容忍库中已有的 0001 记录");
    assert_eq!(
        report.applied(),
        0,
        "旧版不应重复执行 0000，也不应误执行未知迁移"
    );
    drop(db_again);
    drop(store);
}
