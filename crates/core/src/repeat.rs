//! 任务循环规则模型与下一期推算纯逻辑（REQ-0015）。
//!
//! 审阅结论（D1A / D2A / D3B / D4A / D5A / D6B / D7A）在纯函数层的落地：
//! - D1A：完成当期保留 + 克隆生成下一期，由 store 在事务内调用 [`plan_next`] 拿到下一期数据；
//! - D2A：按到期时间（DueDate）的候选日必须严格晚于 `max(当期到期日, 完成日所在日)`，跳过已过去欠账；
//! - D3B：当结束条件为「满 N 次（AfterCount）」时，日期推算强制按完成日期偏移
//!   （复刻 TickTick FAQ：每月 1 号循环、3 号完成 → 下一次为下月 3 号）；
//! - D6B：「仅本次」编辑用 [`SeriesTemplate`] 把系列原模板快照存进规则 JSON，当期完成后
//!   [`plan_next`] 用快照模板生成下一期（字段、锚点、规则都还原），覆盖只活一期。

use serde::{Deserialize, Serialize};
use time::{Date, Duration, Month, OffsetDateTime, Time, UtcOffset};

use crate::model::Priority;

/// 循环频率。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl RepeatFreq {
    pub fn label(self) -> &'static str {
        match self {
            RepeatFreq::Daily => "天",
            RepeatFreq::Weekly => "周",
            RepeatFreq::Monthly => "月",
            RepeatFreq::Yearly => "年",
        }
    }
}

/// 循环日期推算方式（TickTick Repeat Type）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepeatBasis {
    /// 按到期时间（固定周期网格）
    #[default]
    DueDate,
    /// 按完成日期（完成日 + 间隔）
    CompletionDate,
}

/// 按月「按星期」：第 `nth` 个 `weekday`；`nth == -1` 表示最后一个。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NthWeekday {
    pub nth: i8,
    pub weekday: u8,
}

/// 结束条件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RepeatEnd {
    #[default]
    Never,
    OnDate {
        ts: i64,
    },
    AfterCount {
        count: u32,
    },
}

/// 系列默认模板快照（D6B「仅本次」覆盖时写入 `RepeatRule::template`）。
///
/// `base_rule.template` 恒为 `None`（不允许嵌套覆盖）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesTemplate {
    pub title: String,
    pub note: Option<String>,
    pub priority: Priority,
    pub vault_id: String,
    pub tag_names: Vec<String>,
    pub base_rule: Box<RepeatRule>,
    /// 当期原本的到期时间戳（周期网格基准与时间部分来源）
    pub prev_due_ts: i64,
}

/// 完整循环规则（序列化后存 `tasks.repeat_rule` 列，全部非关键字段带默认值以容忍未来新增字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatRule {
    pub freq: RepeatFreq,
    #[serde(default = "default_interval")]
    pub interval: u32,
    #[serde(default)]
    pub basis: RepeatBasis,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    #[serde(default)]
    pub month_days: Vec<u8>,
    #[serde(default)]
    pub month_nth: Option<NthWeekday>,
    #[serde(default)]
    pub skip_weekends: bool,
    #[serde(default)]
    pub end: RepeatEnd,
    pub anchor_ts: i64,
    #[serde(default)]
    pub completed_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Box<SeriesTemplate>>,
}

fn default_interval() -> u32 {
    1
}

/// 编辑保存时的作用范围（D6B）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditScope {
    OnlyThis,
    AllOccurrences,
}

/// 推进方式：完成（计入完成次数）或跳过（不计入完成次数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvanceKind {
    Complete,
    Skip,
}

/// 生成下一期所需的字段模板。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstancePayload {
    pub title: String,
    pub note: Option<String>,
    pub priority: Priority,
    pub vault_id: String,
    pub tag_names: Vec<String>,
}

/// `plan_next` 的输出：若 `None` 表示不生成下一期（结束条件达成或任务无规则）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextPlan {
    pub payload: InstancePayload,
    pub rule: RepeatRule,
    pub due_ts: i64,
}

fn local_offset() -> UtcOffset {
    UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC)
}

fn ts_to_local_parts(ts: i64) -> (Date, Time) {
    let dt = OffsetDateTime::from_unix_timestamp(ts)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(local_offset());
    (dt.date(), dt.time())
}

fn date_to_ts(date: Date, tod: Time) -> i64 {
    date.with_time(tod)
        .assume_offset(local_offset())
        .unix_timestamp()
}

/// 本地日 `23:59:59` 的时间戳。
pub fn end_of_day_ts(date: Date) -> i64 {
    let tod = Time::from_hms(23, 59, 59).unwrap_or(Time::MIDNIGHT);
    date_to_ts(date, tod)
}

/// 今天的本地结束时刻（用于开启循环但没有截止日期时的默认首次到期日）。
pub fn today_end_of_day_ts(now_ts: i64) -> i64 {
    let (d, _) = ts_to_local_parts(now_ts);
    end_of_day_ts(d)
}

fn make_date(y: i32, m: u8, d: u8) -> Option<Date> {
    Date::from_calendar_date(y, Month::try_from(m).ok()?, d).ok()
}

fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 28,
    }
}

fn iso_weekday(d: Date) -> u8 {
    d.weekday().number_from_monday()
}

fn monday_of_week(d: Date) -> Date {
    d - Duration::days(i64::from(iso_weekday(d)) - 1)
}

fn shift_months(y: i32, m: u8, delta: i64) -> (i32, u8) {
    let total = i64::from(y) * 12 + i64::from(m) - 1 + delta;
    (
        total.div_euclid(12) as i32,
        (total.rem_euclid(12) + 1) as u8,
    )
}

fn nth_weekday_date(y: i32, m: u8, nw: NthWeekday) -> Option<Date> {
    let first = make_date(y, m, 1)?;
    let dim = i64::from(days_in_month(y, m));
    let target_w = i64::from(nw.weekday.clamp(1, 7));
    let first_w = i64::from(iso_weekday(first));
    if nw.nth < 0 {
        let last = make_date(y, m, days_in_month(y, m))?;
        let last_w = i64::from(iso_weekday(last));
        let back = (last_w - target_w).rem_euclid(7);
        return Date::from_calendar_date(y, Month::try_from(m).ok()?, (dim - back) as u8).ok();
    }
    let n = i64::from(nw.nth.clamp(1, 4));
    let offset = (target_w - first_w).rem_euclid(7);
    let day = (1 + offset + (n - 1) * 7).min(dim);
    make_date(y, m, day as u8)
}

fn apply_skip_weekend(d: Date, skip: bool) -> Option<Date> {
    if !skip {
        return Some(d);
    }
    match iso_weekday(d) {
        6 => d.checked_add(Duration::days(2)),
        7 => d.checked_add(Duration::days(1)),
        _ => Some(d),
    }
}

/// 单个周期步 `step`（从 0 起）产生的原始候选日期（已排序去重，未套跳过周末）。
fn period_candidates(rule: &RepeatRule, origin: Date, step: i64) -> Vec<Date> {
    let interval = i64::from(rule.interval.clamp(1, 365));
    match rule.freq {
        RepeatFreq::Daily => {
            let delta = interval.saturating_mul(step);
            origin
                .checked_add(Duration::days(delta))
                .into_iter()
                .collect()
        }
        RepeatFreq::Weekly => {
            let monday = monday_of_week(origin);
            let base = monday.checked_add(Duration::days(step * 7 * interval));
            let mut ws: Vec<u8> = rule
                .weekdays
                .iter()
                .copied()
                .filter(|w| (1..=7).contains(w))
                .collect();
            if ws.is_empty() {
                ws.push(iso_weekday(origin));
            }
            ws.sort_unstable();
            ws.dedup();
            let mut out = Vec::new();
            if let Some(base) = base {
                for w in ws {
                    if let Some(d) = base.checked_add(Duration::days(i64::from(w) - 1)) {
                        out.push(d);
                    }
                }
            }
            out.sort_unstable();
            out.dedup();
            out
        }
        RepeatFreq::Monthly => {
            let (y, m) = shift_months(origin.year(), origin.month() as u8, step * interval);
            let dim = days_in_month(y, m);
            let mut out = Vec::new();
            if let Some(nw) = rule.month_nth {
                if let Some(d) = nth_weekday_date(y, m, nw) {
                    out.push(d);
                }
            } else {
                let mut ds: Vec<u8> = rule
                    .month_days
                    .iter()
                    .copied()
                    .filter(|d| (1..=31).contains(d))
                    .collect();
                if ds.is_empty() {
                    ds.push(origin.day());
                }
                ds.sort_unstable();
                ds.dedup();
                for d in ds {
                    if let Some(dt) = make_date(y, m, d.min(dim)) {
                        out.push(dt);
                    }
                }
            }
            out.sort_unstable();
            out.dedup();
            out
        }
        RepeatFreq::Yearly => {
            let y = origin.year().saturating_add((step * interval) as i32);
            let m = origin.month() as u8;
            let d = origin.day().min(days_in_month(y, m));
            make_date(y, m, d).into_iter().collect()
        }
    }
}

/// 找严格晚于 `min_strict_day` 的第一个规则候选日（已套跳过周末顺延并去重）。
///
/// 数学保证：按周期 `k` 收集候选，相邻周期整体单调后移且跨期最大重叠不超过顺延的 2 天，
/// 因此收集满 64 个大于阈值的候选并排序去重后，第一个就是全局最小解。
fn next_grid_date(rule: &RepeatRule, origin: Date, min_strict_day: Date) -> Option<Date> {
    let mut collected: Vec<Date> = Vec::new();
    for step in 0..200_000i64 {
        for d in period_candidates(rule, origin, step) {
            if let Some(adj) = apply_skip_weekend(d, rule.skip_weekends)
                && adj > min_strict_day
            {
                collected.push(adj);
            }
        }
        if collected.len() >= 64 {
            break;
        }
    }
    collected.sort_unstable();
    collected.dedup();
    collected.into_iter().next()
}

fn local_date_of(ts: i64) -> Date {
    ts_to_local_parts(ts).0
}

fn fmt_md(ts: i64) -> String {
    let (d, _) = ts_to_local_parts(ts);
    format!("{}-{:02}-{:02}", d.year(), d.month() as u8, d.day())
}

impl RepeatRule {
    /// 预设快捷构造器（6 档预设：不重复由外层用 `None` 表达，这里构造 5 种非空预设）。
    pub fn preset(freq: RepeatFreq, anchor_ts: i64) -> Self {
        let (anchor_date, _) = ts_to_local_parts(anchor_ts);
        Self {
            freq,
            interval: 1,
            basis: RepeatBasis::DueDate,
            weekdays: vec![iso_weekday(anchor_date)],
            month_days: vec![anchor_date.day()],
            month_nth: None,
            skip_weekends: false,
            end: RepeatEnd::Never,
            anchor_ts,
            completed_count: 0,
            template: None,
        }
    }

    /// 校验用户在编辑器里提交的规则合法性，返回中文错误提示。
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=365).contains(&self.interval) {
            return Err("循环间隔应在 1 到 365 之间".to_string());
        }
        if self.freq == RepeatFreq::Weekly
            && self.basis == RepeatBasis::DueDate
            && !self.weekdays.iter().any(|w| (1..=7).contains(w))
        {
            return Err("请至少选择一个星期".to_string());
        }
        if self.freq == RepeatFreq::Monthly
            && self.basis == RepeatBasis::DueDate
            && self.month_nth.is_none()
            && !self.month_days.iter().any(|d| (1..=31).contains(d))
        {
            return Err("请至少选择一个每月日期".to_string());
        }
        if let Some(nw) = self.month_nth
            && (!(1..=4).contains(&nw.nth) && nw.nth != -1 || !(1..=7).contains(&nw.weekday))
        {
            return Err("按星期的循环参数无效".to_string());
        }
        if let RepeatEnd::AfterCount { count } = self.end
            && !(1..=999).contains(&count)
        {
            return Err("循环次数应在 1 到 999 之间".to_string());
        }
        Ok(())
    }

    /// 规范化用于落库：钳制间隔、排序去重周几/日期、补默认选中项、清空嵌套 template。
    pub fn normalized(mut self, anchor_ts: i64) -> Self {
        self.interval = self.interval.clamp(1, 365);
        if self.anchor_ts == 0 {
            self.anchor_ts = anchor_ts;
        }
        self.weekdays.retain(|w| (1..=7).contains(w));
        self.weekdays.sort_unstable();
        self.weekdays.dedup();
        self.month_days.retain(|d| (1..=31).contains(d));
        self.month_days.sort_unstable();
        self.month_days.dedup();
        self.template = None;
        self
    }

    pub fn to_json(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    pub fn from_json(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }

    /// 实际生效的循环方式（D3B：`AfterCount` 强制按完成日期推算）。
    pub fn effective_basis(&self) -> RepeatBasis {
        if matches!(self.end, RepeatEnd::AfterCount { .. }) {
            RepeatBasis::CompletionDate
        } else {
            self.basis
        }
    }

    /// 中文规则说明（不含下一次日期预览），供编辑器预览、悬停提示与确认窗共用。
    pub fn describe(&self) -> String {
        let (anchor_d, _) = ts_to_local_parts(self.anchor_ts);
        let n = self.interval.max(1);
        let mut s = match self.freq {
            RepeatFreq::Daily => {
                if n == 1 {
                    "每天".to_string()
                } else {
                    format!("每 {n} 天")
                }
            }
            RepeatFreq::Weekly => {
                let head = if n == 1 {
                    "每周".to_string()
                } else {
                    format!("每 {n} 周")
                };
                let mut ws: Vec<u8> = self.weekdays.clone();
                ws.retain(|w| (1..=7).contains(w));
                ws.sort_unstable();
                ws.dedup();
                if ws.is_empty() {
                    ws.push(iso_weekday(anchor_d));
                }
                if n == 1 {
                    let shorts: Vec<&str> = ws.iter().map(|w| weekday_short_cn(*w)).collect();
                    format!("每周{}", shorts.join("、"))
                } else {
                    let names: Vec<&str> = ws.iter().map(|w| weekday_cn(*w)).collect();
                    format!("{head} · {}", names.join("、"))
                }
            }
            RepeatFreq::Monthly => {
                let head = if n == 1 {
                    "每月".to_string()
                } else {
                    format!("每 {n} 个月")
                };
                if let Some(nw) = self.month_nth {
                    let nth_label = match nw.nth {
                        -1 => "最后一个".to_string(),
                        k => format!("第 {k} 个"),
                    };
                    format!("{head} · {nth_label}{}", weekday_cn(nw.weekday.clamp(1, 7)))
                } else {
                    let mut ds = self.month_days.clone();
                    ds.retain(|d| (1..=31).contains(d));
                    ds.sort_unstable();
                    ds.dedup();
                    if ds.is_empty() {
                        ds.push(anchor_d.day());
                    }
                    let list = ds
                        .iter()
                        .map(|d| format!("{d}"))
                        .collect::<Vec<_>>()
                        .join("、");
                    format!("{head} · {list} 号")
                }
            }
            RepeatFreq::Yearly => {
                let head = if n == 1 {
                    "每年".to_string()
                } else {
                    format!("每 {n} 年")
                };
                format!("{head} · {}月{}日", anchor_d.month() as u8, anchor_d.day())
            }
        };
        if self.effective_basis() == RepeatBasis::CompletionDate {
            s.push_str("（按完成日）");
        }
        if self.skip_weekends {
            s.push_str(" · 跳过周末");
        }
        match self.end {
            RepeatEnd::Never => {}
            RepeatEnd::OnDate { ts } => s.push_str(&format!(" · 至 {} 结束", fmt_md(ts))),
            RepeatEnd::AfterCount { count } => s.push_str(&format!(" · 满 {count} 次结束")),
        }
        s
    }
}

fn weekday_short_cn(w: u8) -> &'static str {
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

fn weekday_cn(w: u8) -> &'static str {
    match w {
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        6 => "周六",
        7 => "周日",
        _ => "周一",
    }
}

fn compute_next_due_ts(rule: &RepeatRule, due_ref_ts: i64, now_ts: i64) -> Option<i64> {
    match rule.effective_basis() {
        RepeatBasis::DueDate => {
            let (origin, _) = ts_to_local_parts(rule.anchor_ts);
            let cur_day = local_date_of(due_ref_ts);
            let today = local_date_of(now_ts);
            // D2A：严格晚于 max(当期到期日, 今天)，自然跳过所有已过去欠账与今天本身
            let threshold = cur_day.max(today);
            let next_date = next_grid_date(rule, origin, threshold)?;
            let (_, tod) = ts_to_local_parts(due_ref_ts);
            Some(date_to_ts(next_date, tod))
        }
        RepeatBasis::CompletionDate => {
            let (today, _) = ts_to_local_parts(now_ts);
            let interval = i64::from(rule.interval.clamp(1, 365));
            let d = match rule.freq {
                RepeatFreq::Daily => today.checked_add(Duration::days(interval))?,
                RepeatFreq::Weekly => today.checked_add(Duration::days(7 * interval))?,
                RepeatFreq::Monthly => {
                    let (y, m) = shift_months(today.year(), today.month() as u8, interval);
                    let day = today.day().min(days_in_month(y, m));
                    make_date(y, m, day)?
                }
                RepeatFreq::Yearly => {
                    let y = today.year().saturating_add(interval as i32);
                    let m = today.month() as u8;
                    make_date(y, m, today.day().min(days_in_month(y, m)))?
                }
            };
            let adj = apply_skip_weekend(d, rule.skip_weekends)?;
            let (_, tod) = ts_to_local_parts(due_ref_ts);
            Some(date_to_ts(adj, tod))
        }
    }
}

/// 判断在给定完成计数和下一期日期下，循环是否应当终止。
fn should_stop_after_advance(
    end: &RepeatEnd,
    kind: AdvanceKind,
    completed_after: u32,
    next_due_ts: i64,
) -> bool {
    match end {
        RepeatEnd::Never => false,
        RepeatEnd::AfterCount { count } => {
            matches!(kind, AdvanceKind::Complete) && completed_after >= *count
        }
        RepeatEnd::OnDate { ts } => next_due_ts > *ts,
    }
}

/// 规划下一期（D1A / D2A / D3B / D6B 核心入口，纯函数）。
///
/// - `kind = Complete`：完成计数 +1；达到 `AfterCount` 或下一期超 `OnDate` 时返回 `None`。
/// - `kind = Skip`：完成计数不变；仅当下一期超 `OnDate` 时返回 `None`。
/// - 若当期带「仅本次」覆盖快照 `rule.template`，下一期字段与周期基准全部用快照模板，且清掉覆盖标记。
pub fn plan_next(
    rule: &RepeatRule,
    current_payload: &InstancePayload,
    current_due_ts: i64,
    now_ts: i64,
    kind: AdvanceKind,
) -> Option<NextPlan> {
    let completed_after = match kind {
        AdvanceKind::Complete => rule.completed_count.saturating_add(1),
        AdvanceKind::Skip => rule.completed_count,
    };

    let (payload, mut next_rule, due_ref) = match &rule.template {
        Some(tpl) => (
            InstancePayload {
                title: tpl.title.clone(),
                note: tpl.note.clone(),
                priority: tpl.priority,
                vault_id: tpl.vault_id.clone(),
                tag_names: tpl.tag_names.clone(),
            },
            (*tpl.base_rule).clone(),
            tpl.prev_due_ts,
        ),
        None => (current_payload.clone(), rule.clone(), current_due_ts),
    };
    next_rule.template = None;
    next_rule.completed_count = completed_after;
    next_rule.interval = next_rule.interval.clamp(1, 365);

    let next_due_ts = compute_next_due_ts(&next_rule, due_ref, now_ts)?;

    if should_stop_after_advance(&next_rule.end, kind, completed_after, next_due_ts) {
        return None;
    }
    Some(NextPlan {
        payload,
        rule: next_rule,
        due_ts: next_due_ts,
    })
}

/// 处理「编辑保存」对规则与覆盖快照的影响（D6B），返回 `(新规则 Option, 是否循环)`。
///
/// - 非循环编辑（`edited == None`）且 `AllOccurrences` → 解除循环（返回 `None`）。
/// - `OnlyThis` 且当期原本有循环：构造或沿用系列模板快照存进 `template`，当期规则保持非空
///   以保证完成当期时依然触发系列推进；当期展示参数用 `edited`（若为 None 则沿用当期原参数）。
pub fn apply_edit_rule(
    orig_rule: Option<&RepeatRule>,
    orig_payload: &InstancePayload,
    orig_due_ts: i64,
    edited_rule: Option<RepeatRule>,
    edited_anchor_ts: i64,
    scope: EditScope,
) -> Option<RepeatRule> {
    match scope {
        EditScope::AllOccurrences => edited_rule.map(|r| {
            let mut r = r.normalized(edited_anchor_ts);
            r.anchor_ts = edited_anchor_ts;
            r.completed_count = orig_rule.map(|o| o.completed_count).unwrap_or(0);
            r.template = None;
            r
        }),
        EditScope::OnlyThis => {
            let orig = orig_rule?;
            let template = match &orig.template {
                Some(existing_tpl) => existing_tpl.clone(),
                None => {
                    let mut base = orig.clone();
                    base.template = None;
                    Box::new(SeriesTemplate {
                        title: orig_payload.title.clone(),
                        note: orig_payload.note.clone(),
                        priority: orig_payload.priority,
                        vault_id: orig_payload.vault_id.clone(),
                        tag_names: orig_payload.tag_names.clone(),
                        base_rule: Box::new(base),
                        prev_due_ts: orig_due_ts,
                    })
                }
            };
            // 当期展示规则用编辑后的参数（若用户在「仅本次」把预设切到不重复，仍沿用当期原频率壳），
            // 计数与系列保持一致；完成当期时由 template 还原系列模板生成下一期。
            let mut cur_rule = edited_rule.unwrap_or_else(|| orig.clone());
            cur_rule.anchor_ts = edited_anchor_ts;
            cur_rule.completed_count = orig.completed_count;
            cur_rule.template = Some(template);
            Some(cur_rule)
        }
    }
}

/// 编辑表单里结束日期输入转 `RepeatEnd::OnDate` 用（本地日 23:59:59）。
pub fn parse_end_date_ts(s: &str) -> Result<Option<i64>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return Err("结束日期格式应为 YYYY-MM-DD".to_string());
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
    let date = make_date(year, month, day).ok_or_else(|| "结束日期不存在".to_string())?;
    Ok(Some(end_of_day_ts(date)))
}

/// 把本地时间戳格式化成 `YYYY-MM-DD`（供编辑器回填）。
pub fn format_local_date(ts: i64) -> String {
    let (d, _) = ts_to_local_parts(ts);
    format!("{:04}-{:02}-{:02}", d.year(), d.month() as u8, d.day())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用固定 UTC 偏移构造测试时间，避免测试机时区差异——通过端到端构造本地日期时间戳：
    /// 测试里直接走 date_to_ts，与实现同一本地时区口径，比较「本地日期」是否相等。
    fn ts(y: i32, m: u8, d: u8) -> i64 {
        date_to_ts(
            make_date(y, m, d).unwrap(),
            Time::from_hms(23, 59, 59).unwrap(),
        )
    }

    fn expect_date(
        rule: &RepeatRule,
        cur_due: i64,
        now: i64,
        _kind: AdvanceKind,
        y: i32,
        m: u8,
        d: u8,
    ) {
        let got = compute_next_due_ts(rule, cur_due, now).expect("should produce next ts");
        assert_eq!(got, ts(y, m, d), "describe={}", rule.describe());
    }

    #[test]
    fn daily_duedate_on_time_and_overdue_skip_backlog() {
        // 每天循环，周三(2026-12-23)到期，周三完成 → 周四(24)
        let r = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 23));
        expect_date(
            &r,
            ts(2026, 12, 23),
            ts(2026, 12, 23),
            AdvanceKind::Complete,
            2026,
            12,
            24,
        );
        // 提前到周二完成当期周三任务 → 仍落周四（跳过了当期周三，不会明天再来一次）
        expect_date(
            &r,
            ts(2026, 12, 23),
            ts(2026, 12, 22),
            AdvanceKind::Complete,
            2026,
            12,
            24,
        );
        // D2A：周三任务拖到周五(25)完成 → 下一期落周六(26)，不补周四也不当天再出一条
        expect_date(
            &r,
            ts(2026, 12, 23),
            ts(2026, 12, 25),
            AdvanceKind::Complete,
            2026,
            12,
            26,
        );
    }

    #[test]
    fn every_2_days_keeps_anchor_phase_across_months() {
        // 12-31 起每 2 天 → 01-02、01-04
        let mut r = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 31));
        r.interval = 2;
        expect_date(
            &r,
            ts(2026, 12, 31),
            ts(2026, 12, 31),
            AdvanceKind::Complete,
            2027,
            1,
            2,
        );
        // 如果 12-31 拖到 01-03 才完成：严格晚于 max(12-31, 01-03)=01-03 的网格点是 01-04
        expect_date(
            &r,
            ts(2026, 12, 31),
            ts(2027, 1, 3),
            AdvanceKind::Complete,
            2027,
            1,
            4,
        );
    }

    #[test]
    fn skip_weekends_moves_sat_sun_to_monday_without_duplicates() {
        // 2026-12-25 是周五；每 1 天且跳过周末 → 周一 12-28
        let mut r = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 25));
        r.skip_weekends = true;
        expect_date(
            &r,
            ts(2026, 12, 25),
            ts(2026, 12, 25),
            AdvanceKind::Complete,
            2026,
            12,
            28,
        );

        // 每 2 天间隔：12-25 周五 → 候选 12-27 周日 → 顺延 12-28 周一；再下次从 12-28 起：
        // 网格点 12-29（周二）> 12-28 → 落周二 12-29
        let mut r2 = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 25));
        r2.interval = 2;
        r2.skip_weekends = true;
        expect_date(
            &r2,
            ts(2026, 12, 25),
            ts(2026, 12, 25),
            AdvanceKind::Complete,
            2026,
            12,
            28,
        );
        expect_date(
            &r2,
            ts(2026, 12, 28),
            ts(2026, 12, 28),
            AdvanceKind::Complete,
            2026,
            12,
            29,
        );
    }

    #[test]
    fn weekly_multiple_weekdays_and_biweekly_phase() {
        // 2026-12-21 是周一：每周一、周五 → 下一次周五 12-25；周五完成后下一次下周一 12-28
        let mut r = RepeatRule::preset(RepeatFreq::Weekly, ts(2026, 12, 21));
        r.weekdays = vec![5, 1]; // 乱序输入也能处理
        expect_date(
            &r,
            ts(2026, 12, 21),
            ts(2026, 12, 21),
            AdvanceKind::Complete,
            2026,
            12,
            25,
        );
        expect_date(
            &r,
            ts(2026, 12, 25),
            ts(2026, 12, 25),
            AdvanceKind::Complete,
            2026,
            12,
            28,
        );

        // 每 2 周周五：锚点 12-25（周五），下一次 2027-01-08（跨两周）
        let mut r2 = RepeatRule::preset(RepeatFreq::Weekly, ts(2026, 12, 25));
        r2.weekdays = vec![5];
        r2.interval = 2;
        expect_date(
            &r2,
            ts(2026, 12, 25),
            ts(2026, 12, 25),
            AdvanceKind::Complete,
            2027,
            1,
            8,
        );
    }

    #[test]
    fn monthly_31st_clamps_feb_but_restores_march_31() {
        let r = RepeatRule::preset(RepeatFreq::Monthly, ts(2026, 1, 31));
        expect_date(
            &r,
            ts(2026, 1, 31),
            ts(2026, 1, 31),
            AdvanceKind::Complete,
            2026,
            2,
            28,
        );
        // 2 月 28 完成当期（当期到期日是 2-28，但锚点仍是 1-31）→ 下一次回到 3-31！
        expect_date(
            &r,
            ts(2026, 2, 28),
            ts(2026, 2, 28),
            AdvanceKind::Complete,
            2026,
            3,
            31,
        );
        // 闰年 2028 年 2 月 29
        let r28 = RepeatRule::preset(RepeatFreq::Monthly, ts(2028, 1, 31));
        expect_date(
            &r28,
            ts(2028, 1, 31),
            ts(2028, 1, 31),
            AdvanceKind::Complete,
            2028,
            2,
            29,
        );
    }

    #[test]
    fn monthly_multiple_days_and_nth_weekday() {
        // 每月 1、15、31 号：从 1 月 15 日出发 → 1 月 31 日 → 2 月 1 日 → 2 月 28 日 → 3 月 1 日
        let mut r = RepeatRule::preset(RepeatFreq::Monthly, ts(2026, 1, 1));
        r.month_days = vec![31, 1, 15];
        expect_date(
            &r,
            ts(2026, 1, 15),
            ts(2026, 1, 15),
            AdvanceKind::Complete,
            2026,
            1,
            31,
        );
        expect_date(
            &r,
            ts(2026, 1, 31),
            ts(2026, 1, 31),
            AdvanceKind::Complete,
            2026,
            2,
            1,
        );
        expect_date(
            &r,
            ts(2026, 2, 1),
            ts(2026, 2, 1),
            AdvanceKind::Complete,
            2026,
            2,
            15,
        );
        expect_date(
            &r,
            ts(2026, 2, 15),
            ts(2026, 2, 15),
            AdvanceKind::Complete,
            2026,
            2,
            28,
        );
        expect_date(
            &r,
            ts(2026, 2, 28),
            ts(2026, 2, 28),
            AdvanceKind::Complete,
            2026,
            3,
            1,
        );

        // 每月第 2 个周二：2026-12-08 是第 2 个周二 → 下一次 2027-01-12
        let mut r2 = RepeatRule::preset(RepeatFreq::Monthly, ts(2026, 12, 8));
        r2.month_nth = Some(NthWeekday { nth: 2, weekday: 2 });
        expect_date(
            &r2,
            ts(2026, 12, 8),
            ts(2026, 12, 8),
            AdvanceKind::Complete,
            2027,
            1,
            12,
        );

        // 每月最后一个周五：2026-12-25 是最后周五 → 2027-01-29；2027-02-26 是最后周五
        let mut r3 = RepeatRule::preset(RepeatFreq::Monthly, ts(2026, 12, 25));
        r3.month_nth = Some(NthWeekday {
            nth: -1,
            weekday: 5,
        });
        expect_date(
            &r3,
            ts(2026, 12, 25),
            ts(2026, 12, 25),
            AdvanceKind::Complete,
            2027,
            1,
            29,
        );
        expect_date(
            &r3,
            ts(2027, 1, 29),
            ts(2027, 1, 29),
            AdvanceKind::Complete,
            2027,
            2,
            26,
        );
    }

    #[test]
    fn yearly_leap_day_restores_on_next_leap_year() {
        let r = RepeatRule::preset(RepeatFreq::Yearly, ts(2024, 2, 29));
        expect_date(
            &r,
            ts(2024, 2, 29),
            ts(2024, 2, 29),
            AdvanceKind::Complete,
            2025,
            2,
            28,
        );
        expect_date(
            &r,
            ts(2027, 2, 28),
            ts(2027, 2, 28),
            AdvanceKind::Complete,
            2028,
            2,
            29,
        );
    }

    #[test]
    fn completion_date_basis_shifts_by_completion_day() {
        // 每 3 天：周二(12-22)完成 → 周五(12-25)；周五拖延到周六(12-26)完成 → 下周二(12-29)
        let mut r = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 22));
        r.interval = 3;
        r.basis = RepeatBasis::CompletionDate;
        expect_date(
            &r,
            ts(2026, 12, 22),
            ts(2026, 12, 22),
            AdvanceKind::Complete,
            2026,
            12,
            25,
        );
        expect_date(
            &r,
            ts(2026, 12, 25),
            ts(2026, 12, 26),
            AdvanceKind::Complete,
            2026,
            12,
            29,
        );
    }

    #[test]
    fn d3b_after_count_forces_completion_date_basis() {
        // 每月 1 号循环，设满 5 次结束；3 月 3 日才完成 → 下一次是 4 月 3 日（D3B 复刻 TickTick FAQ）
        let mut r = RepeatRule::preset(RepeatFreq::Monthly, ts(2026, 3, 1));
        r.month_days = vec![1];
        r.end = RepeatEnd::AfterCount { count: 5 };
        assert_eq!(r.effective_basis(), RepeatBasis::CompletionDate);
        expect_date(
            &r,
            ts(2026, 3, 1),
            ts(2026, 3, 3),
            AdvanceKind::Complete,
            2026,
            4,
            3,
        );
        // 一旦结束条件改成 Never，回到按到期时间锚定 1 号网格：今天 3 月 3 日完成 3 月 1 号任务，
        // 下一个 1 号网格是 4 月 1 日（4 月 1 日尚未过去，就在今天之后），所以下一期为 4 月 1 日。
        r.end = RepeatEnd::Never;
        assert_eq!(r.effective_basis(), RepeatBasis::DueDate);
        expect_date(
            &r,
            ts(2026, 3, 1),
            ts(2026, 3, 3),
            AdvanceKind::Complete,
            2026,
            4,
            1,
        );
    }

    #[test]
    fn end_conditions_stop_correctly_and_skip_does_not_count() {
        // AfterCount(2)：第一次完成生成第 2 期；第 2 次完成返回 None
        let mut r = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 28));
        r.end = RepeatEnd::AfterCount { count: 2 };
        let p = InstancePayload {
            title: "锻炼".into(),
            note: None,
            priority: Priority::None,
            vault_id: "v1".into(),
            tag_names: vec!["健康".into()],
        };
        let plan1 = plan_next(
            &r,
            &p,
            ts(2026, 12, 28),
            ts(2026, 12, 28),
            AdvanceKind::Complete,
        )
        .unwrap();
        assert_eq!(plan1.rule.completed_count, 1);
        assert_eq!(plan1.payload.tag_names, vec!["健康".to_string()]);
        // 跳过当前第 2 期：completed_count 不变，NextPlan 仍生成（Skip 不触发 AfterCount 停止）
        let plan_skip = plan_next(
            &plan1.rule,
            &p,
            plan1.due_ts,
            ts(2026, 12, 29),
            AdvanceKind::Skip,
        )
        .unwrap();
        assert_eq!(plan_skip.rule.completed_count, 1);
        // 第 2 次实际完成 → 达到 2 次 → None 结束
        let done = plan_next(
            &plan1.rule,
            &p,
            plan1.due_ts,
            ts(2026, 12, 29),
            AdvanceKind::Complete,
        );
        assert!(done.is_none());

        // OnDate 截止 2026-12-31：12-31 完成当期后，下一次 2027-01-01 > 12-31 → 不生成
        let mut r2 = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 30));
        r2.end = RepeatEnd::OnDate {
            ts: ts(2026, 12, 31),
        };
        let p2 = plan_next(
            &r2,
            &p,
            ts(2026, 12, 30),
            ts(2026, 12, 30),
            AdvanceKind::Complete,
        )
        .unwrap();
        assert_eq!(p2.due_ts, ts(2026, 12, 31)); // 12-31 当天刚好 <= 截止日，正常生成
        assert!(
            plan_next(
                &r2,
                &p,
                ts(2026, 12, 31),
                ts(2026, 12, 31),
                AdvanceKind::Complete
            )
            .is_none()
        );
    }

    #[test]
    fn d6b_only_this_snapshot_restores_series_template_after_one_occurrence() {
        // 原系列：每天「健身」，截止 12-28，标签[运动]
        let mut orig_rule = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 28));
        orig_rule.completed_count = 3;
        let orig_payload = InstancePayload {
            title: "健身".into(),
            note: Some("原备注".into()),
            priority: Priority::High,
            vault_id: "v1".into(),
            tag_names: vec!["运动".into()],
        };
        // 用户「仅本次」改成「家庭聚餐」，优先级 Low，截止日期 12-30，无标签，规则也改成每周
        let mut edited_rule = RepeatRule::preset(RepeatFreq::Weekly, ts(2026, 12, 30));
        edited_rule.weekdays = vec![3]; // 周三
        let edited_rule_in_rule = apply_edit_rule(
            Some(&orig_rule),
            &orig_payload,
            ts(2026, 12, 28),
            Some(edited_rule),
            ts(2026, 12, 30),
            EditScope::OnlyThis,
        )
        .unwrap();
        assert!(edited_rule_in_rule.template.is_some());

        let edited_payload = InstancePayload {
            title: "家庭聚餐".into(),
            note: None,
            priority: Priority::Low,
            vault_id: "v2".into(),
            tag_names: vec![],
        };
        // 当期 12-30 完成：下一期必须还原系列模板（标题「健身」、清单 v1、标签[运动]、高优先级、每天频率）
        let plan1 = plan_next(
            &edited_rule_in_rule,
            &edited_payload,
            ts(2026, 12, 30),
            ts(2026, 12, 30),
            AdvanceKind::Complete,
        )
        .unwrap();
        assert_eq!(plan1.payload.title, "健身");
        assert_eq!(plan1.payload.vault_id, "v1");
        assert_eq!(plan1.payload.tag_names, vec!["运动".to_string()]);
        assert_eq!(plan1.payload.priority, Priority::High);
        assert_eq!(plan1.rule.freq, RepeatFreq::Daily);
        assert!(plan1.rule.template.is_none(), "覆盖只活一期");
        assert_eq!(plan1.rule.completed_count, 4, "完成计数继续累加");
        // 原规则锚点是每天 → 晚于 max(原当期 12-28, 今天 12-30) 的网格点是 12-31
        assert_eq!(plan1.due_ts, ts(2026, 12, 31));

        // 再改「所有循环」：清除覆盖，模板变成新参数
        let r_all = apply_edit_rule(
            Some(&edited_rule_in_rule),
            &edited_payload,
            ts(2026, 12, 30),
            Some(RepeatRule::preset(RepeatFreq::Daily, ts(2027, 1, 5))),
            ts(2027, 1, 5),
            EditScope::AllOccurrences,
        )
        .unwrap();
        assert!(r_all.template.is_none());
        assert_eq!(r_all.completed_count, 3, "All 模式沿用原累计完成次数");
    }

    #[test]
    fn serde_missing_fields_default_and_unknown_fields_ignored() {
        let json = r##"{"freq":"weekly","anchor_ts":1767312000,"future_field":"xyz"}"##;
        let r = RepeatRule::from_json(json).expect("parse ok");
        assert_eq!(r.interval, 1);
        assert_eq!(r.basis, RepeatBasis::DueDate);
        assert_eq!(r.end, RepeatEnd::Never);
        assert_eq!(r.completed_count, 0);
        assert!(r.template.is_none());
        // 序列化往返一致
        let back = RepeatRule::from_json(&r.to_json().unwrap()).unwrap();
        assert_eq!(back, r);
        // 带 tagged 枚举结束条件的往返
        let mut r_end = r.clone();
        r_end.end = RepeatEnd::AfterCount { count: 12 };
        let s_end = r_end.to_json().unwrap();
        assert!(s_end.contains("\"type\":\"after_count\""));
        assert_eq!(RepeatRule::from_json(&s_end).unwrap(), r_end);
        // 普通任务规则 None 不序列化字段
        assert_eq!(
            serde_json::to_string(&Option::<RepeatRule>::None).unwrap(),
            "null"
        );
    }

    #[test]
    fn validate_and_describe_cover_presets() {
        let r = RepeatRule::preset(RepeatFreq::Weekly, ts(2026, 12, 25)); // 周五
        assert_eq!(r.describe(), "每周五");
        assert!(r.validate().is_ok());
        let mut bad = r.clone();
        bad.weekdays.clear();
        assert!(bad.validate().is_err());

        let mut r2 = RepeatRule::preset(RepeatFreq::Monthly, ts(2026, 12, 15));
        r2.month_nth = Some(NthWeekday { nth: 2, weekday: 2 });
        assert!(r2.describe().contains("第 2 个周二"));
        let mut r3 = RepeatRule::preset(RepeatFreq::Daily, ts(2026, 12, 25));
        r3.end = RepeatEnd::AfterCount { count: 10 };
        assert!(r3.describe().contains("满 10 次结束"));
        assert!(r3.describe().contains("按完成日"), "D3B 提示文案可见");
    }
}
