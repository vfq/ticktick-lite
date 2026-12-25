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
use toktok_core::{AppSettings, Error, PomodoroConfig};
use toktok_store::{NewTask, Store, TaskEdit, TaskFilter};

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
