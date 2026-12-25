//! 任务 / 清单编辑、JSON 导出选项、删除确认（REQ-0014 起为独立吸附窗口）。
//!
//! 全部以独立无边框 gpui 窗口打开，默认与主窗横向并排（自动左/右），可自由拖动，
//! 靠近主窗松手后自动磁吸对齐（底座见 [`super::dock`]）。表单状态放在各表单实体里，
//! 外层窗口视图只负责标题栏、内容容器与底部按钮。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::settings::ThemeChoice;
use toktok_core::{Priority, Tag as CoreTag, Task as CoreTask, Vault};

use crate::theme_ext as tx;

use super::{RootView, dock};

// ---------------------------------------------------------------------------
// 任务编辑器
// ---------------------------------------------------------------------------

/// 表单校验通过后交给 `RootView` 的数据。
pub struct TaskFormData {
    pub task_id: Option<String>,
    pub title: String,
    pub note: Option<String>,
    pub priority: Priority,
    pub due_at: Option<i64>,
    pub vault_id: String,
    pub tag_names: Vec<String>,
}

struct TaskEditorForm {
    owner: WeakEntity<RootView>,
    task_id: Option<String>,
    title: Entity<InputState>,
    note: Entity<InputState>,
    due: Entity<InputState>,
    tag_input: Entity<InputState>,
    selected_tags: Vec<String>,
    priority: Priority,
    vault_id: String,
    vaults: Vec<Vault>,
    all_tags: Vec<CoreTag>,
    error: Option<String>,
}

impl TaskEditorForm {
    #[allow(clippy::too_many_arguments)]
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        owner: WeakEntity<RootView>,
        task: Option<CoreTask>,
        vaults: Vec<Vault>,
        all_tags: Vec<CoreTag>,
        default_vault: String,
    ) -> Self {
        let (title_v, note_v, selected_tags, due_v, priority, vault_id) = match &task {
            Some(t) => (
                t.title.clone(),
                t.note.clone().unwrap_or_default(),
                t.tags.iter().map(|g| g.name.clone()).collect::<Vec<_>>(),
                t.due_at.map(super::format_date).unwrap_or_default(),
                t.priority,
                t.vault_id.clone(),
            ),
            None => (
                String::new(),
                String::new(),
                Vec::new(),
                String::new(),
                Priority::None,
                default_vault,
            ),
        };

        let title = cx.new(|cx| InputState::new(window, cx).placeholder("任务标题"));
        title.update(cx, |s, cx| s.set_value(title_v, window, cx));
        let note = cx.new(|cx| InputState::new(window, cx).placeholder("备注（可选）"));
        note.update(cx, |s, cx| s.set_value(note_v, window, cx));
        let due = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD（可选）"));
        due.update(cx, |s, cx| s.set_value(due_v, window, cx));
        let tag_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入标签名，回车添加"));

        // 标签输入框的回车只在本表单存活期间有效，订阅随实体一起释放
        cx.subscribe_in(&tag_input, window, |this, _input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_tag_input(window, cx);
            }
        })
        .detach();

        Self {
            owner,
            task_id: task.map(|t| t.id),
            title,
            note,
            due,
            tag_input,
            selected_tags,
            priority,
            vault_id,
            vaults,
            all_tags,
            error: None,
        }
    }

    fn toggle_tag(&mut self, name: String, cx: &mut Context<Self>) {
        match self.selected_tags.iter().position(|n| n == &name) {
            Some(pos) => {
                self.selected_tags.remove(pos);
            }
            None => self.selected_tags.push(name),
        }
        cx.notify();
    }

    /// 把输入框里的标签名加进已选（同名不重复），并清空输入框。
    fn commit_tag_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.tag_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        if !self.selected_tags.iter().any(|n| n == &name) {
            self.selected_tags.push(name);
        }
        self.tag_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    fn set_priority(&mut self, p: Priority, cx: &mut Context<Self>) {
        self.priority = p;
        cx.notify();
    }

    fn set_vault(&mut self, vault_id: String, cx: &mut Context<Self>) {
        self.vault_id = vault_id;
        cx.notify();
    }

    /// 校验并提交。返回 `true` 表示可以关闭窗口（已发起保存）。
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let title = self.title.read(cx).value().trim().to_string();
        let note = self.note.read(cx).value().trim().to_string();
        let due_text = self.due.read(cx).value().to_string();

        if title.is_empty() {
            self.error = Some("标题不能为空".to_string());
            cx.notify();
            return false;
        }
        let due_at = match super::parse_due(&due_text) {
            Ok(v) => v,
            Err(msg) => {
                self.error = Some(msg);
                cx.notify();
                return false;
            }
        };

        let data = TaskFormData {
            task_id: self.task_id.clone(),
            title,
            note: if note.is_empty() { None } else { Some(note) },
            priority: self.priority,
            due_at,
            vault_id: self.vault_id.clone(),
            tag_names: self.selected_tags.clone(),
        };
        let owner = self.owner.clone();
        match owner.update(cx, |view, cx| view.save_task_form(data, cx)) {
            Ok(()) => true,
            Err(_) => {
                self.error = Some("主窗口已关闭，无法保存".to_string());
                cx.notify();
                false
            }
        }
    }

    fn priority_row(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_row().gap_1().flex_wrap();
        for p in Priority::all() {
            let selected = self.priority == p;
            let button = Button::new(SharedString::from(format!("prio-{}", p.as_str())))
                .label(p.label().to_string())
                .xsmall()
                .rounded(px(999.0))
                .on_click(cx.listener(move |this, _, _, cx| this.set_priority(p, cx)));
            let button = if selected {
                let color = tx::priority_color(p);
                let solid: gpui::Hsla = color.into();
                button
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(solid)
                            .foreground(rgb(0xFFFFFF).into())
                            .hover(solid)
                            .active(solid),
                    )
                    .bg(color)
                    .text_color(rgb(0xFFFFFF))
                    .border_color(color)
            } else {
                button.ghost()
            };
            row = row.child(button);
        }
        row
    }

    fn vault_row(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_row().gap_1().flex_wrap();
        for vault in &self.vaults {
            let id = vault.id.clone();
            let selected = self.vault_id == vault.id;
            let button = Button::new(SharedString::from(format!("vault-pick-{}", vault.id)))
                .label(vault.name.clone())
                .xsmall()
                .rounded(px(999.0))
                .on_click(cx.listener(move |this, _, _, cx| this.set_vault(id.clone(), cx)));
            row = row.child(if selected {
                button.primary()
            } else {
                button.ghost()
            });
        }
        row
    }

    /// 已选 chip（点击移除）+ 可选 chip（点击加入）+ 新建输入框。
    fn tag_picker(&self, cx: &mut Context<Self>) -> Div {
        let mut selected_row = div().flex().flex_row().flex_wrap().gap_1().min_h(px(22.0));
        if self.selected_tags.is_empty() {
            selected_row = selected_row.child(
                div()
                    .text_xs()
                    .text_color(tx::rgba(tx::TEXT_FAINT))
                    .child("未选择标签"),
            );
        }
        for name in &self.selected_tags {
            let hex = self
                .all_tags
                .iter()
                .find(|t| &t.name == name)
                .map(|t| t.color_hex())
                .unwrap_or(tx::TEXT_MUTED);
            let (bg, fg, border) = tx::tag_chip_colors(hex);
            let owned = name.clone();
            selected_row = selected_row.child(
                div()
                    .id(SharedString::from(format!("sel-tag-{name}")))
                    .min_w_0()
                    .max_w(px(180.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(owned.clone(), cx)))
                    .child(
                        Tag::custom(bg, fg, border)
                            .rounded_full()
                            .xsmall()
                            .min_w_0()
                            .max_w(px(180.0))
                            .child(div().min_w_0().truncate().child(format!("✓ {name} ✕"))),
                    ),
            );
        }

        let mut avail_row = div().flex().flex_row().flex_wrap().gap_1();
        for tag in &self.all_tags {
            if self.selected_tags.iter().any(|n| n == &tag.name) {
                continue;
            }
            let owned = tag.name.clone();
            // 未选中的 chip 用透明底 + 中性描边：与已选的彩色底清晰区分（灰标签也不再混淆）
            avail_row = avail_row.child(
                div()
                    .id(SharedString::from(format!("opt-tag-{}", tag.id)))
                    .min_w_0()
                    .max_w(px(180.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(owned.clone(), cx)))
                    .child(
                        Tag::custom(
                            gpui::Hsla::default(),
                            tx::rgba(tx::TEXT_MUTED).into(),
                            tx::rgba(tx::BORDER).into(),
                        )
                        .rounded_full()
                        .xsmall()
                        .min_w_0()
                        .max_w(px(180.0))
                        .child(div().min_w_0().truncate().child(tag.name.clone())),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(selected_row)
            .child(avail_row)
            .child(Input::new(&self.tag_input).w_full())
    }
}

impl Render for TaskEditorForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut form = div()
            .id("task-editor-form")
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(field_label("标题"))
            .child(Input::new(&self.title).w_full())
            .child(field_label("备注"))
            .child(Input::new(&self.note).w_full())
            .child(field_label("标签"))
            .child(self.tag_picker(cx))
            .child(field_label("截止日期"))
            .child(Input::new(&self.due).w_full())
            .child(field_label("优先级"))
            .child(self.priority_row(cx))
            .child(field_label("所属清单"))
            .child(self.vault_row(cx));

        if let Some(err) = &self.error {
            form = form.child(
                div()
                    .text_xs()
                    .text_color(tx::rgba(tx::DANGER))
                    .child(err.clone()),
            );
        }
        form
    }
}

struct TaskEditorWindow {
    form: Entity<TaskEditorForm>,
}

impl Render for TaskEditorWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_edit = self.form.read(cx).task_id.is_some();
        let heading = if is_edit {
            "编辑任务"
        } else {
            "新建任务"
        };
        let form = self.form.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tx::rgba(tx::BG))
            .text_color(tx::rgba(tx::TEXT))
            .on_key_down(cx.listener(|_this, ev: &KeyDownEvent, window, _cx| {
                if ev.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .child(dock::secondary_header("task-editor-drag", heading))
            .child(
                div()
                    .id("task-editor-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_3()
                    .child(form),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("task-cancel")
                            .label("取消")
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("task-save")
                            .label("保存")
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.form.update(cx, |f, cx| f.submit(cx)) {
                                    window.remove_window();
                                }
                            })),
                    ),
            )
    }
}

/// 打开任务编辑窗口（独立吸附窗口）。`task` 为 `None` 时是新建。
#[allow(clippy::too_many_arguments)]
pub fn open_task_editor(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    task: Option<CoreTask>,
    vaults: Vec<Vault>,
    all_tags: Vec<CoreTag>,
    default_vault: String,
    topmost: bool,
    theme: ThemeChoice,
) {
    let heading = if task.is_some() {
        "编辑任务 - Toktok"
    } else {
        "新建任务 - Toktok"
    };
    let spec = dock::DockedSpec {
        title: heading,
        width: 420.0,
        height: 575.0,
        min_height: Some(420.0),
        resizable: true,
        topmost,
        theme,
    };
    let _ = dock::open_docked(
        main_window,
        spec,
        move |window, cx| {
            let form = cx.new(|cx| {
                TaskEditorForm::new(window, cx, owner, task, vaults, all_tags, default_vault)
            });
            let focus = form.read(cx).title.focus_handle(cx);
            focus.focus(window, cx);
            cx.new(|_cx| TaskEditorWindow { form })
        },
        cx,
    );
}

// ---------------------------------------------------------------------------
// 清单编辑
// ---------------------------------------------------------------------------

struct VaultEditorForm {
    owner: WeakEntity<RootView>,
    vault_id: Option<String>,
    name: Entity<InputState>,
    error: Option<String>,
}

impl VaultEditorForm {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        owner: WeakEntity<RootView>,
        vault_id: Option<String>,
        initial: String,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("清单名称"));
        name.update(cx, |s, cx| s.set_value(initial, window, cx));
        Self {
            owner,
            vault_id,
            name,
            error: None,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.error = Some("名称不能为空".to_string());
            cx.notify();
            return false;
        }
        let vault_id = self.vault_id.clone();
        let owner = self.owner.clone();
        match owner.update(cx, |view, cx| view.save_vault_form(vault_id, name, cx)) {
            Ok(()) => true,
            Err(_) => {
                self.error = Some("主窗口已关闭，无法保存".to_string());
                cx.notify();
                false
            }
        }
    }
}

struct VaultEditorWindow {
    form: Entity<VaultEditorForm>,
}

impl Render for VaultEditorWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = if self.form.read(cx).vault_id.is_some() {
            "重命名清单"
        } else {
            "新建清单"
        };

        let mut form = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(Input::new(&self.form.read(cx).name).w_full());
        if let Some(err) = &self.form.read(cx).error {
            form = form.child(
                div()
                    .text_xs()
                    .text_color(tx::rgba(tx::DANGER))
                    .child(err.clone()),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tx::rgba(tx::BG))
            .text_color(tx::rgba(tx::TEXT))
            .on_key_down(cx.listener(|_this, ev: &KeyDownEvent, window, _cx| {
                if ev.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .child(dock::secondary_header("vault-editor-drag", heading))
            .child(div().flex_1().min_h_0().px_4().py_3().child(form))
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .pb_3()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("vault-cancel")
                            .label("取消")
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(Button::new("vault-save").label("保存").primary().on_click(
                        cx.listener(|this, _, window, cx| {
                            if this.form.update(cx, |f, cx| f.submit(cx)) {
                                window.remove_window();
                            }
                        }),
                    )),
            )
    }
}

pub fn open_vault_editor(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    vault_id: Option<String>,
    initial: String,
    topmost: bool,
    theme: ThemeChoice,
) {
    let heading = if vault_id.is_some() {
        "重命名清单 - Toktok"
    } else {
        "新建清单 - Toktok"
    };
    let spec = dock::DockedSpec {
        title: heading,
        width: 360.0,
        height: 180.0,
        min_height: None,
        resizable: false,
        topmost,
        theme,
    };
    let _ = dock::open_docked(
        main_window,
        spec,
        move |window, cx| {
            let form = cx.new(|cx| VaultEditorForm::new(window, cx, owner, vault_id, initial));
            let focus = form.read(cx).name.focus_handle(cx);
            focus.focus(window, cx);
            cx.new(|_cx| VaultEditorWindow { form })
        },
        cx,
    );
}

// ---------------------------------------------------------------------------
// JSON 导出
// ---------------------------------------------------------------------------

struct ExportForm {
    owner: WeakEntity<RootView>,
    vaults: Vec<Vault>,
    vault_id: Option<String>,
    error: Option<String>,
}

impl ExportForm {
    fn new(owner: WeakEntity<RootView>, vaults: Vec<Vault>, initial: Option<String>) -> Self {
        Self {
            owner,
            vaults,
            vault_id: initial,
            error: None,
        }
    }

    /// 返回 `true` 表示已发起导出，可以关闭导出窗口（文件保存框挂在主窗 owner 下）。
    fn start_export(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(vault_id) = self.vault_id.clone() else {
            self.error = Some("请先选择要导出的清单".to_string());
            cx.notify();
            return false;
        };
        let owner = self.owner.clone();
        match owner.update(cx, |view, cx| view.export_vault(vault_id, cx)) {
            Ok(()) => true,
            Err(_) => {
                self.error = Some("主窗口已关闭，无法导出".to_string());
                cx.notify();
                false
            }
        }
    }
}

struct ExportWindow {
    form: Entity<ExportForm>,
}

impl Render for ExportWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vaults = self.form.read(cx).vaults.clone();
        let current_vault = self.form.read(cx).vault_id.clone();
        let mut row = div().flex().flex_row().gap_1().flex_wrap();
        for vault in &vaults {
            let id = vault.id.clone();
            let selected = current_vault.as_deref() == Some(vault.id.as_str());
            let button = Button::new(SharedString::from(format!("export-vault-{}", id)))
                .label(vault.name.clone())
                .xsmall()
                .rounded(px(999.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.form.update(cx, |f, cx| {
                        f.vault_id = Some(id.clone());
                        f.error = None;
                        cx.notify();
                    });
                }));
            row = row.child(if selected {
                button.primary()
            } else {
                button.ghost()
            });
        }

        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .text_xs()
                    .text_color(tx::rgba(tx::TEXT_MUTED))
                    .child("将该清单的全部已完成任务（含标签与番茄钟记录）导出为 JSON。"),
            )
            .child(row);
        if let Some(err) = &self.form.read(cx).error {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(tx::rgba(tx::DANGER))
                    .child(err.clone()),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tx::rgba(tx::BG))
            .text_color(tx::rgba(tx::TEXT))
            .on_key_down(cx.listener(|_this, ev: &KeyDownEvent, window, _cx| {
                if ev.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .child(dock::secondary_header("export-drag", "导出已完成任务"))
            .child(div().flex_1().min_h_0().px_4().py_3().child(body))
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .pb_3()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("export-cancel")
                            .label("取消")
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("export-go")
                            .label("选择位置并导出")
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.form.update(cx, |f, cx| f.start_export(cx)) {
                                    window.remove_window();
                                }
                            })),
                    ),
            )
    }
}

pub fn open_export(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    vaults: Vec<Vault>,
    initial: Option<String>,
    topmost: bool,
    theme: ThemeChoice,
) {
    let spec = dock::DockedSpec {
        title: "导出已完成任务 - Toktok",
        width: 420.0,
        height: 240.0,
        min_height: None,
        resizable: false,
        topmost,
        theme,
    };
    let _ = dock::open_docked(
        main_window,
        spec,
        move |_window, cx| {
            let form = cx.new(move |_cx| ExportForm::new(owner, vaults, initial));
            cx.new(|_cx| ExportWindow { form })
        },
        cx,
    );
}

// ---------------------------------------------------------------------------
// 删除确认
// ---------------------------------------------------------------------------

enum ConfirmAction {
    DeleteTask(String),
    DeleteVault(String),
}

struct ConfirmWindow {
    owner: WeakEntity<RootView>,
    heading: &'static str,
    message: String,
    action: ConfirmAction,
}

impl Render for ConfirmWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tx::rgba(tx::BG))
            .text_color(tx::rgba(tx::TEXT))
            .on_key_down(cx.listener(|_this, ev: &KeyDownEvent, window, _cx| {
                if ev.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .child(dock::secondary_header("confirm-drag", self.heading))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .text_color(tx::rgba(tx::TEXT))
                    .child(self.message.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .pb_3()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("confirm-cancel")
                            .label("取消")
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("confirm-ok")
                            .label("删除")
                            .danger()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let _ = this.owner.update(cx, |view, cx| match &this.action {
                                    ConfirmAction::DeleteTask(id) => {
                                        view.delete_task_now(id.clone(), cx)
                                    }
                                    ConfirmAction::DeleteVault(id) => {
                                        view.delete_vault_now(id.clone(), cx)
                                    }
                                });
                                window.remove_window();
                            })),
                    ),
            )
    }
}

pub fn confirm_delete_task(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    id: String,
    title: String,
    topmost: bool,
    theme: ThemeChoice,
) {
    open_confirm(
        main_window,
        cx,
        owner,
        "删除任务 - Toktok",
        "删除任务",
        format!("确定删除任务「{title}」吗？此操作不可撤销。"),
        ConfirmAction::DeleteTask(id),
        topmost,
        theme,
    );
}

pub fn confirm_delete_vault(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    id: String,
    name: String,
    topmost: bool,
    theme: ThemeChoice,
) {
    open_confirm(
        main_window,
        cx,
        owner,
        "删除清单 - Toktok",
        "删除清单",
        format!("确定删除清单「{name}」吗？其中的任务将一并删除。"),
        ConfirmAction::DeleteVault(id),
        topmost,
        theme,
    );
}

#[allow(clippy::too_many_arguments)]
fn open_confirm(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    window_title: &'static str,
    heading: &'static str,
    message: String,
    action: ConfirmAction,
    topmost: bool,
    theme: ThemeChoice,
) {
    let spec = dock::DockedSpec {
        title: window_title,
        width: 380.0,
        height: 190.0,
        min_height: None,
        resizable: false,
        topmost,
        theme,
    };
    let _ = dock::open_docked(
        main_window,
        spec,
        move |_window, cx| {
            cx.new(|_cx| ConfirmWindow {
                owner,
                heading,
                message,
                action,
            })
        },
        cx,
    );
}

// ---------------------------------------------------------------------------
// 共用构件
// ---------------------------------------------------------------------------

fn field_label(text: &str) -> Div {
    div()
        .text_xs()
        .text_color(tx::rgba(tx::TEXT_MUTED))
        .child(text.to_string())
}
