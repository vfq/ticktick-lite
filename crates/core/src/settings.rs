//! 应用设置的解析与序列化：**纯函数，不做 IO**。
//!
//! 设计要点见 `docs/adr/ADR-0003-settings-storage.md`：
//! - 键名用 `域.字段` 分层（`ui.topmost` / `pomodoro.focus_mins`）；
//! - 旧版下划线键（`pomodoro_focus_mins` 等）**只读兼容**，写回只写新键；
//! - 越界值在两侧都钳制，不信任任何来源。
//!
//! 与存储层的边界：store 负责把 `settings` 表读成 `HashMap`、把键值对写回；
//! 本模块只决定「怎么解析」与「写哪些键」，因此可以脱离数据库单测。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 键名常量
// ---------------------------------------------------------------------------

pub const KEY_UI_TOPMOST: &str = "ui.topmost";
pub const KEY_UI_SHOW_COMPLETED: &str = "ui.show_completed";
pub const KEY_UI_THEME: &str = "ui.theme";
pub const KEY_POMODORO_FOCUS: &str = "pomodoro.focus_mins";
pub const KEY_POMODORO_SHORT_BREAK: &str = "pomodoro.short_break_mins";
pub const KEY_POMODORO_LONG_BREAK: &str = "pomodoro.long_break_mins";
pub const KEY_POMODORO_ROUNDS: &str = "pomodoro.rounds_per_long_break";
pub const KEY_POMODORO_NOTIFY: &str = "pomodoro.notify";

/// 初版用过、从未被写入过的下划线键，仅用于读取兼容。
const LEGACY_FOCUS: &str = "pomodoro_focus_mins";
const LEGACY_SHORT_BREAK: &str = "pomodoro_short_break_mins";
const LEGACY_LONG_BREAK: &str = "pomodoro_long_break_mins";

// ---------------------------------------------------------------------------
// 番茄钟配置
// ---------------------------------------------------------------------------

/// 番茄钟节奏配置。长度单位为分钟。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PomodoroConfig {
    pub focus_mins: u32,
    pub short_break_mins: u32,
    pub long_break_mins: u32,
    /// 连续几轮专注后进入一次长休息
    pub rounds_per_long_break: u32,
    /// 阶段结束时是否弹系统通知
    pub notify: bool,
}

impl Default for PomodoroConfig {
    fn default() -> Self {
        Self {
            focus_mins: 25,
            short_break_mins: 5,
            long_break_mins: 15,
            rounds_per_long_break: 4,
            notify: true,
        }
    }
}

impl PomodoroConfig {
    /// 把各字段钳制到可用区间。越界值不报错——设置界面的滑杆/输入框
    /// 不该因为一个手改的数据库值而无法保存。
    pub fn clamped(mut self) -> Self {
        self.focus_mins = self.focus_mins.clamp(1, 180);
        self.short_break_mins = self.short_break_mins.clamp(1, 60);
        self.long_break_mins = self.long_break_mins.clamp(1, 120);
        self.rounds_per_long_break = self.rounds_per_long_break.clamp(1, 12);
        self
    }

    pub fn focus_secs(&self) -> i64 {
        i64::from(self.focus_mins) * 60
    }

    pub fn short_break_secs(&self) -> i64 {
        i64::from(self.short_break_mins) * 60
    }

    pub fn long_break_secs(&self) -> i64 {
        i64::from(self.long_break_mins) * 60
    }
}

// ---------------------------------------------------------------------------
// 外观
// ---------------------------------------------------------------------------

/// 主题偏好。`System` 跟随操作系统的深浅色设置（REQ-0005 AC-6）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    /// 跟随系统
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "system" | "auto" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(&self) -> &'static str {
        match self {
            Self::System => "跟随系统",
            Self::Light => "浅色",
            Self::Dark => "深色",
        }
    }
}

// ---------------------------------------------------------------------------
// 应用设置
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    /// 主窗是否始终置顶
    pub topmost: bool,
    /// 任务列表是否显示已完成项
    pub show_completed: bool,
    /// 深浅色主题
    pub theme: ThemeChoice,
    pub pomodoro: PomodoroConfig,
}

impl AppSettings {
    /// 从键值对解析；缺失的键回落默认值，非法值回落默认值。
    pub fn from_pairs(pairs: &HashMap<String, String>) -> Self {
        let d = Self::default();
        let pomo = PomodoroConfig {
            focus_mins: read_u32(
                pairs,
                &[KEY_POMODORO_FOCUS, LEGACY_FOCUS],
                d.pomodoro.focus_mins,
            ),
            short_break_mins: read_u32(
                pairs,
                &[KEY_POMODORO_SHORT_BREAK, LEGACY_SHORT_BREAK],
                d.pomodoro.short_break_mins,
            ),
            long_break_mins: read_u32(
                pairs,
                &[KEY_POMODORO_LONG_BREAK, LEGACY_LONG_BREAK],
                d.pomodoro.long_break_mins,
            ),
            rounds_per_long_break: read_u32(
                pairs,
                &[KEY_POMODORO_ROUNDS],
                d.pomodoro.rounds_per_long_break,
            ),
            notify: read_bool(pairs, KEY_POMODORO_NOTIFY, d.pomodoro.notify),
        };
        Self {
            topmost: read_bool(pairs, KEY_UI_TOPMOST, d.topmost),
            show_completed: read_bool(pairs, KEY_UI_SHOW_COMPLETED, d.show_completed),
            theme: read_theme(pairs, KEY_UI_THEME, d.theme),
            pomodoro: pomo.clamped(),
        }
    }

    /// 展开为写入用的 8 个键（写前 clamp，保证库里不会留下越界值）。
    ///
    /// 只写新键；旧下划线键保持原样，便于回滚到旧版本时仍能读到原值。
    pub fn to_pairs(&self) -> Vec<(&'static str, String)> {
        let pomo = self.pomodoro.clamped();
        vec![
            (KEY_UI_TOPMOST, bool_str(self.topmost).to_string()),
            (
                KEY_UI_SHOW_COMPLETED,
                bool_str(self.show_completed).to_string(),
            ),
            (KEY_UI_THEME, self.theme.as_str().to_string()),
            (KEY_POMODORO_FOCUS, pomo.focus_mins.to_string()),
            (KEY_POMODORO_SHORT_BREAK, pomo.short_break_mins.to_string()),
            (KEY_POMODORO_LONG_BREAK, pomo.long_break_mins.to_string()),
            (KEY_POMODORO_ROUNDS, pomo.rounds_per_long_break.to_string()),
            (KEY_POMODORO_NOTIFY, bool_str(pomo.notify).to_string()),
        ]
    }
}

// ---------------------------------------------------------------------------
// 读取原语
// ---------------------------------------------------------------------------

fn bool_str(v: bool) -> &'static str {
    if v { "1" } else { "0" }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn read_bool(pairs: &HashMap<String, String>, key: &str, default: bool) -> bool {
    match pairs.get(key) {
        Some(raw) => parse_bool(raw).unwrap_or_else(|| {
            log::warn!("设置 {key} 的值 {raw:?} 无法解析为布尔，回落默认值 {default}");
            default
        }),
        None => default,
    }
}

fn read_theme(pairs: &HashMap<String, String>, key: &str, default: ThemeChoice) -> ThemeChoice {
    match pairs.get(key) {
        Some(raw) => ThemeChoice::parse(raw).unwrap_or_else(|| {
            log::warn!("设置 {key} 的值 {raw:?} 无法解析为主题，回落默认值");
            default
        }),
        None => default,
    }
}

/// 依次尝试多个键（新键在前、旧键在后），第一个能解析成功的生效。
fn read_u32(pairs: &HashMap<String, String>, keys: &[&str], default: u32) -> u32 {
    for key in keys {
        if let Some(raw) = pairs.get(*key) {
            match raw.trim().parse::<u32>() {
                Ok(v) => return v,
                Err(_) => log::warn!("设置 {key} 的值 {raw:?} 无法解析为整数，继续尝试下一个键"),
            }
        }
    }
    default
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn defaults_when_empty() {
        assert_eq!(AppSettings::from_pairs(&map(&[])), AppSettings::default());
    }

    #[test]
    fn roundtrip_through_pairs() {
        let s = AppSettings {
            topmost: true,
            show_completed: true,
            theme: ThemeChoice::Dark,
            pomodoro: PomodoroConfig {
                focus_mins: 50,
                short_break_mins: 10,
                long_break_mins: 30,
                rounds_per_long_break: 3,
                notify: false,
            },
        };
        let back: HashMap<String, String> = s
            .to_pairs()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        assert_eq!(AppSettings::from_pairs(&back), s);
    }

    #[test]
    fn clamps_out_of_range_values() {
        let s = AppSettings::from_pairs(&map(&[
            (KEY_POMODORO_FOCUS, "9999"),
            (KEY_POMODORO_SHORT_BREAK, "0"),
            (KEY_POMODORO_LONG_BREAK, "999"),
            (KEY_POMODORO_ROUNDS, "99"),
        ]));
        assert_eq!(s.pomodoro.focus_mins, 180);
        assert_eq!(s.pomodoro.short_break_mins, 1);
        assert_eq!(s.pomodoro.long_break_mins, 120);
        assert_eq!(s.pomodoro.rounds_per_long_break, 12);
    }

    #[test]
    fn legacy_keys_are_read() {
        let s = AppSettings::from_pairs(&map(&[(LEGACY_FOCUS, "40"), (LEGACY_SHORT_BREAK, "8")]));
        assert_eq!(s.pomodoro.focus_mins, 40);
        assert_eq!(s.pomodoro.short_break_mins, 8);
    }

    #[test]
    fn new_key_wins_over_legacy() {
        let s = AppSettings::from_pairs(&map(&[(LEGACY_FOCUS, "40"), (KEY_POMODORO_FOCUS, "30")]));
        assert_eq!(s.pomodoro.focus_mins, 30);
    }

    #[test]
    fn save_does_not_emit_legacy_keys() {
        let keys: Vec<&str> = AppSettings::default()
            .to_pairs()
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert!(!keys.contains(&LEGACY_FOCUS));
        assert!(!keys.contains(&LEGACY_SHORT_BREAK));
        assert!(!keys.contains(&LEGACY_LONG_BREAK));
    }

    #[test]
    fn garbage_value_falls_back_to_default() {
        let s = AppSettings::from_pairs(&map(&[
            (KEY_UI_TOPMOST, "maybe"),
            (KEY_POMODORO_FOCUS, "abc"),
        ]));
        assert!(!s.topmost);
        assert_eq!(s.pomodoro.focus_mins, 25);
    }

    #[test]
    fn theme_roundtrips_and_falls_back() {
        for choice in ThemeChoice::ALL {
            let s = AppSettings {
                theme: choice,
                ..AppSettings::default()
            };
            let back: HashMap<String, String> = s
                .to_pairs()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            assert_eq!(AppSettings::from_pairs(&back).theme, choice);
        }
        // 未知值回落默认（跟随系统），不 panic
        let s = AppSettings::from_pairs(&map(&[(KEY_UI_THEME, "purple")]));
        assert_eq!(s.theme, ThemeChoice::System);
        // 老版本的库里没有这个键
        assert_eq!(
            AppSettings::from_pairs(&map(&[])).theme,
            ThemeChoice::System
        );
    }
}
