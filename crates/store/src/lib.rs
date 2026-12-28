//! Toktok 读写层。
//!
//! 职责：持有 `toasty::Db` 与一个 tokio runtime，对外只暴露 async 方法。
//! 显示层（gpui）是同步单线程的，不能直接 await tokio IO——它通过
//! `cx.spawn` 调用本 crate 的 async 方法，实际执行发生在自己的 runtime 上。
//! 详见 `docs/adr/ADR-0008-layered-store-toasty.md`。
//!
//! 两条硬约束：
//! 1. **本 crate 不依赖 gpui**，可脱离界面测试；
//! 2. **toasty 的类型不出这个 crate**，对外只有 `toktok_core` 的领域类型。

mod entity;
mod repo;

pub use repo::{
    CompleteOutcome, ImportSummary, NewTask, TagCount, TaskEdit, TaskFilter, UncompleteOutcome,
};

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use toasty::Db;
use tokio::runtime::{Handle, Runtime};
use tokio::sync::Mutex;

use toktok_core::export::{ExportFile, build_export};
use toktok_core::model::{PomodoroSession, Tag, Task, TaskStatus, Vault};
use toktok_core::repeat::EditScope;
use toktok_core::{AppSettings, Error, Result};

/// 编译期内嵌的迁移集合。生成方式见 `src/bin/migrate.rs`。
///
/// 用它而不是 `push_schema()`：后者每次都执行 `CREATE TABLE`，第二次启动会因
/// 「表已存在」直接失败（已实测），只能用于一次性测试库。
static MIGRATIONS: toasty::migration::MigrationSet = toasty::embed_migrations!();

macro_rules! models {
    () => {
        toasty::models!(
            entity::Vault,
            entity::Task,
            entity::Tag,
            entity::TaskTag,
            entity::PomodoroSession,
            entity::Setting
        )
    };
}

/// 供迁移 CLI 复用同一套模型注册，避免 schema 与代码脱节。
pub async fn connect_for_cli(url: &str) -> anyhow::Result<Db> {
    Ok(Db::builder().models(models!()).connect(url).await?)
}

/// 主视图一次刷新需要的全部数据。
///
/// 六个查询放在**同一次** `run` 里：只锁一次 `Db`、只跨线程一次。UI 每次重载
/// 只有一个 await，也就不会出现「清单已换、任务还是旧的」这种半新半旧的渲染。
#[derive(Debug, Clone, Default)]
pub struct ViewSnapshot {
    pub vaults: Vec<Vault>,
    pub tags: Vec<Tag>,
    pub active_counts: HashMap<String, i64>,
    pub total_active: i64,
    pub tasks: Vec<Task>,
    pub focus_totals: HashMap<String, i64>,
}

/// 读写层句柄。可 `Clone`（内部 `Arc`），在 UI 各处传递不会复制连接。
#[derive(Clone)]
pub struct Store {
    rt: Handle,
    db: Arc<Mutex<Db>>,
    /// 持有 runtime 本体：最后一个 `Store` 被 drop 时 runtime 才关闭。
    /// 单独放 `Handle` 不够——`Handle` 不延长 runtime 的生命周期。
    _runtime: Arc<RuntimeGuard>,
}

/// `Runtime` 的 drop 会**阻塞等待** worker 退出，在异步上下文里（测试、
/// 或在别的 runtime 里收尾）会直接 panic: "Cannot drop a runtime in a context
/// where blocking is not allowed"。这里统一改成后台收尾，退出时不等。
struct RuntimeGuard(Option<Runtime>);

impl RuntimeGuard {
    fn new(rt: Runtime) -> Self {
        Self(Some(rt))
    }
}

impl Drop for RuntimeGuard {
    fn drop(&mut self) {
        if let Some(rt) = self.0.take() {
            rt.shutdown_background();
        }
    }
}

/// 2 个 worker 够用：SQLite 是单写者，并发再高也只是排队。
fn build_runtime() -> Result<Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("toktok-store")
        .enable_all()
        .build()
        .map_err(|e| Error::Other(format!("创建 tokio runtime 失败: {e}")))
}

/// 拼连接串并确保父目录存在（首次启动时 `%APPDATA%` 下还没有我们的目录）。
fn db_url(path: &Path) -> Result<String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    Ok(format!("sqlite:{}", path.display()))
}

/// 连库并跑迁移，工作发生在本 crate 的 runtime 上。
async fn connect_on(handle: &Handle, url: String) -> Result<Db> {
    handle
        .spawn(async move {
            let db = Db::builder().models(models!()).connect(&url).await?;
            MIGRATIONS.apply(&db).await?;
            Ok::<_, toasty::Error>(db)
        })
        .await
        .map_err(|e| Error::Other(format!("存储任务失败: {e}")))?
        .map_err(|e| Error::Db(e.to_string()))
}

impl Store {
    /// 打开（必要时创建）数据库并把迁移跑到最新。
    ///
    /// 这是**唯一的阻塞调用**：在 UI 线程上执行，耗时是打开 SQLite 文件 + 应用迁移，
    /// 空库约几毫秒。之后的全部操作都走 async。
    ///
    /// 已经在异步上下文里（例如 `#[tokio::test]`）时不能用它——`block_on` 会 panic，
    /// 改用 [`Store::open_async`]。
    pub fn open(path: &Path) -> Result<Self> {
        let rt = build_runtime()?;
        let handle = rt.handle().clone();
        let url = db_url(path)?;
        let db = rt.block_on(connect_on(&handle, url))?;
        Ok(Self::new(rt, db))
    }

    /// 在已有 runtime 里打开，不阻塞调用线程。测试与嵌入场景用。
    pub async fn open_async(path: &Path) -> Result<Self> {
        let rt = build_runtime()?;
        let handle = rt.handle().clone();
        let url = db_url(path)?;
        let db = connect_on(&handle, url).await?;
        Ok(Self::new(rt, db))
    }

    fn new(rt: Runtime, db: Db) -> Self {
        Self {
            rt: rt.handle().clone(),
            db: Arc::new(Mutex::new(db)),
            _runtime: Arc::new(RuntimeGuard::new(rt)),
        }
    }

    /// 把一次操作送回 tokio runtime 执行。
    ///
    /// 关键点：`cx.spawn` 里的 future 跑在 gpui 的 executor 上（不是 tokio），
    /// 直接 await 数据库 IO 会因为「没有 reactor」而 panic。这里 `spawn` 到
    /// 自己的 runtime，UI 侧 await 的只是一个完成通知。
    async fn run<T, F, Fut>(&self, f: F) -> Result<T>
    where
        F: FnOnce(Arc<Mutex<Db>>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<T>> + Send,
        T: Send + 'static,
    {
        let db = self.db.clone();
        self.rt
            .spawn(async move { f(db).await })
            .await
            .map_err(|e| Error::Other(format!("存储任务失败: {e}")))?
    }

    /// 启动期专用：在 store 的 runtime 上**阻塞**跑一次。
    ///
    /// 只给 `main` 里窗口创建之前用（读设置、首启建默认清单）。一旦 UI 事件循环
    /// 跑起来就必须改用 `cx.spawn`，否则会卡住渲染线程。
    pub fn block_on<T>(&self, fut: impl std::future::Future<Output = T>) -> T {
        self.rt.block_on(fut)
    }

    // ── 清单 ────────────────────────────────────────────────

    pub async fn create_vault(&self, name: String, color: Option<String>) -> Result<Vault> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::create_vault(&mut db, &name, color.as_deref()).await
        })
        .await
    }

    pub async fn list_vaults(&self) -> Result<Vec<Vault>> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            repo::list_vaults(&mut db).await
        })
        .await
    }

    pub async fn get_vault(&self, id: String) -> Result<Vault> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::get_vault(&mut db, &id).await
        })
        .await
    }

    pub async fn rename_vault(&self, id: String, name: String) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::rename_vault(&mut db, &id, &name).await
        })
        .await
    }

    pub async fn delete_vault(&self, id: String) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::delete_vault(&mut db, &id).await
        })
        .await
    }

    pub async fn active_counts_by_vault(&self) -> Result<HashMap<String, i64>> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            repo::active_counts_by_vault(&mut db).await
        })
        .await
    }

    pub async fn total_active_count(&self) -> Result<i64> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            repo::total_active_count(&mut db).await
        })
        .await
    }

    // ── 任务 ────────────────────────────────────────────────

    pub async fn create_task(&self, input: NewTask) -> Result<Task> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::create_task(&mut db, input).await
        })
        .await
    }

    pub async fn get_task(&self, id: String) -> Result<Task> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::get_task(&mut db, &id).await
        })
        .await
    }

    pub async fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<Task>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::list_tasks(&mut db, &filter).await
        })
        .await
    }

    pub async fn update_task(&self, id: String, edit: TaskEdit) -> Result<Task> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::update_task(&mut db, &id, edit).await
        })
        .await
    }

    /// 按作用范围更新任务（D6B：仅本次 / 后续所有循环）。
    pub async fn update_task_scoped(
        &self,
        id: String,
        edit: TaskEdit,
        scope: EditScope,
    ) -> Result<Task> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::update_task_scoped(&mut db, &id, edit, scope).await
        })
        .await
    }

    /// 完成循环任务：归档当期并生成下一期（非循环任务也可用，等价普通完成）。
    pub async fn complete_task(&self, id: String) -> Result<CompleteOutcome> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::complete_task(&mut db, &id).await
        })
        .await
    }

    /// 取消完成（循环任务按 D4A 规则尝试撤回未改动的下一期）。
    pub async fn uncomplete_task(&self, id: String) -> Result<UncompleteOutcome> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::uncomplete_task(&mut db, &id).await
        })
        .await
    }

    /// 跳过本期循环，返回新生成的下一期（若循环因此结束返回 `None`）。
    pub async fn skip_task_occurrence(&self, id: String) -> Result<Option<Task>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::skip_task_occurrence(&mut db, &id).await
        })
        .await
    }

    pub async fn set_task_status(&self, id: String, status: TaskStatus) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::set_task_status(&mut db, &id, status).await
        })
        .await
    }

    pub async fn delete_task(&self, id: String) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::delete_task(&mut db, &id).await
        })
        .await
    }

    // ── 标签 ────────────────────────────────────────────────

    pub async fn list_tags(&self) -> Result<Vec<Tag>> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            repo::list_tags(&mut db).await
        })
        .await
    }

    pub async fn list_tags_with_counts(&self) -> Result<Vec<TagCount>> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            repo::list_tags_with_counts(&mut db).await
        })
        .await
    }

    pub async fn create_tag(&self, name: String, color: Option<String>) -> Result<Tag> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::create_tag(&mut db, &name, color.as_deref()).await
        })
        .await
    }

    pub async fn rename_tag(&self, id: String, name: String) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::rename_tag(&mut db, &id, &name).await
        })
        .await
    }

    pub async fn set_tag_color(&self, id: String, color: Option<String>) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::set_tag_color(&mut db, &id, color.as_deref()).await
        })
        .await
    }

    pub async fn delete_tag(&self, id: String) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::delete_tag(&mut db, &id).await
        })
        .await
    }

    pub async fn ensure_tags(&self, names: Vec<String>) -> Result<Vec<String>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::ensure_tags(&mut db, &names).await
        })
        .await
    }

    pub async fn set_task_tags(&self, task_id: String, tag_ids: Vec<String>) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::set_task_tags(&mut db, &task_id, &tag_ids).await
        })
        .await
    }

    pub async fn tags_for_tasks(&self, task_ids: Vec<String>) -> Result<HashMap<String, Vec<Tag>>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::tags_for_tasks(&mut db, &task_ids).await
        })
        .await
    }

    // ── 番茄钟 ──────────────────────────────────────────────

    pub async fn insert_pomodoro_session(&self, session: PomodoroSession) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::insert_pomodoro_session(&mut db, &session).await
        })
        .await
    }

    pub async fn finish_pomodoro_session(
        &self,
        id: String,
        actual_secs: i64,
        finished: bool,
    ) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::finish_pomodoro_session(&mut db, &id, actual_secs, finished).await
        })
        .await
    }

    pub async fn focus_totals(&self, task_ids: Vec<String>) -> Result<HashMap<String, i64>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::focus_totals(&mut db, &task_ids).await
        })
        .await
    }

    pub async fn pomodoros_for_tasks(
        &self,
        task_ids: Vec<String>,
    ) -> Result<HashMap<String, Vec<PomodoroSession>>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::pomodoros_for_tasks(&mut db, &task_ids).await
        })
        .await
    }

    // ── 视图快照 ────────────────────────────────────────────

    /// 一次取回主视图要渲染的全部数据（清单、标签、计数、任务、专注统计）。
    pub async fn load_snapshot(&self, filter: TaskFilter) -> Result<ViewSnapshot> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            let vaults = repo::list_vaults(&mut db).await?;
            let tags = repo::list_tags(&mut db).await?;
            let active_counts = repo::active_counts_by_vault(&mut db).await?;
            let total_active = repo::total_active_count(&mut db).await?;
            let tasks = repo::list_tasks(&mut db, &filter).await?;
            let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
            let focus_totals = repo::focus_totals(&mut db, &ids).await?;
            Ok(ViewSnapshot {
                vaults,
                tags,
                active_counts,
                total_active,
                tasks,
                focus_totals,
            })
        })
        .await
    }

    // ── 设置 ────────────────────────────────────────────────

    pub async fn load_settings(&self) -> Result<AppSettings> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            let pairs = repo::load_settings(&mut db).await?;
            Ok(AppSettings::from_pairs(&pairs))
        })
        .await
    }

    pub async fn save_settings(&self, settings: AppSettings) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            let pairs = settings.to_pairs();
            repo::save_settings(&mut db, &pairs).await
        })
        .await
    }

    /// 主窗最后位置；缺键或非法值返回 `None`。
    pub async fn load_window_pos(&self) -> Result<Option<(i32, i32)>> {
        self.run(|db| async move {
            let mut db = db.lock().await;
            repo::load_window_pos(&mut db).await
        })
        .await
    }

    /// 保存主窗最后位置（只写两个位置键，不碰其他设置）。
    pub async fn save_window_pos(&self, x: i32, y: i32) -> Result<()> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::save_window_pos(&mut db, x, y).await
        })
        .await
    }

    // ── 导出 ────────────────────────────────────────────────

    /// 组装某个清单的导出数据（只含已完成任务，含标签与番茄记录）。
    pub async fn export_vault(&self, vault_id: String) -> Result<ExportFile> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            let vault = repo::get_vault(&mut db, &vault_id).await?;
            let tasks = repo::list_tasks(
                &mut db,
                &TaskFilter {
                    vault_id: Some(vault_id.clone()),
                    status: Some(TaskStatus::Completed),
                    tag_ids: Vec::new(),
                },
            )
            .await?;
            let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
            let sessions = repo::pomodoros_for_tasks(&mut db, &ids).await?;
            Ok(build_export(&vault, &tasks, &sessions))
        })
        .await
    }

    /// 把 `parse_export` 解析出的导出文件写入数据库（REQ-0010）。
    ///
    /// 幂等：任务 id 已存在时跳过，重复导入同一份文件不会翻倍。
    pub async fn import_export(&self, file: ExportFile) -> Result<ImportSummary> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::import_export(&mut db, file).await
        })
        .await
    }
}
