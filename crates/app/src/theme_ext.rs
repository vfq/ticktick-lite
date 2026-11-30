//! 设计令牌：颜色、圆角、动效节奏集中定义，浅色 / 深色双套。
//!
//! 规范见 `docs/design/ui-spec.html`：
//! - 间距刻度 4 / 8 / 12 / 16 / 24px，4px 为基准
//! - 圆角 控件 6px、卡片 12px、chip 全圆角
//! - 过渡 150ms ease-out，优先级使用「色条 + 分组标题」双编码
//!
//! 颜色一律经 [`rgba`] 取用（`rgba(BG)` 而不是 `rgb(0xFFFFFF)`）：当前模式存在
//! 原子变量里，`rgba` 按模式查表，因此切主题只需要改一个开关再 `cx.notify()`，
//! 不必把 `cx` 传遍每个渲染函数（REQ-0005 AC-6）。

use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Rgba, Window, WindowAppearance, rgb};
use toktok_core::{Priority, ThemeChoice};

/// 当前是否为深色。全局唯一——同一进程里所有窗口共用一个外观。
static DARK: AtomicBool = AtomicBool::new(false);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// 应用主题偏好：先写本模块的颜色令牌，再让组件库切自己的主题。
///
/// `window` 用于读取系统外观（`ThemeChoice::System`）；启动早期窗口还没建，
/// 传 `None` 会回落浅色，建窗后需要再调一次。
pub fn apply(choice: ThemeChoice, window: Option<&mut Window>, cx: &mut App) {
    let dark = match choice {
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
        ThemeChoice::System => match &window {
            Some(w) => w.appearance() == WindowAppearance::Dark,
            None => false,
        },
    };
    set_dark(dark);
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
}

// 中性
pub const BG: u32 = 0xFFFFFF;
pub const BG_SUB: u32 = 0xF7F8FA;
pub const BG_HOVER: u32 = 0xECEEF1;
pub const BG_ACTIVE: u32 = 0xE8EEFB;
pub const BG_CHIP: u32 = 0xF1F3F6;
pub const BG_BTN: u32 = 0xF1F3F6;
pub const BG_BTN_HOVER: u32 = 0xE5E8EC;

// 边框与文字
pub const BORDER: u32 = 0xECEEF1;
pub const TEXT: u32 = 0x1F2328;
pub const TEXT_MUTED: u32 = 0x6B7280;
pub const TEXT_FAINT: u32 = 0x9CA3AF;

// 语义色
pub const ACCENT: u32 = 0x2563EB;
pub const ACCENT_HOVER: u32 = 0x1D4ED8;
pub const DANGER: u32 = 0xDC2626;
pub const DANGER_HOVER: u32 = 0xB91C1C;
pub const SUCCESS: u32 = 0x30A46C;
pub const OVERDUE: u32 = 0xDC2626;
pub const FOCUS: u32 = 0xE5484D;

// 尺寸
//
// 窗口从 380×620 扩到 420×700、行高 34→40：组件库的 Button / Checkbox / Tag
// 有各自的最小内边距，按原来的密度排会互相顶。
pub const WINDOW_W: f32 = 420.0;
pub const WINDOW_H: f32 = 700.0;
pub const TITLEBAR_H: f32 = 40.0;
pub const CHIP_ROW_H: f32 = 38.0;
/// 任务行最小高度（无标签/日期时）
pub const ROW_H: f32 = 40.0;
/// 带元信息（标签/日期/专注）的任务行高度，虚拟列表按它算偏移
pub const ROW_H_META: f32 = 58.0;
/// 优先级分组头高度，同上
pub const GROUP_H: f32 = 26.0;

/// 浅色令牌到深色的对应值。
///
/// 有几种语义不同的令牌取了同一个浅色值（`BG_HOVER` 与 `BORDER`、
/// `BG_CHIP` 与 `BG_BTN`、`DANGER` 与 `OVERDUE`），深色下也只能共用一个
/// 输出——这是有意为之：它们在浅色下本就视觉等价，深色下同样成立。
fn dark_equivalent(c: u32) -> u32 {
    if c == BG {
        0x1B1D22
    } else if c == BG_SUB {
        0x22252B
    } else if c == BG_HOVER || c == BORDER {
        0x2F343C
    } else if c == BG_ACTIVE {
        0x2B3A55
    } else if c == BG_CHIP || c == BG_BTN {
        0x2A2E36
    } else if c == BG_BTN_HOVER {
        0x343943
    } else if c == TEXT {
        0xE6E8EB
    } else if c == TEXT_MUTED {
        0x9BA3AE
    } else if c == TEXT_FAINT {
        0x6F7680
    } else if c == ACCENT {
        0x5B9BFF
    } else if c == ACCENT_HOVER {
        0x7FB0FF
    } else if c == DANGER || c == OVERDUE {
        0xF05252
    } else if c == DANGER_HOVER {
        0xFF6E6E
    } else if c == SUCCESS {
        0x3DD68C
    } else if c == FOCUS {
        0xFF6B6F
    } else {
        c
    }
}

/// 按当前主题取色。所有设计令牌都该走这里。
pub fn rgba(color: u32) -> Rgba {
    rgb(if is_dark() {
        dark_equivalent(color)
    } else {
        color
    })
}

/// 优先级颜色：高=红 / 中=橙 / 低=蓝 / 无=灰
pub fn priority_color(p: Priority) -> Rgba {
    rgb(p.color_hex())
}

/// 标签 chip 的三色由标签色派生，而不是硬编码灰。
///
/// 返回 `(底色, 文字色, 边框色)`：底色 14% 透明、边框 35% 透明，
/// 这样调色板扩展时不需要为每个新色另写一套。深色下把透明度整体提一档，
/// 否则彩色 chip 落在深灰底上几乎看不见。
pub fn tag_chip_colors(hex: u32) -> (Hsla, Hsla, Hsla) {
    let c: Hsla = rgb(hex).into();
    if is_dark() {
        (c.opacity(0.22), c.opacity(0.95), c.opacity(0.45))
    } else {
        (c.opacity(0.14), c, c.opacity(0.35))
    }
}
