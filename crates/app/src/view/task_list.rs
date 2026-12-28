//! 任务列表：虚拟滚动、优先级分组、勾选、标签、截止日期、专注时长。
//!
//! 控件一律走组件库：勾选框用 `Checkbox`、标签用 `Tag`、行内操作用 `Button`、
//! 空态用 `Empty`。自绘只剩优先级色条（组件库没有「色条」这种东西）与
//! 整行的 flex 布局。
//!
//! 虚拟化（REQ-0005 AC-5）：`v_virtual_list` 只问我们要可视区的索引，所以每
//! 一行的高度必须**精确**——这里按「有无元信息」给出两种定高，渲染时用 `h()`
//! 而不是 `min_h()` 强制对齐，否则滚动偏移会随行数增长而漂移。

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::v_virtual_list;
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::{Priority, Task as CoreTask, TaskStatus};

use crate::theme_ext as tx;

use super::{RootView, format_due_short, is_overdue};

/// 扁平化后的一行。分组头也算一行，虚拟列表只认索引。
#[derive(Debug, Clone, Copy)]
pub enum TaskRow {
    Header { priority: Priority, count: usize },
    Task { index: usize },
}

/// 把任务按优先级分段，展开成「组头 + 任务」的扁平序列。
pub fn build_rows(tasks: &[CoreTask], focus_totals: &HashMap<String, i64>) -> Vec<TaskRow> {
    let _ = focus_totals;
    let mut rows = Vec::with_capacity(tasks.len() + 4);
    let mut last: Option<Priority> = None;
    for (index, task) in tasks.iter().enumerate() {
        if last != Some(task.priority) {
            let count = tasks.iter().filter(|t| t.priority == task.priority).count();
            rows.push(TaskRow::Header {
                priority: task.priority,
                count,
            });
            last = Some(task.priority);
        }
        rows.push(TaskRow::Task { index });
    }
    rows
}

fn focus_of(task: &CoreTask, focus_totals: &HashMap<String, i64>) -> i64 {
    focus_totals.get(&task.id).copied().unwrap_or(0)
}

fn has_meta(task: &CoreTask, focus_secs: i64) -> bool {
    !task.tags.is_empty() || task.due_at.is_some() || task.repeat_rule.is_some() || focus_secs > 0
}

fn row_height(task: Option<&CoreTask>, focus_secs: i64) -> f32 {
    match task {
        None => tx::GROUP_H,
        Some(t) if has_meta(t, focus_secs) => tx::ROW_H_META,
        Some(_) => tx::ROW_H,
    }
}

pub fn render_task_list(
    view: &mut RootView,
    _window: &mut Window,
    cx: &mut Context<RootView>,
) -> AnyElement {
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
            )
            .into_any_element();
    }

    // 每行的尺寸：宽度对竖向虚拟列表无意义，高度必须与实际渲染一致
    let sizes: Vec<Size<Pixels>> = view
        .rows
        .iter()
        .map(|row| match row {
            TaskRow::Header { .. } => size(px(300.0), px(tx::GROUP_H)),
            TaskRow::Task { index } => {
                let task = &view.tasks[*index];
                let focus = focus_of(task, &view.focus_totals);
                size(px(300.0), px(row_height(Some(task), focus)))
            }
        })
        .collect();

    let scroll = view.task_scroll.clone();
    v_virtual_list(
        cx.entity().clone(),
        "task-list",
        Rc::new(sizes),
        |this, range, _window, cx| {
            range
                .map(|ix| render_row(this, ix, cx))
                .collect::<Vec<AnyElement>>()
        },
    )
    .track_scroll(&scroll)
    .into_any_element()
}

fn render_row(view: &RootView, ix: usize, cx: &mut Context<RootView>) -> AnyElement {
    match view.rows.get(ix) {
        Some(TaskRow::Header { priority, count }) => {
            render_group_header(*priority, *count).into_any_element()
        }
        Some(TaskRow::Task { index }) => {
            let Some(task) = view.tasks.get(*index) else {
                return div().into_any_element();
            };
            let focus = focus_of(task, &view.focus_totals);
            let height = row_height(Some(task), focus);
            render_task_row(task, focus, height, &view.filter_tags, cx).into_any_element()
        }
        None => div().into_any_element(),
    }
}

/// 分组头：色条 + 优先级名 + 计数，与任务行拉开一档（REQ-0005 §4）。
fn render_group_header(prio: Priority, count: usize) -> Div {
    div()
        .h(px(tx::GROUP_H))
        // BUG-0016：VirtualList 对每行调用 layout_as_root，auto 宽度会收缩成内容宽，
        // 必须显式 w_full() 才能占满视口宽度
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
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
        .child(
            div()
                .text_xs()
                .text_color(tx::rgba(tx::TEXT_FAINT))
                .child(format!("{count}")),
        )
}

fn render_task_row(
    task: &CoreTask,
    focus_secs: i64,
    height: f32,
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_confirm_delete_task(window, cx, del_id.clone(), del_title.clone());
                })),
        );

    // ---- 元信息行（标签 / 截止 / 专注）：单行不换行，超出裁切 ----
    const MAX_CHIPS: usize = 3;
    let mut meta = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_nowrap()
        .gap_1()
        .overflow_hidden()
        .h(px(18.0));
    let mut has = false;
    for tag in task.tags.iter().take(MAX_CHIPS) {
        has = true;
        // chip 三色由标签色派生（ADR-0004），点一下即按该标签筛选
        let (bg, fg, border) = tx::tag_chip_colors(tag.color_hex());
        let active = filter_tags.iter().any(|id| id == &tag.id);
        let tag_id = tag.id.clone();
        meta = meta.child(
            div()
                .id(SharedString::from(format!("tag-{}-{}", task.id, tag.id)))
                // BUG-0012：单个 chip 最宽 120px，放不下时收缩并截断名称，
                // 不能把整行撑出视口
                .min_w_0()
                .max_w(px(120.0))
                .flex_shrink_1()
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
                        .min_w_0()
                        .child(div().min_w_0().truncate().child(tag.name.clone())),
                ),
        );
    }
    if task.tags.len() > MAX_CHIPS {
        has = true;
        meta = meta.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(tx::rgba(tx::TEXT_FAINT))
                .child(format!("+{}", task.tags.len() - MAX_CHIPS)),
        );
    }
    // 调度组（循环 / 到期日期）与用户标签组分开：排在所有用户标签 chip 之后，
    // 且用额外左边距拉开组间距离（不与标签共用 4px 间距，避免被误读成标签 chip）。
    let has_tags = !task.tags.is_empty();
    if task.repeat_rule.is_some() {
        has = true;
        let due_text = task
            .due_at
            .map(format_due_short)
            .unwrap_or_else(|| "循环".to_string());
        let overdue = task.due_at.is_some_and(|d| !done && is_overdue(d));
        meta = meta.child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .when(has_tags, |d| d.ml_2())
                .child(div().text_xs().text_color(tx::rgba(tx::ACCENT)).child("↻"))
                .child(
                    div()
                        .text_xs()
                        .text_color(tx::rgba(if overdue { tx::OVERDUE } else { tx::TEXT_FAINT }))
                        .child(due_text),
                ),
        );
    } else if let Some(due) = task.due_at {
        has = true;
        let overdue = !done && is_overdue(due);
        meta = meta.child(
            div()
                .flex_shrink_0()
                .when(has_tags, |d| d.ml_2())
                .text_xs()
                .text_color(tx::rgba(if overdue { tx::OVERDUE } else { tx::TEXT_FAINT }))
                .child(format!("📅 {}", format_due_short(due))),
        );
    }
    if focus_secs > 0 {
        has = true;
        meta = meta.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(tx::rgba(tx::FOCUS))
                .child(format!("🍅 {}m", focus_secs / 60)),
        );
    }

    // 优先级在行上只由一根左侧色条表达：分组头已给出「圆点 + 名称 + 计数」，
    // 行内再放一个同色圆点属于三重冗余，而且它落在编辑热区里，容易被误读成
    // 按钮（REQ-0006）。无优先级时色条用普通描边色，不留痕迹。
    let prio = task.priority;
    let border_color = if prio == toktok_core::Priority::None {
        tx::rgba(tx::BORDER)
    } else {
        tx::priority_color(prio)
    };

    // 点标题进编辑（设计稿的交互承诺）。**不能把 on_click 挂在整个行上**：
    // gpui 的点击会向祖先冒泡，而 `cx.stop_propagation()` 挡不住祖先的
    // on_click（实测：取消删除确认后编辑框还在下面，见 BUG-0008），
    // 于是勾选框、▶ ✎ ✕、标签 chip 全被行级监听连累。
    // 热区因此只覆盖标题这一块（flex_1 撑满行内剩余宽度，标题短也好点）。
    let row_click_id = task.id.clone();

    // 高度写死：虚拟列表按同一套数值算偏移，`min_h` 会让实际高度与估算脱节
    let mut row = div()
        .id(SharedString::from(format!("task-{}", task.id)))
        .h(px(height))
        // BUG-0016：虚拟列表按根节点布局每行，不声明 w_full 时宽度=内容最大宽度，
        // 任务行的 hover 底色 / 外框就不会横向占满视口
        .w_full()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.0))
        .px_2()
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
                .child(
                    div()
                        .id(SharedString::from(format!("task-hit-{}", task.id)))
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_task_editor(window, cx, Some(row_click_id.clone()));
                        }))
                        .child(title_el),
                )
                .child(actions),
        );
    if has {
        row = row.child(meta.pl_6());
    }
    row
}
