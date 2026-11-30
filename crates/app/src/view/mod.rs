//! 根视图：标题栏 + 清单栏 + 任务区 + 番茄钟浮层。
//!
//! 显示层约定（ADR-0008）：
//! - UI 线程不做任何 IO，读写全部经 [`RootView::submit`] 转到后台 tokio；
//! - 列表用虚拟滚动，只渲染可视区内的行（REQ-0005 AC-5）；
//! - 弹层一律走组件库的 `Dialog` / `AlertDialog`（[`dialogs`]）。

mod dialogs;
mod settings_window;
mod sidebar;
mod task_list;
mod titlebar;

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::VirtualListScrollHandle;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag as TagChip;
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::export::to_json;
use toktok_core::model::{Priority, TaskStatus, now_ts};
use toktok_core::{Tag, Task as CoreTask, Vault};
use toktok_store::{NewTask, Store, TaskEdit, TaskFilter};

use crate::platform;
use crate::settings_store::{SettingsChanged, SettingsStore};
use crate::theme_ext as tx;

use dialogs::TaskFormData;

#[cfg(feature = "pomodoro")]
use toktok_plugin_pomodoro::{PomodoroEvent, PomodoroPanel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

pub struct RootView {
    /// 读写层句柄。UI 线程上**不做任何 IO**，全部经 [`RootView::submit`] 转后台。
    pub(crate) store: Store,
    /// 设置单一真相：主窗与设置窗共享同一个实体
    pub(crate) settings: Entity<SettingsStore>,
    /// 已打开的设置窗口句柄（用于判活与去重）
    pub(crate) settings_window: Option<AnyWindowHandle>,
    pub(crate) vaults: Vec<Vault>,
    /// 全部标签（编辑器可选列表 + 筛选条显示名字），随 reload 刷新
    pub(crate) all_tags: Vec<Tag>,
    pub(crate) tasks: Vec<CoreTask>,
    /// 任务列表的扁平化视图（优先级分组头 + 任务行）。虚拟列表按它取索引，
    /// 高度也由它决定，所以必须与 `tasks` 同源更新。
    pub(crate) rows: Vec<task_list::TaskRow>,
    pub(crate) focus_totals: HashMap<String, i64>,
    pub(crate) vault_counts: HashMap<String, i64>,
    pub(crate) total_active: i64,
    pub(crate) filter_vault: Option<String>,
    /// 按标签筛选（OR 语义，空 = 不筛选）
    pub(crate) filter_tags: Vec<String>,
    /// 刷新代数。异步快照返回时若代数已变，说明期间又发起了新一次刷新，
    /// 这一份结果已经过期，直接丢弃——否则慢查询会覆盖新数据。
    data_gen: u64,
    pub(crate) quick_add: Entity<InputState>,
    /// 快速添加时选定的清单。`None` = 跟随当前清单筛选（无筛选则取第一个）
    pub(crate) quick_vault: Option<String>,
    /// 快速添加时选定的标签名。创建后清空，清单选择保留
    pub(crate) quick_tags: Vec<String>,
    /// 附加行是否该展开 = `quick_hover || quick_focus`。
    ///
    /// 不能只用焦点判断：点 chip 会让输入框失焦，若失焦即收起，chip 会在
    /// `mouse_down` 与 `mouse_up` 之间从元素树上消失，`mouse_up` 找不到目标，
    /// 点击永远不生效（实测：点一下 chip 整行消失，标签没选上）。
    /// 鼠标悬停是稳定的信号——点 chip 时鼠标一定在区域内。
    quick_hover: bool,
    quick_focus: bool,
    /// 虚拟列表的滚动位置：必须跨帧持有，否则每次 render 都会回到顶部
    pub(crate) task_scroll: VirtualListScrollHandle,
    pub(crate) toast: Option<(String, ToastKind)>,
    _toast_task: Option<Task<()>>,
    #[cfg(feature = "pomodoro")]
    pub(crate) pomodoro: Entity<PomodoroPanel>,
    _subs: Vec<Subscription>,
}

impl RootView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        store: Store,
        settings: Entity<SettingsStore>,
    ) -> Self {
        let quick_add =
            cx.new(|cx| InputState::new(window, cx).placeholder("添加任务，回车快速创建"));

        let mut subs: Vec<Subscription> = Vec::new();
        subs.push(
            cx.subscribe_in(&quick_add, window, |this, _input, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => this.quick_add_task(window, cx),
                    // 焦点进出决定「清单 / 标签」附加行是否展开
                    InputEvent::Focus => {
                        this.quick_focus = true;
                        cx.notify();
                    }
                    InputEvent::Blur => {
                        this.quick_focus = false;
                        cx.notify();
                    }
                    InputEvent::Change => {}
                }
            }),
        );

        // 设置变更（无论来自设置窗还是本窗）立刻生效：主题、置顶、列表、番茄钟时长
        subs.push(cx.subscribe_in(
            &settings,
            window,
            |this, _store, _event: &SettingsChanged, window, cx| {
                let s = this.settings.read(cx).get();
                tx::apply(s.theme, Some(&mut *window), cx);
                platform::set_topmost(window, s.topmost);
                this.sync_pomodoro_config(cx);
                this.reload(cx);
            },
        ));

        let initial_topmost = settings.read(cx).get().topmost;
        let initial_theme = settings.read(cx).get().theme;

        #[cfg(feature = "pomodoro")]
        let pomodoro = {
            let config = settings.read(cx).get().pomodoro;
            let panel = cx.new(|cx| PomodoroPanel::new(cx, store.clone(), config));
            subs.push(cx.subscribe_in(
                &panel,
                window,
                |this, _panel, event, _window, cx| match event {
                    PomodoroEvent::FocusSessionEnded { finished, .. } => {
                        this.reload(cx);
                        if *finished {
                            this.show_toast(
                                "一个专注时段已完成 🍅".to_string(),
                                ToastKind::Info,
                                cx,
                            );
                        }
                    }
                    PomodoroEvent::PhaseChanged => {}
                },
            ));
            panel
        };

        let mut view = Self {
            store,
            settings,
            settings_window: None,
            vaults: Vec::new(),
            all_tags: Vec::new(),
            tasks: Vec::new(),
            rows: Vec::new(),
            focus_totals: HashMap::new(),
            vault_counts: HashMap::new(),
            total_active: 0,
            filter_vault: None,
            filter_tags: Vec::new(),
            data_gen: 0,
            quick_add,
            quick_vault: None,
            quick_tags: Vec::new(),
            quick_hover: false,
            quick_focus: false,
            task_scroll: VirtualListScrollHandle::new(),
            toast: None,
            _toast_task: None,
            #[cfg(feature = "pomodoro")]
            pomodoro,
            _subs: subs,
        };
        // 启动时把数据库里的偏好真正应用到窗口上
        tx::apply(initial_theme, Some(window), cx);
        platform::set_topmost(window, initial_topmost);
        view.sync_pomodoro_config(cx);
        view.reload(cx);
        view
    }

    /// 把设置里的番茄钟参数推给插件（插件自己不做持久化读取以外的判断）。
    #[cfg(feature = "pomodoro")]
    fn sync_pomodoro_config(&mut self, cx: &mut Context<Self>) {
        let config = self.settings.read(cx).get().pomodoro;
        self.pomodoro
            .update(cx, |panel, cx| panel.apply_config(config, cx));
    }

    #[cfg(not(feature = "pomodoro"))]
    fn sync_pomodoro_config(&mut self, _cx: &mut Context<Self>) {}

    // ------------------------------------------------------------------
    // 与读写层的桥
    // ------------------------------------------------------------------

    /// 提交一次存储操作：后台线程执行，完成后回到 UI 线程跑 `after`。
    /// 这是显示层接触读写层的唯一入口，实现见 [`crate::bridge`]。
    pub(crate) fn submit<T, Fut, After>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Store) -> Fut + 'static,
        after: After,
    ) where
        T: 'static,
        Fut: Future<Output = toktok_core::Result<T>> + 'static,
        After: FnOnce(&mut Self, toktok_core::Result<T>, &mut Context<Self>) + 'static,
    {
        crate::bridge::submit(self.store.clone(), cx, work, after);
    }

    /// [`RootView::submit`] 需要窗口的版本。
    pub(crate) fn submit_in<T, Fut, After>(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(Store) -> Fut + 'static,
        after: After,
    ) where
        T: 'static,
        Fut: Future<Output = toktok_core::Result<T>> + 'static,
        After: FnOnce(&mut Self, toktok_core::Result<T>, &mut Window, &mut Context<Self>) + 'static,
    {
        crate::bridge::submit_in(self.store.clone(), window, cx, work, after);
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        settings_window::open_or_focus(
            &mut self.settings_window,
            cx,
            self.store.clone(),
            self.settings.clone(),
        );
    }

    /// 隐藏到托盘：主窗收进托盘，已打开的设置窗口一并关闭。
    ///
    /// 不"只是隐藏"设置窗：托盘只有"显示窗口"一个入口，隐藏后没法再把它叫回来，
    /// 会留下一个永远看不见的窗口。关闭是唯一确定的状态（REQ-0002 AC-7）。
    pub(crate) fn hide_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.settings_window.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
        platform::hide_window(window);
    }

    /// 标题栏番茄钟入口的文案（Idle 时是 🍅，计时中是倒计时）。
    #[cfg(feature = "pomodoro")]
    pub(crate) fn pomodoro_entry(&self, cx: &App) -> (String, bool) {
        self.pomodoro.read(cx).titlebar_label()
    }

    /// 点标题栏番茄钟图标：展开 / 收起浮层。
    #[cfg(feature = "pomodoro")]
    pub(crate) fn toggle_pomodoro(&mut self, cx: &mut Context<Self>) {
        self.pomodoro
            .update(cx, |panel, cx| panel.toggle_expanded(cx));
    }

    /// 切换任务完成状态。勾选框只需给「变成什么」，库层自会刷新完成时间与列表。
    pub(crate) fn set_task_status(
        &mut self,
        id: String,
        status: TaskStatus,
        cx: &mut Context<Self>,
    ) {
        self.submit(
            cx,
            move |store| async move { store.set_task_status(id, status).await },
            |this, result, cx| {
                if let Err(e) = result {
                    this.show_toast(format!("更新状态失败: {e}"), ToastKind::Error, cx);
                }
                this.reload(cx);
            },
        );
    }

    /// 从读写层重新加载清单 / 任务 / 专注统计。
    ///
    /// 一次取回整份快照，回来后如果期间已经发起过更新的刷新，就把这次结果丢掉。
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        let status = if self.settings.read(cx).get().show_completed {
            None
        } else {
            Some(TaskStatus::Active)
        };
        let filter = TaskFilter {
            vault_id: self.filter_vault.clone(),
            status,
            tag_ids: self.filter_tags.clone(),
        };
        self.data_gen = self.data_gen.wrapping_add(1);
        let generation = self.data_gen;

        self.submit(
            cx,
            move |store| async move { store.load_snapshot(filter).await },
            move |this, result, cx| {
                if this.data_gen != generation {
                    return; // 有更新的刷新在路上，这份快照已过期
                }
                match result {
                    Ok(snapshot) => {
                        this.vaults = snapshot.vaults;
                        this.all_tags = snapshot.tags;
                        this.vault_counts = snapshot.active_counts;
                        this.total_active = snapshot.total_active;
                        this.tasks = snapshot.tasks;
                        this.focus_totals = snapshot.focus_totals;
                        // 当前筛选的清单可能刚被删掉
                        if let Some(fid) = &this.filter_vault
                            && !this.vaults.iter().any(|v| &v.id == fid)
                        {
                            this.filter_vault = None;
                        }
                        // 附加行选中的清单同理，被删就退回「跟随筛选」
                        if let Some(qid) = &this.quick_vault
                            && !this.vaults.iter().any(|v| &v.id == qid)
                        {
                            this.quick_vault = None;
                        }
                        this.rows = task_list::build_rows(&this.tasks, &this.focus_totals);
                    }
                    Err(e) => log::error!("刷新列表失败: {e}"),
                }
                cx.notify();
            },
        );
    }

    fn quick_add_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.quick_add.read(cx).value().to_string();
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        // 落点优先级：附加行显式选的清单 > 当前清单筛选 > 第一个清单
        let vault_id = self
            .quick_vault
            .clone()
            .or_else(|| self.filter_vault.clone())
            .or_else(|| self.vaults.first().map(|v| v.id.clone()));
        let Some(vault_id) = vault_id else { return };
        let tag_names = self.quick_tags.clone();

        self.submit(
            cx,
            move |store| async move {
                store
                    .create_task(NewTask {
                        vault_id,
                        title,
                        note: None,
                        priority: Priority::None,
                        due_at: None,
                        tag_names,
                    })
                    .await
            },
            |this, result, cx| {
                if let Err(e) = result {
                    this.show_toast(format!("添加失败: {e}"), ToastKind::Error, cx);
                }
                this.reload(cx);
            },
        );
        // 清单保留（连续录入多半落在同一处），标签清空以免下一任务被误打标
        self.quick_tags.clear();
        self.quick_add
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn show_toast(&mut self, msg: String, kind: ToastKind, cx: &mut Context<Self>) {
        self.toast = Some((msg, kind));
        cx.notify();
        self._toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        }));
    }

    // ------------------------------------------------------------------
    // 对话框入口
    // ------------------------------------------------------------------

    /// 打开任务编辑器。编辑既有任务时先异步取回来再开层——表单要在创建时
    /// 就把输入框填好，否则会先闪一下空标题。
    pub(crate) fn open_task_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        task_id: Option<String>,
    ) {
        let owner = cx.entity().downgrade();
        let vaults = self.vaults.clone();
        let all_tags = self.all_tags.clone();
        let default_vault = self
            .filter_vault
            .clone()
            .or_else(|| self.vaults.first().map(|v| v.id.clone()))
            .unwrap_or_default();

        match task_id {
            None => {
                dialogs::open_task_editor(window, cx, owner, None, vaults, all_tags, default_vault)
            }
            Some(id) => {
                self.submit_in(
                    window,
                    cx,
                    move |store| async move { store.get_task(id).await },
                    move |this, result, window, cx| match result {
                        Ok(task) => dialogs::open_task_editor(
                            window,
                            cx,
                            owner,
                            Some(task),
                            vaults,
                            all_tags,
                            default_vault,
                        ),
                        Err(e) => {
                            this.show_toast(format!("读取任务失败: {e}"), ToastKind::Error, cx)
                        }
                    },
                );
            }
        }
    }

    pub(crate) fn open_vault_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        vault_id: Option<String>,
    ) {
        let initial = vault_id
            .as_ref()
            .and_then(|id| self.vaults.iter().find(|v| &v.id == id))
            .map(|v| v.name.clone())
            .unwrap_or_default();
        let owner = cx.entity().downgrade();
        dialogs::open_vault_editor(window, cx, owner, vault_id, initial);
    }

    pub(crate) fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vault_id = self
            .filter_vault
            .clone()
            .or_else(|| self.vaults.first().map(|v| v.id.clone()));
        let owner = cx.entity().downgrade();
        dialogs::open_export(window, cx, owner, self.vaults.clone(), vault_id);
    }

    pub(crate) fn open_confirm_delete_task(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        id: String,
        title: String,
    ) {
        let owner = cx.entity().downgrade();
        dialogs::confirm_delete_task(window, cx, owner, id, title);
    }

    pub(crate) fn open_confirm_delete_vault(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        id: String,
        name: String,
    ) {
        let owner = cx.entity().downgrade();
        dialogs::confirm_delete_vault(window, cx, owner, id, name);
    }

    // ------------------------------------------------------------------
    // 对话框动作（由表单实体回调）
    // ------------------------------------------------------------------

    /// 保存任务表单。`task_id` 有值即更新，否则新建。
    pub(crate) fn save_task_form(&mut self, data: TaskFormData, cx: &mut Context<Self>) {
        self.submit(
            cx,
            move |store| async move {
                match data.task_id {
                    Some(id) => store
                        .update_task(
                            id,
                            TaskEdit {
                                title: data.title,
                                note: data.note,
                                priority: data.priority,
                                due_at: data.due_at,
                                vault_id: data.vault_id,
                                tag_names: data.tag_names,
                            },
                        )
                        .await
                        .map(|_| ()),
                    None => store
                        .create_task(NewTask {
                            vault_id: data.vault_id,
                            title: data.title,
                            note: data.note,
                            priority: data.priority,
                            due_at: data.due_at,
                            tag_names: data.tag_names,
                        })
                        .await
                        .map(|_| ()),
                }
            },
            |this, result, cx| match result {
                Ok(()) => this.reload(cx),
                Err(e) => this.show_toast(format!("保存失败: {e}"), ToastKind::Error, cx),
            },
        );
    }

    pub(crate) fn save_vault_form(
        &mut self,
        vault_id: Option<String>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.submit(
            cx,
            move |store| async move {
                match vault_id {
                    Some(id) => store.rename_vault(id, name).await,
                    None => store.create_vault(name, None).await.map(|_| ()),
                }
            },
            |this, result, cx| match result {
                Ok(()) => this.reload(cx),
                Err(e) => this.show_toast(format!("保存失败: {e}"), ToastKind::Error, cx),
            },
        );
    }

    /// 选保存位置（阻塞的文件对话框，必须在 UI 线程）→ 后台导出 → toast 报结果。
    pub(crate) fn export_vault(&mut self, vault_id: String, cx: &mut Context<Self>) {
        let vault_name = self
            .vaults
            .iter()
            .find(|v| v.id == vault_id)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "export".to_string());
        let default_name = format!("toktok-{vault_name}-已完成.json");
        let Some(path) = rfd::FileDialog::new()
            .set_title("导出已完成任务为 JSON")
            .set_file_name(&default_name)
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        let shown = path.display().to_string();
        self.submit(
            cx,
            move |store| async move {
                let file = store.export_vault(vault_id).await?;
                let json = to_json(&file)?;
                std::fs::write(&path, json)?;
                Ok(shown)
            },
            |this, result, cx| match result {
                Ok(path) => this.show_toast(format!("已导出到 {path}"), ToastKind::Info, cx),
                Err(e) => this.show_toast(format!("导出失败: {e}"), ToastKind::Error, cx),
            },
        );
    }

    pub(crate) fn delete_task_now(&mut self, id: String, cx: &mut Context<Self>) {
        self.submit(
            cx,
            move |store| async move { store.delete_task(id).await },
            |this, result, cx| {
                if let Err(e) = result {
                    this.show_toast(format!("删除失败: {e}"), ToastKind::Error, cx);
                }
                this.reload(cx);
            },
        );
    }

    pub(crate) fn delete_vault_now(&mut self, id: String, cx: &mut Context<Self>) {
        if self.vaults.len() <= 1 {
            self.show_toast("至少保留一个清单".to_string(), ToastKind::Error, cx);
            return;
        }
        if self.filter_vault.as_deref() == Some(id.as_str()) {
            self.filter_vault = None;
        }
        if self.quick_vault.as_deref() == Some(id.as_str()) {
            self.quick_vault = None;
        }
        self.submit(
            cx,
            move |store| async move { store.delete_vault(id).await },
            |this, result, cx| {
                if let Err(e) = result {
                    this.show_toast(format!("删除失败: {e}"), ToastKind::Error, cx);
                }
                this.reload(cx);
            },
        );
    }

    // ------------------------------------------------------------------
    // 标签筛选
    // ------------------------------------------------------------------

    /// 点任务行上的标签 chip：按该标签筛选（再点一次取消）。
    pub(crate) fn toggle_filter_tag(&mut self, tag_id: String, cx: &mut Context<Self>) {
        match self.filter_tags.iter().position(|t| t == &tag_id) {
            Some(pos) => {
                self.filter_tags.remove(pos);
            }
            None => self.filter_tags.push(tag_id),
        }
        self.reload(cx);
    }

    pub(crate) fn clear_filter_tags(&mut self, cx: &mut Context<Self>) {
        self.filter_tags.clear();
        self.reload(cx);
    }

    // ------------------------------------------------------------------
    // 主区域
    // ------------------------------------------------------------------

    /// 快速添加的「清单 / 标签」附加行，只在输入框聚焦时出现（REQ-0008）。
    ///
    /// 这里选的是**新任务将要落到哪里、带哪些标签**，与左侧清单栏的「筛选」
    /// 是两件事，所以 chip 的选中态独立于 `filter_vault` / `filter_tags`；
    /// 只有用户没显式选过清单时（`quick_vault == None`）才跟随当前筛选。
    ///
    /// 点 chip 会让输入框失焦，若不把焦点还回去，附加行会在同一帧收起，
    /// 表现为「点一下 chip 就整行消失」。所以每次点完都重新聚焦输入框。
    fn render_quick_picker(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let effective_vault = self
            .quick_vault
            .clone()
            .or_else(|| self.filter_vault.clone())
            .or_else(|| self.vaults.first().map(|v| v.id.clone()));

        let mut row = div()
            .id("quick-picker")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .min_w_0()
            .overflow_x_scroll();

        for vault in &self.vaults {
            let id = vault.id.clone();
            let selected = effective_vault.as_deref() == Some(vault.id.as_str());
            let chip = Button::new(SharedString::from(format!("quick-vault-{}", vault.id)))
                .label(vault.name.clone())
                .xsmall()
                .rounded(px(999.0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // 再点已选中的就回到「跟随筛选」
                    this.quick_vault = if selected { None } else { Some(id.clone()) };
                    this.quick_add
                        .update(cx, |state, cx| state.focus(window, cx));
                    cx.notify();
                }));
            row = row.child(if selected {
                chip.primary()
            } else {
                chip.ghost()
            });
        }

        if !self.all_tags.is_empty() && !self.vaults.is_empty() {
            row = row.child(
                div()
                    .w(px(1.0))
                    .h(px(12.0))
                    .flex_shrink_0()
                    .bg(tx::rgba(tx::BORDER)),
            );
        }

        for tag in &self.all_tags {
            let name = tag.name.clone();
            let picked = self.quick_tags.iter().any(|n| n == &tag.name);
            // 未选中用中性灰：这里不承载标签色，选中才亮起来（与编辑器一致）
            let (bg, fg, border) = if picked {
                tx::tag_chip_colors(tag.color_hex())
            } else {
                tx::tag_chip_colors(tx::TEXT_MUTED)
            };
            row = row.child(
                div()
                    .id(SharedString::from(format!("quick-tag-{}", tag.id)))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        match this.quick_tags.iter().position(|n| n == &name) {
                            Some(pos) => {
                                this.quick_tags.remove(pos);
                            }
                            None => this.quick_tags.push(name.clone()),
                        }
                        this.quick_add
                            .update(cx, |state, cx| state.focus(window, cx));
                        cx.notify();
                    }))
                    .child(
                        TagChip::custom(bg, fg, border)
                            .rounded_full()
                            .xsmall()
                            .child(tag.name.clone()),
                    ),
            );
        }

        row
    }

    fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let total = self.tasks.len();
        let show_completed = self.settings.read(cx).get().show_completed;
        let toggle_label = if show_completed {
            "隐藏已完成"
        } else {
            "显示已完成"
        };

        // 输入框聚焦或鼠标停在快速添加区时才展开「清单 / 标签」附加行，
        // 不输入时把这 ~30px 还给列表
        let mut add_box = div()
            .id("quick-add-box")
            .p_2()
            .border_b_1()
            .border_color(tx::rgba(tx::BORDER))
            .flex()
            .flex_col()
            .gap_1()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.quick_hover != *hovered {
                    this.quick_hover = *hovered;
                    cx.notify();
                }
            }))
            .child(Input::new(&self.quick_add).w_full());
        if self.quick_hover || self.quick_focus {
            add_box = add_box.child(self.render_quick_picker(cx));
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(add_box)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(tx::rgba(tx::TEXT_MUTED))
                            .child(format!("{total} 项任务")),
                    )
                    .child(
                        div()
                            .id("toggle-completed")
                            .cursor_pointer()
                            .text_xs()
                            .text_color(tx::rgba(tx::ACCENT))
                            .hover(|s| s.text_color(tx::rgba(tx::ACCENT_HOVER)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.update(cx, |store, cx| {
                                    store.edit(cx, |s| s.show_completed = !s.show_completed)
                                });
                            }))
                            .child(toggle_label),
                    )
                    .child(
                        div()
                            .id("open-export")
                            .cursor_pointer()
                            .text_xs()
                            .text_color(tx::rgba(tx::ACCENT))
                            .hover(|s| s.text_color(tx::rgba(tx::ACCENT_HOVER)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_export(window, cx);
                            }))
                            .child("导出 JSON"),
                    ),
            )
            .child(self.render_filter_bar(cx))
            .child(task_list::render_task_list(self, window, cx))
    }

    /// 标签筛选条：仅在选中标签时出现，点 chip 取消该标签，点「清除」全清。
    fn render_filter_bar(&self, cx: &mut Context<Self>) -> Div {
        if self.filter_tags.is_empty() {
            return div();
        }
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px_3()
            .pb_1();
        row = row.child(
            div()
                .text_xs()
                .flex_shrink_0()
                .text_color(tx::rgba(tx::TEXT_FAINT))
                .child("按标签筛选"),
        );
        for id in &self.filter_tags {
            let found = self.all_tags.iter().find(|t| &t.id == id);
            let name = found.map(|t| t.name.clone()).unwrap_or_else(|| id.clone());
            let hex = found.map(|t| t.color_hex()).unwrap_or(tx::TEXT_MUTED);
            let (bg, fg, border) = tx::tag_chip_colors(hex);
            let tid = id.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("filter-{id}")))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(fg)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_filter_tag(tid.clone(), cx)),
                    )
                    .child(format!("{name} ✕")),
            );
        }
        row.child(
            div()
                .id("clear-tag-filter")
                .flex_shrink_0()
                .cursor_pointer()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(tx::rgba(tx::ACCENT))
                .hover(|s| s.text_color(tx::rgba(tx::ACCENT_HOVER)))
                .on_click(cx.listener(|this, _, _, cx| this.clear_filter_tags(cx)))
                .child("清除"),
        )
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 清单切换栏在上，任务区在下（小窗宽度有限，不用侧栏）
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(sidebar::render_vault_bar(self, cx))
            .child(self.render_main(window, cx));

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(tx::rgba(tx::BG))
            .text_color(tx::rgba(tx::TEXT))
            .child(titlebar::render_titlebar(self, window, cx));

        if let Some((msg, kind)) = &self.toast {
            let color = match kind {
                ToastKind::Info => tx::SUCCESS,
                ToastKind::Error => tx::DANGER,
            };
            root = root.child(
                div()
                    .px_3()
                    .py_1()
                    .bg(tx::rgba(color))
                    .text_xs()
                    .text_color(rgb(0xFFFFFF))
                    .child(msg.clone()),
            );
        }

        root = root.child(body);

        // 番茄钟浮层：仅在展开时挂上去，绝对定位到右下角，不参与主布局（REQ-0003）。
        #[cfg(feature = "pomodoro")]
        {
            if self.pomodoro.read(cx).is_expanded() {
                root = root.child(
                    div()
                        .absolute()
                        .right(px(12.0))
                        .bottom(px(12.0))
                        .w(px(320.0))
                        .child(self.pomodoro.clone()),
                );
            }
        }

        root
    }
}

// ---------------------------------------------------------------------------
// 日期工具
// ---------------------------------------------------------------------------

pub(crate) fn format_date(ts: i64) -> String {
    let utc =
        time::OffsetDateTime::from_unix_timestamp(ts).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let local = time::UtcOffset::current_local_offset()
        .map(|off| utc.to_offset(off))
        .unwrap_or(utc);
    format!(
        "{:04}-{:02}-{:02}",
        local.year(),
        local.month() as u8,
        local.day()
    )
}

pub(crate) fn format_due_short(ts: i64) -> String {
    let utc =
        time::OffsetDateTime::from_unix_timestamp(ts).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let local = time::UtcOffset::current_local_offset()
        .map(|off| utc.to_offset(off))
        .unwrap_or(utc);
    format!("{:02}-{:02}", local.month() as u8, local.day())
}

pub(crate) fn is_overdue(due_at: i64) -> bool {
    due_at < now_ts()
}

pub(crate) fn parse_due(s: &str) -> Result<Option<i64>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return Err("日期格式应为 YYYY-MM-DD".to_string());
    }
    let year: i32 = parts[0]
        .trim()
        .parse()
        .map_err(|_| "年份无效".to_string())?;
    let month: u8 = parts[1]
        .trim()
        .parse()
        .map_err(|_| "月份无效".to_string())?;
    let day: u8 = parts[2]
        .trim()
        .parse()
        .map_err(|_| "日期无效".to_string())?;
    let month = time::Month::try_from(month).map_err(|_| "月份应在 1-12 之间".to_string())?;
    let date =
        time::Date::from_calendar_date(year, month, day).map_err(|_| "日期不存在".to_string())?;
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let dt = date
        .with_hms(23, 59, 59)
        .map_err(|e| e.to_string())?
        .assume_offset(offset);
    Ok(Some(dt.unix_timestamp()))
}
