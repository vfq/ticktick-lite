//! 对话框：任务编辑器 / 清单编辑 / JSON 导出 / 删除确认。
//!
//! 全部交给组件库的 `Dialog` / `AlertDialog`：遮罩、居中、Esc 关闭、焦点陷阱
//! 由组件负责（REQ-0005 AC-4）。内容放在**独立实体**里而不是 `RootView` 的字段：
//! `Dialog` 的 builder 是渲染闭包、可能被重复调用，只有实体才能在多次渲染之间
//! 保住输入框与已选项的状态（组件库文档明确要求持久实体在 open 之前创建）。

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{
    Button, ButtonCustomVariant, ButtonVariant, ButtonVariants as _,
};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::{Priority, Tag as CoreTag, Task as CoreTask, Vault};

use crate::theme_ext as tx;

use super::RootView;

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

pub struct TaskEditorForm {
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
        if self.selected_tags.iter().any(|n| n == &name) {
            // 已选时只清空输入框，不重复添加
        } else {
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

    /// 校验并提交。返回 `true` 表示可以关闭对话框（已发起保存）。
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
                self.error = Some("窗口已关闭，无法保存".to_string());
                cx.notify();
                false
            }
        }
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
            .max_h(px(430.0))
            .overflow_y_scroll()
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

impl TaskEditorForm {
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
                // 选中的胶囊要染成优先级色。**不能**用 gpui 的 `.hover()` 覆盖：
                // `Button::render` 内部始终会注册一次 hover 样式（组件库的注释
                // 说明这是刻意为之），再叠一次就 panic "hover style already set"。
                // 组件库给出的口子是 `ButtonCustomVariant`，hover/active 也在里面配。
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
    ///
    /// 用 chip 多选替代「逗号分隔文本框」：不必记住标签名，也不会因为多打
    /// 一个逗号造出重复标签。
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
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(owned.clone(), cx)))
                    .child(
                        Tag::custom(bg, fg, border)
                            .rounded_full()
                            .xsmall()
                            .min_w_0()
                            .max_w(px(180.0))
                            .child(div().min_w_0().truncate().child(format!("{name} ✕"))),
                    ),
            );
        }

        let mut avail_row = div().flex().flex_row().flex_wrap().gap_1();
        for tag in &self.all_tags {
            if self.selected_tags.iter().any(|n| n == &tag.name) {
                continue;
            }
            let owned = tag.name.clone();
            // 未选中的 chip 用中性灰：这里不承载标签色，点下去才变彩色
            let (bg, fg, border) = tx::tag_chip_colors(tx::TEXT_MUTED);
            avail_row = avail_row.child(
                div()
                    .id(SharedString::from(format!("opt-tag-{}", tag.id)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(owned.clone(), cx)))
                    .child(
                        Tag::custom(bg, fg, border)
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

/// 打开任务编辑器。`task` 为 `None` 时是新建。
pub fn open_task_editor(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    task: Option<CoreTask>,
    vaults: Vec<Vault>,
    all_tags: Vec<CoreTag>,
    default_vault: String,
) {
    let heading = if task.is_some() {
        "编辑任务"
    } else {
        "新建任务"
    };
    let form =
        cx.new(|cx| TaskEditorForm::new(window, cx, owner, task, vaults, all_tags, default_vault));

    // 只在首帧把焦点放到标题框；后续重建不要再抢焦点（组件库文档的约定）
    let initial_focus = Rc::new(Cell::new(true));
    let for_render = form.clone();
    let for_save = form.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        if initial_focus.replace(false) {
            for_render.read(cx).title.focus_handle(cx).focus(window, cx);
        }
        dialog
            .title(heading)
            .w(px(368.0))
            .child(for_render.clone())
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().trigger(|b| b.label("取消")))
                    .child(Button::new("task-save").label("保存").primary().on_click({
                        let form = for_save.clone();
                        move |_, window, cx| {
                            if form.update(cx, |f, cx| f.submit(cx)) {
                                window.close_dialog(cx);
                            }
                        }
                    })),
            )
            // Esc / 遮罩点击等同「取消」
            .on_cancel(|_, _, _| true)
    });
}

// ---------------------------------------------------------------------------
// 清单编辑
// ---------------------------------------------------------------------------

pub struct VaultEditorForm {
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
                self.error = Some("窗口已关闭，无法保存".to_string());
                cx.notify();
                false
            }
        }
    }
}

impl Render for VaultEditorForm {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut form = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(Input::new(&self.name).w_full());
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

pub fn open_vault_editor(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    vault_id: Option<String>,
    initial: String,
) {
    let heading = if vault_id.is_some() {
        "重命名清单"
    } else {
        "新建清单"
    };
    let form = cx.new(|cx| VaultEditorForm::new(window, cx, owner, vault_id, initial));

    let initial_focus = Rc::new(Cell::new(true));
    let for_render = form.clone();
    let for_save = form.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        if initial_focus.replace(false) {
            for_render.read(cx).name.focus_handle(cx).focus(window, cx);
        }
        dialog
            .title(heading)
            .w(px(320.0))
            .child(for_render.clone())
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().trigger(|b| b.label("取消")))
                    .child(Button::new("vault-save").label("保存").primary().on_click({
                        let form = for_save.clone();
                        move |_, window, cx| {
                            if form.update(cx, |f, cx| f.submit(cx)) {
                                window.close_dialog(cx);
                            }
                        }
                    })),
            )
            .on_cancel(|_, _, _| true)
    });
}

// ---------------------------------------------------------------------------
// JSON 导出
// ---------------------------------------------------------------------------

pub struct ExportForm {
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

    fn start_export(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(vault_id) = self.vault_id.clone() else {
            self.error = Some("请先选择要导出的清单".to_string());
            cx.notify();
            return false;
        };
        let owner = self.owner.clone();
        match owner.update(cx, |view, cx| view.export_vault(vault_id, window, cx)) {
            Ok(()) => true,
            Err(_) => {
                self.error = Some("窗口已关闭，无法导出".to_string());
                cx.notify();
                false
            }
        }
    }
}

impl Render for ExportForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().flex().flex_row().gap_1().flex_wrap();
        for vault in &self.vaults {
            let id = vault.id.clone();
            let selected = self.vault_id.as_deref() == Some(vault.id.as_str());
            let button = Button::new(SharedString::from(format!("export-vault-{}", vault.id)))
                .label(vault.name.clone())
                .xsmall()
                .rounded(px(999.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.vault_id = Some(id.clone());
                    this.error = None;
                    cx.notify();
                }));
            row = row.child(if selected {
                button.primary()
            } else {
                button.ghost()
            });
        }

        let mut form = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(
                div()
                    .text_xs()
                    .text_color(tx::rgba(tx::TEXT_MUTED))
                    .child("将该清单的全部已完成任务（含标签与番茄钟记录）导出为 JSON。"),
            )
            .child(row);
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

pub fn open_export(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    vaults: Vec<Vault>,
    initial: Option<String>,
) {
    let form = cx.new(move |_cx| ExportForm::new(owner, vaults, initial));
    let for_render = form.clone();
    let for_ok = form.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("导出已完成任务")
            .w(px(380.0))
            .child(for_render.clone())
            .footer(
                DialogFooter::new()
                    .child(DialogClose::new().trigger(|b| b.label("取消")))
                    .child(
                        Button::new("export-go")
                            .label("选择位置并导出")
                            .primary()
                            .on_click({
                                let form = for_ok.clone();
                                move |_, window, cx| {
                                    if form.update(cx, |f, cx| f.start_export(window, cx)) {
                                        window.close_dialog(cx);
                                    }
                                }
                            }),
                    ),
            )
            .on_cancel(|_, _, _| true)
    });
}

// ---------------------------------------------------------------------------
// 删除确认
// ---------------------------------------------------------------------------

pub fn confirm_delete_task(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    id: String,
    title: String,
) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        let owner = owner.clone();
        let id = id.clone();
        alert
            .confirm()
            .title("删除任务")
            .description(format!("确定删除任务「{title}」吗？此操作不可撤销。"))
            .ok_text("删除")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, _, cx| {
                let _ = owner.update(cx, |view, cx| view.delete_task_now(id.clone(), cx));
                true
            })
    });
}

pub fn confirm_delete_vault(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    id: String,
    name: String,
) {
    window.open_alert_dialog(cx, move |alert, _, _| {
        let owner = owner.clone();
        let id = id.clone();
        alert
            .confirm()
            .title("删除清单")
            .description(format!("确定删除清单「{name}」吗？其中的任务将一并删除。"))
            .ok_text("删除")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, _, cx| {
                let _ = owner.update(cx, |view, cx| view.delete_vault_now(id.clone(), cx));
                true
            })
    });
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
