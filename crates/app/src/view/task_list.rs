//! 任务列表：勾选完成、优先级色条、标签、截止日期、专注时长、行内操作。
//!
//! 控件一律走组件库：勾选框用 `Checkbox`、标签用 `Tag`、行内操作用 `Button`、
//! 空态用 `Empty`。自绘只剩两处——优先级色条/圆点（组件库没有「色条」这种东西）
//! 与整行的 flex 布局。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::{Task as CoreTask, TaskStatus};

use crate::theme_ext as tx;

use super::{RootView, format_due_short, is_overdue};

pub fn render_task_list(view: &RootView, cx: &mut Context<RootView>) -> Stateful<Div> {
    if view.tasks.is_empty() {
        return div()
            .id("task-scroll")
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                Empty::new().header(
                    EmptyHeader::new()
                        .title(EmptyTitle::new().child("今天没有任务"))
                        .description(EmptyDescription::new().child("在上方输入框回车即可添加")),
                ),
            );
    }

    let mut list = div()
        .id("task-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px_2()
        .pb_2();

    let mut last_priority: Option<toktok_core::Priority> = None;
    for task in &view.tasks {
        // 分组头：按优先级分段，组头比任务行粗一档（REQ-0005 §4）
        if last_priority != Some(task.priority) {
            let prio = task.priority;
            list =
                list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .pt_3()
                        .pb_1()
                        .child(
                            div()
                                .w_1()
                                .h_3()
                                .rounded_full()
                                .bg(tx::priority_color(prio)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tx::rgba(tx::TEXT_MUTED))
                                .child(prio.label()),
                        )
                        .child(div().text_xs().text_color(tx::rgba(tx::TEXT_FAINT)).child(
                            format!(
                                "{}",
                                view.tasks.iter().filter(|t| t.priority == prio).count()
                            ),
                        )),
                );
            last_priority = Some(prio);
        }
        let focus_secs = view.focus_totals.get(&task.id).copied().unwrap_or(0);
        list = list.child(render_task_row(task, focus_secs, &view.filter_tags, cx));
    }
    list
}

fn render_task_row(
    task: &CoreTask,
    focus_secs: i64,
    filter_tags: &[String],
    cx: &mut Context<RootView>,
) -> Stateful<Div> {
    let done = task.is_completed();

    // ---- 勾选框 ----
    let toggle_id = task.id.clone();
    let weak = cx.entity().downgrade();
    let checkbox = Checkbox::new(SharedString::from(format!("check-{}", task.id)))
        .checked(done)
        .small()
        .on_click(move |checked: &bool, _window, cx: &mut App| {
            let status = if *checked {
                TaskStatus::Completed
            } else {
                TaskStatus::Active
            };
            let id = toggle_id.clone();
            let _ = weak.update(cx, |this, cx| {
                this.set_task_status(id, status, cx);
            });
        });

    // ---- 标题 ----
    let title_color = if done { tx::TEXT_FAINT } else { tx::TEXT };
    let mut title_el = div()
        .flex_1()
        .min_w_0()
        .text_sm()
        .text_color(tx::rgba(title_color))
        // 单行 + 省略号：长标题不再把行内操作挤出可视区
        .truncate()
        .child(task.title.clone());
    if done {
        title_el = title_el.line_through();
    }

    // ---- 优先级圆点 ----
    let prio = task.priority;
    let prio_dot = div()
        .w_2()
        .h_2()
        .flex_shrink_0()
        .rounded_full()
        .bg(tx::priority_color(prio));

    // ---- 行内操作 ----
    let edit_id = task.id.clone();
    let del_id = task.id.clone();
    let del_title = task.title.clone();
    let mut actions = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap_1();

    #[cfg(feature = "pomodoro")]
    if !done {
        let pid = task.id.clone();
        let ptitle = task.title.clone();
        actions = actions.child(
            Button::new(SharedString::from(format!("focus-{}", task.id)))
                .label("▶")
                .ghost()
                .xsmall()
                .tooltip("开始专注")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pomodoro.update(cx, |p, cx| {
                        p.start_for_task(pid.clone(), ptitle.clone(), cx)
                    });
                    cx.notify();
                })),
        );
    }

    actions = actions
        .child(
            Button::new(SharedString::from(format!("edit-{}", task.id)))
                .label("✎")
                .ghost()
                .xsmall()
                .tooltip("编辑")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_task_editor(window, cx, Some(edit_id.clone()));
                })),
        )
        .child(
            Button::new(SharedString::from(format!("del-{}", task.id)))
                .label("✕")
                .ghost()
                .xsmall()
                .tooltip("删除")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_confirm_delete_task(cx, del_id.clone(), del_title.clone());
                })),
        );

    // ---- 元信息行（标签 / 截止 / 专注） ----
    let mut meta = div().flex().flex_row().items_center().gap_1().flex_wrap();
    let mut has_meta = false;
    for tag in &task.tags {
        has_meta = true;
        // chip 三色由标签色派生（ADR-0004），点一下即按该标签筛选
        let (bg, fg, border) = tx::tag_chip_colors(tag.color_hex());
        let active = filter_tags.iter().any(|id| id == &tag.id);
        let tag_id = tag.id.clone();
        meta = meta.child(
            div()
                .id(SharedString::from(format!("tag-{}-{}", task.id, tag.id)))
                .cursor_pointer()
                // Tag 是 RenderOnce，本身不带交互态，点按交给外层 div
                .when(active, |el| el.border_1().rounded_full().border_color(fg))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.toggle_filter_tag(tag_id.clone(), cx)),
                )
                .child(
                    Tag::custom(bg, fg, border)
                        .rounded_full()
                        .xsmall()
                        .child(tag.name.clone()),
                ),
        );
    }
    if let Some(due) = task.due_at {
        has_meta = true;
        let overdue = !done && is_overdue(due);
        meta = meta.child(
            div()
                .text_xs()
                .text_color(tx::rgba(if overdue { tx::OVERDUE } else { tx::TEXT_FAINT }))
                .child(format!("📅 {}", format_due_short(due))),
        );
    }
    if focus_secs > 0 {
        has_meta = true;
        meta = meta.child(
            div()
                .text_xs()
                .text_color(tx::rgba(tx::FOCUS))
                .child(format!("🍅 {}m", focus_secs / 60)),
        );
    }

    let border_color = if prio == toktok_core::Priority::None {
        tx::rgba(tx::BORDER)
    } else {
        tx::priority_color(prio)
    };

    let mut row = div()
        .id(SharedString::from(format!("task-{}", task.id)))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.0))
        .min_h(px(tx::ROW_H))
        .px_2()
        .py_1()
        .rounded_md()
        .border_l_2()
        .border_color(border_color)
        .hover(|s| s.bg(tx::rgba(tx::BG_HOVER)))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(checkbox)
                .child(prio_dot)
                .child(title_el)
                .child(actions),
        );
    if has_meta {
        row = row.child(meta.pl_6());
    }
    row
}
