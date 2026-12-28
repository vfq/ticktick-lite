//! 任务 / 清单编辑、JSON 导出选项、删除确认（REQ-0014 起为独立吸附窗口）。
//!
//! 全部以独立无边框 gpui 窗口打开，默认与主窗横向并排（自动左/右），可自由拖动，
//! 靠近主窗松手后自动磁吸对齐（底座见 [`super::dock`]）。表单状态放在各表单实体里，
//! 外层窗口视图只负责标题栏、内容容器与底部按钮。

use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::model::now_ts;
use toktok_core::repeat::{
    AdvanceKind, EditScope, InstancePayload, NthWeekday, RepeatBasis, RepeatEnd, RepeatFreq,
    RepeatRule, format_local_date, parse_end_date_ts, plan_next, today_end_of_day_ts,
};
use toktok_core::settings::ThemeChoice;
use toktok_core::{Priority, Tag as CoreTag, Task as CoreTask, Vault};

use crate::platform;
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
    pub repeat_rule: Option<RepeatRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepeatUiMode {
    Off,
    Preset(RepeatFreq),
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EndKind {
    Never,
    OnDate,
    AfterCount,
}

enum SubmitAction {
    Close,
    Stay,
    NeedScope,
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
    // ---- 循环规则编辑状态（REQ-0015）----
    repeat_mode: RepeatUiMode,
    orig_repeat_rule: Option<RepeatRule>,
    repeat_completed_count: u32,
    repeat_freq: RepeatFreq,
    repeat_interval: Entity<InputState>,
    repeat_basis: RepeatBasis,
    repeat_weekdays: Vec<u8>,
    repeat_month_nth_mode: bool,
    repeat_month_days: Vec<u8>,
    repeat_nth_num: i8,
    repeat_nth_weekday: u8,
    repeat_skip_weekends: bool,
    repeat_end_kind: EndKind,
    repeat_end_date: Entity<InputState>,
    repeat_end_count: Entity<InputState>,
    orig_fingerprint: String,
    pending_save: Option<TaskFormData>,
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
        let due_ts_initial = super::parse_due(&due_v)
            .ok()
            .flatten()
            .unwrap_or_else(|| today_end_of_day_ts(now_ts()));
        let due = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD（可选）"));
        due.update(cx, |s, cx| s.set_value(due_v, window, cx));
        let tag_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入标签名，回车添加"));
        let mut repeat_mode = RepeatUiMode::Off;
        let mut repeat_freq = RepeatFreq::Daily;
        let mut repeat_interval = 1u32;
        let mut repeat_basis = RepeatBasis::DueDate;
        let mut repeat_weekdays = vec![iso_wd(due_ts_initial)];
        let mut repeat_month_days = vec![day_of(due_ts_initial)];
        let mut repeat_month_nth_mode = false;
        let mut repeat_nth_num = 1i8;
        let mut repeat_nth_weekday = iso_wd(due_ts_initial);
        let mut repeat_skip_weekends = false;
        let mut repeat_end_kind = EndKind::Never;
        let mut repeat_end_date_s = String::new();
        let mut repeat_end_count_s = "10".to_string();
        let mut repeat_completed_count = 0u32;
        let orig_repeat_rule = task.as_ref().and_then(|t| t.repeat_rule.clone());

        if let Some(r) = &orig_repeat_rule {
            repeat_freq = r.freq;
            repeat_interval = r.interval;
            repeat_basis = r.basis;
            repeat_weekdays = if r.weekdays.is_empty() {
                vec![iso_wd(r.anchor_ts)]
            } else {
                r.weekdays.clone()
            };
            repeat_month_days = if r.month_days.is_empty() {
                vec![day_of(r.anchor_ts)]
            } else {
                r.month_days.clone()
            };
            if let Some(nw) = r.month_nth {
                repeat_month_nth_mode = true;
                repeat_nth_num = nw.nth;
                repeat_nth_weekday = nw.weekday;
            }
            repeat_skip_weekends = r.skip_weekends;
            repeat_completed_count = r.completed_count;
            match r.end {
                RepeatEnd::Never => repeat_end_kind = EndKind::Never,
                RepeatEnd::OnDate { ts } => {
                    repeat_end_kind = EndKind::OnDate;
                    repeat_end_date_s = format_local_date(ts);
                }
                RepeatEnd::AfterCount { count } => {
                    repeat_end_kind = EndKind::AfterCount;
                    repeat_end_count_s = count.to_string();
                }
            }
            // 简单预设形态则高亮对应预设胶囊，否则自动展开自定义面板展示完整参数
            let simple = r.interval == 1
                && r.basis == RepeatBasis::DueDate
                && !r.skip_weekends
                && matches!(r.end, RepeatEnd::Never);
            let due_wd = iso_wd(due_ts_initial);
            let due_day = day_of(due_ts_initial);
            repeat_mode = match r.freq {
                RepeatFreq::Daily if simple => RepeatUiMode::Preset(RepeatFreq::Daily),
                RepeatFreq::Weekly if simple && r.weekdays == vec![due_wd] => {
                    RepeatUiMode::Preset(RepeatFreq::Weekly)
                }
                RepeatFreq::Monthly
                    if simple && r.month_nth.is_none() && r.month_days == vec![due_day] =>
                {
                    RepeatUiMode::Preset(RepeatFreq::Monthly)
                }
                RepeatFreq::Yearly if simple => RepeatUiMode::Preset(RepeatFreq::Yearly),
                _ => RepeatUiMode::Custom,
            };
        }

        let repeat_interval_input = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        repeat_interval_input.update(cx, |s, cx| {
            s.set_value(repeat_interval.to_string(), window, cx)
        });
        let repeat_end_date = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        repeat_end_date.update(cx, |s, cx| s.set_value(repeat_end_date_s, window, cx));
        let repeat_end_count = cx.new(|cx| InputState::new(window, cx).placeholder("次数"));
        repeat_end_count.update(cx, |s, cx| s.set_value(repeat_end_count_s, window, cx));

        // 标签输入框的回车只在本表单存活期间有效，订阅随实体一起释放
        cx.subscribe_in(&tag_input, window, |this, _input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_tag_input(window, cx);
            }
        })
        .detach();

        let mut me = Self {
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
            repeat_mode,
            orig_repeat_rule,
            repeat_completed_count,
            repeat_freq,
            repeat_interval: repeat_interval_input,
            repeat_basis,
            repeat_weekdays,
            repeat_month_nth_mode,
            repeat_month_days,
            repeat_nth_num,
            repeat_nth_weekday,
            repeat_skip_weekends,
            repeat_end_kind,
            repeat_end_date,
            repeat_end_count,
            orig_fingerprint: String::new(),
            pending_save: None,
        };
        // 指纹在构造完成后计算，避免再搬一次字段
        if let Ok(data) = me.build_form_data(cx) {
            me.orig_fingerprint = fingerprint_of(&data);
        }
        me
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

    fn select_repeat_mode(&mut self, mode: RepeatUiMode, cx: &mut Context<Self>) {
        if let RepeatUiMode::Preset(f) = mode {
            self.repeat_freq = f;
            self.repeat_basis = RepeatBasis::DueDate;
        }
        self.repeat_mode = mode;
        self.error = None;
        cx.notify();
    }

    fn build_end(&self, cx: &App) -> Result<RepeatEnd, String> {
        match self.repeat_end_kind {
            EndKind::Never => Ok(RepeatEnd::Never),
            EndKind::OnDate => {
                let text = self.repeat_end_date.read(cx).value().to_string();
                match parse_end_date_ts(&text)? {
                    Some(ts) => Ok(RepeatEnd::OnDate { ts }),
                    None => Err("请填写结束日期（YYYY-MM-DD）".to_string()),
                }
            }
            EndKind::AfterCount => {
                let text = self.repeat_end_count.read(cx).value().trim().to_string();
                let count: u32 = text
                    .parse()
                    .map_err(|_| "循环次数需为 1–999 的整数".to_string())?;
                if !(1..=999).contains(&count) {
                    return Err("循环次数需在 1–999 之间".to_string());
                }
                Ok(RepeatEnd::AfterCount { count })
            }
        }
    }

    fn build_repeat_rule(
        &self,
        cx: &App,
        due_at: Option<i64>,
    ) -> Result<Option<RepeatRule>, String> {
        if self.repeat_mode == RepeatUiMode::Off {
            return Ok(None);
        }
        let anchor_ts = due_at.unwrap_or_else(|| today_end_of_day_ts(now_ts()));
        let end = self.build_end(cx)?;
        let rule = match self.repeat_mode {
            RepeatUiMode::Off => unreachable!(),
            RepeatUiMode::Preset(f) => {
                let mut r = RepeatRule::preset(f, anchor_ts);
                r.end = end;
                r.skip_weekends = self.repeat_skip_weekends;
                r.completed_count = self.repeat_completed_count;
                r
            }
            RepeatUiMode::Custom => {
                let interval_text = self.repeat_interval.read(cx).value().trim().to_string();
                let interval: u32 = if interval_text.is_empty() {
                    1
                } else {
                    interval_text
                        .parse()
                        .map_err(|_| "循环间隔需为 1–365 的整数".to_string())?
                };
                let due_basis = self.repeat_basis == RepeatBasis::DueDate;
                RepeatRule {
                    freq: self.repeat_freq,
                    interval,
                    basis: self.repeat_basis,
                    weekdays: if due_basis {
                        self.repeat_weekdays.clone()
                    } else {
                        Vec::new()
                    },
                    month_days: if due_basis {
                        self.repeat_month_days.clone()
                    } else {
                        Vec::new()
                    },
                    month_nth: if due_basis && self.repeat_month_nth_mode {
                        Some(NthWeekday {
                            nth: self.repeat_nth_num,
                            weekday: self.repeat_nth_weekday,
                        })
                    } else {
                        None
                    },
                    skip_weekends: self.repeat_skip_weekends,
                    end,
                    anchor_ts,
                    completed_count: self.repeat_completed_count,
                    template: None,
                }
            }
        };
        let rule = rule.normalized(anchor_ts);
        rule.validate()?;
        Ok(Some(rule))
    }

    fn build_form_data(&self, cx: &App) -> Result<TaskFormData, String> {
        let title = self.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            return Err("标题不能为空".to_string());
        }
        let note = self.note.read(cx).value().trim().to_string();
        let due_text = self.due.read(cx).value().to_string();
        let due_at = super::parse_due(&due_text)?;
        let repeat_rule = self.build_repeat_rule(cx, due_at)?;
        Ok(TaskFormData {
            task_id: self.task_id.clone(),
            title,
            note: if note.is_empty() { None } else { Some(note) },
            priority: self.priority,
            due_at,
            vault_id: self.vault_id.clone(),
            tag_names: self.selected_tags.clone(),
            repeat_rule,
        })
    }

    /// 点击「保存」：普通任务直接保存；循环任务有改动时交外层弹出「仅本次 / 所有循环」选择窗。
    fn submit(&mut self, cx: &mut Context<Self>) -> SubmitAction {
        match self.build_form_data(cx) {
            Ok(data) => {
                let fp = fingerprint_of(&data);
                let changed = fp != self.orig_fingerprint;
                if self.orig_repeat_rule.is_some() && changed {
                    self.pending_save = Some(data);
                    cx.notify();
                    return SubmitAction::NeedScope;
                }
                let ok = self.commit_data(data, EditScope::AllOccurrences, cx);
                if ok {
                    SubmitAction::Close
                } else {
                    SubmitAction::Stay
                }
            }
            Err(msg) => {
                self.error = Some(msg);
                cx.notify();
                SubmitAction::Stay
            }
        }
    }

    fn commit_pending(&mut self, scope: EditScope, cx: &mut Context<Self>) -> bool {
        let Some(data) = self.pending_save.take() else {
            return true;
        };
        self.commit_data(data, scope, cx)
    }

    fn commit_data(
        &mut self,
        data: TaskFormData,
        scope: EditScope,
        cx: &mut Context<Self>,
    ) -> bool {
        let owner = self.owner.clone();
        match owner.update(cx, |view, cx| view.save_task_form(data, scope, cx)) {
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

fn iso_wd(ts: i64) -> u8 {
    let date_s = super::format_date(ts);
    let parts: Vec<&str> = date_s.split('-').collect();
    let y: i32 = parts[0].parse().unwrap_or(2026);
    let m: u8 = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let d: u8 = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let month = time::Month::try_from(m).unwrap_or(time::Month::January);
    time::Date::from_calendar_date(y, month, d)
        .map(|dt| dt.weekday().number_from_monday())
        .unwrap_or(1)
}

fn day_of(ts: i64) -> u8 {
    let date_s = super::format_date(ts);
    date_s
        .split('-')
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
}

fn fingerprint_of(d: &TaskFormData) -> String {
    let rj = d
        .repeat_rule
        .as_ref()
        .and_then(RepeatRule::to_json)
        .unwrap_or_default();
    format!(
        "{}|{}|{:?}|{}|{:?}|{:?}|{}",
        d.title,
        d.note.clone().unwrap_or_default(),
        d.priority,
        d.vault_id,
        d.due_at,
        d.tag_names,
        rj
    )
}

fn mini_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let b = Button::new(id)
        .label(label)
        .xsmall()
        .rounded(px(999.0))
        .on_click(on_click);
    if selected { b.primary() } else { b.ghost() }
}

impl TaskEditorForm {
    fn toggle_weekday(&mut self, w: u8, cx: &mut Context<Self>) {
        match self.repeat_weekdays.iter().position(|x| *x == w) {
            Some(p) => {
                self.repeat_weekdays.remove(p);
            }
            None => self.repeat_weekdays.push(w),
        }
        cx.notify();
    }

    fn toggle_month_day(&mut self, d: u8, cx: &mut Context<Self>) {
        match self.repeat_month_days.iter().position(|x| *x == d) {
            Some(p) => {
                self.repeat_month_days.remove(p);
            }
            None => self.repeat_month_days.push(d),
        }
        cx.notify();
    }

    fn preview_lines(&self, cx: &App) -> Vec<(String, bool)> {
        if self.repeat_mode == RepeatUiMode::Off {
            return Vec::new();
        }
        let due_text = self.due.read(cx).value().to_string();
        let due_at = super::parse_due(&due_text).ok().flatten();
        match self.build_repeat_rule(cx, due_at) {
            Err(e) => vec![(format!("规则待完善：{e}"), true)],
            Ok(Some(rule)) => {
                let now = now_ts();
                let cur_due = due_at.unwrap_or_else(|| today_end_of_day_ts(now));
                let dummy = InstancePayload {
                    title: "预览".into(),
                    note: None,
                    priority: Priority::None,
                    vault_id: String::new(),
                    tag_names: Vec::new(),
                };
                let mut lines = Vec::new();
                match plan_next(&rule, &dummy, cur_due, now, AdvanceKind::Complete) {
                    Some(plan) => {
                        lines.push((
                            format!(
                                "{} · 下一次 {}",
                                rule.describe(),
                                format_local_date(plan.due_ts)
                            ),
                            false,
                        ));
                    }
                    None => {
                        lines.push((format!("{} · 本期完成后循环结束", rule.describe()), false));
                    }
                }
                if matches!(rule.end, RepeatEnd::AfterCount { .. }) {
                    lines.push(("满次数结束时按实际完成日 + 间隔推算下一期".into(), false));
                }
                if due_at.is_none() {
                    lines.push(("未填截止日期，开启循环保存时将默认设为今天".into(), false));
                }
                lines
            }
            Ok(None) => Vec::new(),
        }
    }

    fn repeat_section(&self, cx: &mut Context<Self>) -> Div {
        let presets: [(&'static str, &str, RepeatUiMode); 6] = [
            ("repeat-off", "不重复", RepeatUiMode::Off),
            (
                "repeat-daily",
                "每天",
                RepeatUiMode::Preset(RepeatFreq::Daily),
            ),
            (
                "repeat-weekly",
                "每周",
                RepeatUiMode::Preset(RepeatFreq::Weekly),
            ),
            (
                "repeat-monthly",
                "每月",
                RepeatUiMode::Preset(RepeatFreq::Monthly),
            ),
            (
                "repeat-yearly",
                "每年",
                RepeatUiMode::Preset(RepeatFreq::Yearly),
            ),
            ("repeat-custom", "自定义", RepeatUiMode::Custom),
        ];
        let mut preset_row = div().flex().flex_row().flex_wrap().gap_1();
        for (id, label, mode) in presets {
            let selected = self.repeat_mode == mode;
            preset_row = preset_row.child(mini_chip(
                id,
                label,
                selected,
                cx.listener(move |this, _, _, cx| this.select_repeat_mode(mode, cx)),
            ));
        }

        let mut section = div().flex().flex_col().gap_2().w_full().child(preset_row);

        if self.repeat_mode == RepeatUiMode::Custom {
            section = section.child(self.custom_repeat_panel(cx));
        }

        // 实时预览说明卡
        let previews = self.preview_lines(cx);
        if !previews.is_empty() {
            let mut card = div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_l_2()
                .border_color(tx::rgba(tx::ACCENT))
                .bg(tx::rgba(tx::BG_SUB));
            for (text, is_err) in previews {
                card = card.child(
                    div()
                        .text_xs()
                        .text_color(tx::rgba(if is_err { tx::DANGER } else { tx::TEXT_MUTED }))
                        .child(text),
                );
            }
            section = section.child(card);
        }

        // 跳过本次循环按钮（仅已存在的循环任务可见）
        if self.orig_repeat_rule.is_some()
            && let Some(tid) = self.task_id.clone()
        {
            section = section.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("repeat-skip-btn")
                            .label("跳过本次循环")
                            .ghost()
                            .xsmall()
                            .tooltip("不记为完成，直接推进到下一期")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let _ = this.owner.update(cx, |view, cx| {
                                    view.skip_task_now(tid.clone(), cx);
                                });
                                window.remove_window();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tx::rgba(tx::TEXT_FAINT))
                            .child("不记完成，直接到下一期"),
                    ),
            );
        }

        section
    }

    fn custom_repeat_panel(&self, cx: &mut Context<Self>) -> Div {
        let basis_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(field_label("循环方式"))
            .child(mini_chip(
                "basis-due",
                "按到期时间",
                self.repeat_basis == RepeatBasis::DueDate,
                cx.listener(|this, _, _, cx| {
                    this.repeat_basis = RepeatBasis::DueDate;
                    cx.notify();
                }),
            ))
            .child(mini_chip(
                "basis-done",
                "按完成日期",
                self.repeat_basis == RepeatBasis::CompletionDate,
                cx.listener(|this, _, _, cx| {
                    this.repeat_basis = RepeatBasis::CompletionDate;
                    cx.notify();
                }),
            ));

        let freqs = [
            (RepeatFreq::Daily, "天"),
            (RepeatFreq::Weekly, "周"),
            (RepeatFreq::Monthly, "月"),
            (RepeatFreq::Yearly, "年"),
        ];
        let mut freq_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(field_label("每"))
            .child(
                div()
                    .w(px(64.0))
                    .child(Input::new(&self.repeat_interval).w_full()),
            );
        for (f, label) in freqs {
            freq_row = freq_row.child(mini_chip(
                SharedString::from(format!("repeat-freq-{}", f.label())),
                label,
                self.repeat_freq == f,
                cx.listener(move |this, _, _, cx| {
                    this.repeat_freq = f;
                    cx.notify();
                }),
            ));
        }

        let mut panel = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(tx::rgba(tx::BORDER))
            .bg(tx::rgba(tx::BG_SUB))
            .child(basis_row)
            .child(freq_row);

        if self.repeat_basis == RepeatBasis::DueDate {
            match self.repeat_freq {
                RepeatFreq::Weekly => {
                    let mut wd_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(field_label("星期（可多选）"));
                    for w in 1u8..=7 {
                        wd_row = wd_row.child(mini_chip(
                            SharedString::from(format!("repeat-wd-{w}")),
                            repeat_day_short(w),
                            self.repeat_weekdays.contains(&w),
                            cx.listener(move |this, _, _, cx| this.toggle_weekday(w, cx)),
                        ));
                    }
                    panel = panel.child(wd_row);
                }
                RepeatFreq::Monthly => {
                    let mode_row = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(mini_chip(
                            "month-mode-day",
                            "按日期",
                            !self.repeat_month_nth_mode,
                            cx.listener(|this, _, _, cx| {
                                this.repeat_month_nth_mode = false;
                                cx.notify();
                            }),
                        ))
                        .child(mini_chip(
                            "month-mode-nth",
                            "按星期",
                            self.repeat_month_nth_mode,
                            cx.listener(|this, _, _, cx| {
                                this.repeat_month_nth_mode = true;
                                cx.notify();
                            }),
                        ));
                    panel = panel.child(mode_row);
                    if !self.repeat_month_nth_mode {
                        let mut grid = div().w_full().flex().flex_row().flex_wrap().gap_1();
                        for d in 1u8..=31 {
                            let selected = self.repeat_month_days.contains(&d);
                            grid = grid.child(
                                div()
                                    .id(SharedString::from(format!("month-day-{d}")))
                                    .w(px(36.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .text_xs()
                                    .cursor_pointer()
                                    .when(selected, |el| {
                                        el.bg(tx::rgba(tx::ACCENT))
                                            .text_color(rgb(0xFFFFFF))
                                            .font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .when(!selected, |el| {
                                        el.bg(tx::rgba(tx::BG))
                                            .border_1()
                                            .border_color(tx::rgba(tx::BORDER))
                                            .text_color(tx::rgba(tx::TEXT_MUTED))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_month_day(d, cx);
                                    }))
                                    .child(d.to_string()),
                            );
                        }
                        panel = panel.child(grid);
                    } else {
                        let nth_row = div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(field_label("第几个"));
                        let mut nth_row = nth_row;
                        for (nth, label) in [
                            (1i8, "第1"),
                            (2, "第2"),
                            (3, "第3"),
                            (4, "第4"),
                            (-1, "最后"),
                        ] {
                            nth_row = nth_row.child(mini_chip(
                                SharedString::from(format!("nth-{nth}")),
                                label,
                                self.repeat_nth_num == nth,
                                cx.listener(move |this, _, _, cx| {
                                    this.repeat_nth_num = nth;
                                    cx.notify();
                                }),
                            ));
                        }
                        let mut wd_row = div().flex().flex_row().flex_wrap().gap_1();
                        for w in 1u8..=7 {
                            wd_row = wd_row.child(mini_chip(
                                SharedString::from(format!("nth-wd-{w}")),
                                repeat_day_short(w),
                                self.repeat_nth_weekday == w,
                                cx.listener(move |this, _, _, cx| {
                                    this.repeat_nth_weekday = w;
                                    cx.notify();
                                }),
                            ));
                        }
                        panel = panel.child(nth_row).child(wd_row);
                    }
                }
                _ => {}
            }
        }

        // 跳过周末开关
        let weak = cx.entity().downgrade();
        let skip_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .child(field_label("跳过周末（顺延至周一）"))
            .child(
                Switch::new("repeat-skip-weekends")
                    .checked(self.repeat_skip_weekends)
                    .on_click(move |checked: &bool, _window, cx: &mut App| {
                        let v = *checked;
                        let _ = weak.update(cx, |this, cx| {
                            this.repeat_skip_weekends = v;
                            cx.notify();
                        });
                    }),
            );
        panel = panel.child(skip_row);

        // 结束条件
        let end_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(mini_chip(
                "end-never",
                "永不结束",
                self.repeat_end_kind == EndKind::Never,
                cx.listener(|this, _, _, cx| {
                    this.repeat_end_kind = EndKind::Never;
                    cx.notify();
                }),
            ))
            .child(mini_chip(
                "end-on-date",
                "截止日期",
                self.repeat_end_kind == EndKind::OnDate,
                cx.listener(|this, _, _, cx| {
                    this.repeat_end_kind = EndKind::OnDate;
                    cx.notify();
                }),
            ))
            .child(mini_chip(
                "end-after-count",
                "满次数结束",
                self.repeat_end_kind == EndKind::AfterCount,
                cx.listener(|this, _, _, cx| {
                    this.repeat_end_kind = EndKind::AfterCount;
                    cx.notify();
                }),
            ));
        panel = panel.child(end_row);

        match self.repeat_end_kind {
            EndKind::Never => {}
            EndKind::OnDate => {
                panel = panel.child(Input::new(&self.repeat_end_date).w_full());
            }
            EndKind::AfterCount => {
                panel = panel.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(field_label("共完成"))
                        .child(
                            div()
                                .w(px(80.0))
                                .child(Input::new(&self.repeat_end_count).w_full()),
                        )
                        .child(field_label("次后不再循环")),
                );
            }
        }

        panel
    }
}

fn repeat_day_short(w: u8) -> &'static str {
    match w {
        1 => "一",
        2 => "二",
        3 => "三",
        4 => "四",
        5 => "五",
        6 => "六",
        7 => "日",
        _ => "一",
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
            .child(field_label("重复执行"))
            .child(self.repeat_section(cx))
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
    scope_window: Option<AnyWindowHandle>,
    topmost: bool,
    theme: ThemeChoice,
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
                                match this.form.update(cx, |f, cx| f.submit(cx)) {
                                    SubmitAction::Close => window.remove_window(),
                                    SubmitAction::Stay => {}
                                    SubmitAction::NeedScope => {
                                        if let Some(h) = this.scope_window
                                            && h.update(cx, |_, w, _| w.activate_window()).is_ok()
                                        {
                                            return;
                                        }
                                        let editor_handle = window.window_handle();
                                        let form_weak = this.form.downgrade();
                                        this.scope_window = open_scope_window(
                                            window,
                                            editor_handle,
                                            form_weak,
                                            this.topmost,
                                            this.theme,
                                            cx,
                                        );
                                    }
                                }
                            })),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// 循环编辑「仅本次 / 所有循环」范围确认窗（D6B，独立吸附副窗，不阻塞消息循环）
// ---------------------------------------------------------------------------

struct ScopeWindow {
    form: WeakEntity<TaskEditorForm>,
    editor_handle: AnyWindowHandle,
    _guard: Task<()>,
}

impl Render for ScopeWindow {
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
            .child(dock::secondary_header("scope-drag", "应用范围"))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .child("这是循环任务，本次修改应用到哪一部分？")
                    .child(
                        div().text_xs().text_color(tx::rgba(tx::TEXT_MUTED)).child(
                            "「仅本次」保留后续期原有节奏；「所有循环」会同步更新后续期模板。",
                        ),
                    ),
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
                        Button::new("scope-cancel")
                            .label("取消")
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("scope-only-this")
                            .label("仅本次")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let ok = this
                                    .form
                                    .update(cx, |f, cx| f.commit_pending(EditScope::OnlyThis, cx))
                                    .unwrap_or(false);
                                if ok {
                                    window.remove_window();
                                    let _ =
                                        this.editor_handle.update(cx, |_, w, _| w.remove_window());
                                }
                            })),
                    )
                    .child(
                        Button::new("scope-all")
                            .label("所有循环")
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let ok = this
                                    .form
                                    .update(cx, |f, cx| {
                                        f.commit_pending(EditScope::AllOccurrences, cx)
                                    })
                                    .unwrap_or(false);
                                if ok {
                                    window.remove_window();
                                    let _ =
                                        this.editor_handle.update(cx, |_, w, _| w.remove_window());
                                }
                            })),
                    ),
            )
    }
}

fn open_scope_window(
    editor_window: &Window,
    editor_handle: AnyWindowHandle,
    form: WeakEntity<TaskEditorForm>,
    topmost: bool,
    theme: ThemeChoice,
    cx: &mut App,
) -> Option<AnyWindowHandle> {
    let spec = dock::DockedSpec {
        title: "循环修改范围 - Toktok",
        width: 400.0,
        height: 200.0,
        min_height: None,
        resizable: false,
        topmost,
        theme,
    };
    let opened = dock::open_centered_on_host(
        editor_window,
        spec,
        move |window, cx| {
            let own_handle = window.window_handle();
            let guard = cx.spawn(async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    // 编辑器窗口被关闭或隐藏时，本确认窗一并关闭，不留孤儿窗口
                    if editor_handle
                        .update(cx, |_, w, _| platform::is_window_visible(w))
                        .ok()
                        != Some(true)
                    {
                        let _ = own_handle.update(cx, |_, w, _| w.remove_window());
                        break;
                    }
                }
            });
            cx.new(|_cx| ScopeWindow {
                form,
                editor_handle,
                _guard: guard,
            })
        },
        cx,
    );
    match opened {
        Ok((handle, _)) => Some(handle),
        Err(e) => {
            log::error!("打开循环范围确认窗失败: {e}");
            None
        }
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
        height: 660.0,
        min_height: Some(480.0),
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
            cx.new(|_cx| TaskEditorWindow {
                form,
                scope_window: None,
                topmost,
                theme,
            })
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
    /// D5A：循环任务的「跳过本次」动作 id；Some 时确认窗渲染三按钮
    skip_task_id: Option<String>,
}

impl Render for ConfirmWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut buttons = div()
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
            );
        if let Some(skip_id) = &self.skip_task_id {
            let sid = skip_id.clone();
            buttons = buttons.child(Button::new("confirm-skip").label("跳过本次").on_click(
                cx.listener(move |this, _, window, cx| {
                    let _ = this.owner.update(cx, |view, cx| {
                        view.skip_task_now(sid.clone(), cx);
                    });
                    window.remove_window();
                }),
            ));
        }
        let ok_label = if self.skip_task_id.is_some() {
            "终止循环"
        } else {
            "删除"
        };
        buttons = buttons.child(Button::new("confirm-ok").label(ok_label).danger().on_click(
            cx.listener(|this, _, window, cx| {
                let _ = this.owner.update(cx, |view, cx| match &this.action {
                    ConfirmAction::DeleteTask(id) => view.delete_task_now(id.clone(), cx),
                    ConfirmAction::DeleteVault(id) => view.delete_vault_now(id.clone(), cx),
                });
                window.remove_window();
            }),
        ));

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
            .child(buttons)
    }
}

pub fn confirm_delete_task(
    main_window: &Window,
    cx: &mut App,
    owner: WeakEntity<RootView>,
    id: String,
    title: String,
    repeat_desc: Option<String>,
    topmost: bool,
    theme: ThemeChoice,
) {
    let is_repeat = repeat_desc.is_some();
    let message = match repeat_desc {
        Some(desc) => format!(
            "「{title}」是循环任务（{desc}）。\n已完成的历史记录会保留。\n「跳过本次」直接到下一期；「终止循环」不再生成。"
        ),
        None => format!("确定删除任务「{title}」吗？此操作不可撤销。"),
    };
    open_confirm(
        main_window,
        cx,
        owner,
        if is_repeat {
            "删除循环任务 - Toktok"
        } else {
            "删除任务 - Toktok"
        },
        if is_repeat {
            "删除循环任务"
        } else {
            "删除任务"
        },
        message,
        ConfirmAction::DeleteTask(id.clone()),
        is_repeat.then_some(id),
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
        None,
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
    skip_task_id: Option<String>,
    topmost: bool,
    theme: ThemeChoice,
) {
    let spec = dock::DockedSpec {
        title: window_title,
        width: if skip_task_id.is_some() { 440.0 } else { 380.0 },
        height: if skip_task_id.is_some() { 215.0 } else { 190.0 },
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
                skip_task_id,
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
