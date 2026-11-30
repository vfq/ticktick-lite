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
