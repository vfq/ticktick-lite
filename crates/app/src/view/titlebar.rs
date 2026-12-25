//! 自绘标题栏：拖动区 + 番茄钟入口 / 设置 / 置顶 / 最小化到托盘。
//!
//! 按钮全部换成组件库的 `Button`（Ghost + XSmall）：悬停底色、焦点环、
//! 无障碍角色都由组件负责，不用再自己维护 hover 态。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme_ext as tx;

use super::RootView;

pub fn render_titlebar(view: &RootView, _window: &mut Window, cx: &mut Context<RootView>) -> Div {
    let topmost = view.settings.read(cx).get().topmost;

    let bar = div()
        .h(px(tx::TITLEBAR_H))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .pr_1()
        .border_b_1()
        .border_color(tx::rgba(tx::BORDER))
        .bg(tx::rgba(tx::BG_SUB))
        .child(
            // 拖动区：用 window_control_area 走平台的 WM_NCHITTEST → HTCAPTION。
            // 不能用 window.start_window_move()——gpui-pre 在 Windows 后端把该方法
            // 实现成了空函数（BUG-0001）。按钮必须放在拖动区**外**，否则点击被吞。
            div()
                .id("titlebar-drag")
                .flex_1()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .pl_3()
                .window_control_area(WindowControlArea::Drag)
                .child(div().w_2().h_2().rounded_full().bg(tx::rgba(tx::FOCUS)))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tx::rgba(tx::TEXT))
                        .child("Toktok"),
                ),
        );

    // 番茄钟入口：平时只显示 🍅，计时中显示倒计时（REQ-0003）。
    // 用 shadowing 而不是 `mut bar`：关掉 pomodoro feature 时不会有 unused_mut。
    #[cfg(feature = "pomodoro")]
    let bar = {
        let (label, ticking) = view.pomodoro_entry(cx);
        bar.child(
            Button::new("btn-pomodoro")
                .label(label)
                .ghost()
                .xsmall()
                // 计时中强调色，Idle 时低调
                .when(ticking, |b| {
                    b.text_color(tx::rgba(tx::DANGER))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .tooltip("番茄钟")
                .on_click(cx.listener(|this, _, _window, cx| this.toggle_pomodoro(cx))),
        )
    };

    bar.child(
        Button::new("btn-settings")
            .label("⚙")
            .ghost()
            .xsmall()
            .tooltip("设置")
            .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
    )
    .child(
        Button::new("btn-pin")
            .label("置顶")
            .ghost()
            .xsmall()
            .when(topmost, |b| b.text_color(tx::rgba(tx::ACCENT)))
            .tooltip(if topmost {
                "取消置顶"
            } else {
                "始终置顶"
            })
            .on_click(cx.listener(|this, _, _window, cx| {
                this.settings
                    .update(cx, |store, cx| store.edit(cx, |s| s.topmost = !s.topmost));
            })),
    )
    .child(
        Button::new("btn-hide")
            .label("—")
            .ghost()
            .xsmall()
            .tooltip("最小化到托盘")
            .on_click(cx.listener(|this, _, window, cx| {
                this.hide_to_tray(window, cx);
            })),
    )
    .child(
        // ✕ = 真退出。以前它和「—」都只是隐藏到托盘，用户点完 ✕ 发现进程还在、
        // 托盘图标还在，再双击 exe 又多一个进程（BUG-0010）——那正是没有单实例
        // 保护时的放大效应。现在两键语义分开：— 留在后台，✕ 结束进程。
        Button::new("btn-close")
            .label("✕")
            .ghost()
            .xsmall()
            .danger()
            .tooltip("退出 Toktok")
            .on_click(cx.listener(|_this, _, _window, cx| {
                // BUG-0017：点 ✕ 的当下就同步移除托盘图标，不能等 detach 轮询任务析构
                crate::tray::remove_tray_icon();
                cx.quit();
            })),
    )
}
