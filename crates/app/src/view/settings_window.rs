//! 独立设置窗口：常规 / 番茄钟 / 标签三个分区。
//!
//! 形态为**另一个 gpui 窗口**（用户已选定），而非主窗覆盖层。
//! 窗口自绘 32px 标题栏：gpui 的 Windows 后端只在 `WindowKind::Dialog` 时设
//! `WS_CAPTION`，`WindowKind::Normal` 即便 `titlebar: Some(..)` 也拿不到系统标题栏
//! （见 `gpui-pre-windows-0.3.10/src/window.rs` 的 `dw_style` 组装），
//! 因此与主窗用同一套 `window_control_area(Drag)` 做法。

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, NumberInput};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::AppSettings;
use toktok_core::model::{TAG_PALETTE, color_to_hex};
use toktok_core::settings::{OPACITY_MAX, OPACITY_MIN, ThemeChoice};
use toktok_store::{Store, TagCount};

use crate::platform;
use crate::settings_store::{SettingsChanged, SettingsStore};
use crate::theme_ext as tx;

// 组件库的 Switch / NumberInput 比自绘控件更高更宽，窗口相应放宽
const WIN_W: f32 = 460.0;
const WIN_H: f32 = 600.0;
const NAV_W: f32 = 104.0;
const HEADER_H: f32 = 34.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Pomodoro,
    Tags,
}

impl Section {
    const ALL: [Section; 3] = [Section::General, Section::Pomodoro, Section::Tags];

    fn label(self) -> &'static str {
        match self {
            Section::General => "常规",
            Section::Pomodoro => "番茄钟",
            Section::Tags => "标签",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Section::General => "nav-general",
            Section::Pomodoro => "nav-pomodoro",
            Section::Tags => "nav-tags",
        }
    }
}

/// 打开设置窗口；已存在则把它提到前台，避免开出多个副本。
///
/// `handle` 由主窗持有。判活靠 `AnyWindowHandle::update`——窗口关闭后它会返回 Err。
pub fn open_or_focus(
    handle: &mut Option<AnyWindowHandle>,
    cx: &mut App,
    store: Store,
    settings: Entity<SettingsStore>,
) {
    if let Some(existing) = *handle {
        if existing
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return;
        }
        *handle = None;
    }

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(WIN_W), px(WIN_H)),
            cx,
        ))),
        titlebar: None,
        window_min_size: Some(size(px(WIN_W), px(420.0))),
        ..Default::default()
    };

    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| SettingsWindow::new(window, cx, store, settings))
    });

    match opened {
        Ok((new_handle, _view)) => {
            // 与主窗同一个坑（BUG-0003）：gpui-pre-windows 的 show=true 分支拿
            // showCmd=SW_HIDE 的 placement 调 SetWindowPlacement，窗口建好却不显示。
            // 设置窗走的是另一条 open_window，必须同样补一次显式显示。
            let _ = new_handle.update(cx, |_, window, _| platform::show_window(window));
            *handle = Some(new_handle);
        }
        Err(e) => log::error!("打开设置窗口失败: {e}"),
    }
}

pub struct SettingsWindow {
    store: Store,
    settings: Entity<SettingsStore>,
    section: Section,
    tags: Vec<TagCount>,
    /// 新建标签输入框
    new_tag: Entity<InputState>,
    /// 番茄钟四个时长参数。用组件库的 `NumberInput`（自带 −/＋）绑定，
    /// 越界钳制仍由 `AppSettings::edit` 统一做，输入框只负责把文本变成数字。
    num_focus: Entity<InputState>,
    num_short: Entity<InputState>,
    num_long: Entity<InputState>,
    num_rounds: Entity<InputState>,
    /// 主窗透明度滑杆（50–100%）。受控：值写回设置后由 `SettingsChanged`
    /// 反向同步，外部（手改数据库）变更也能把滑杆拨到正确位置。
    opacity_slider: Entity<SliderState>,
    /// 正在改名的标签：`(tag_id, 输入框)`
    rename: Option<(String, Entity<InputState>)>,
    /// 展开调色板的标签
    palette_for: Option<String>,
    /// 等待二次确认删除的标签
    delete_confirm: Option<String>,
    error: Option<String>,
    _subs: Vec<Subscription>,
}

impl SettingsWindow {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        store: Store,
        settings: Entity<SettingsStore>,
    ) -> Self {
        let new_tag = cx.new(|cx| InputState::new(window, cx).placeholder("新标签名称，回车创建"));

        let mut subs = Vec::new();
        subs.push(
            cx.subscribe_in(&new_tag, window, |this, _input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.create_tag(window, cx);
                }
            }),
        );
        // 另一侧（如主窗）改了设置也要立刻反映到本窗口；主题还要跟着切
        subs.push(cx.subscribe_in(
            &settings,
            window,
            |this, _store, _event: &SettingsChanged, window, cx| {
                let s = this.settings.read(cx).get();
                tx::apply(s.theme, Some(&mut *window), cx);
                // 滑杆值同步（例如设置被外部修改）；拖动过程中值相等时不回写，
                // 避免「拖动 → 广播 → set_value」抖动
                let current = this.opacity_slider.read(cx).value().end();
                if (current - s.opacity as f32).abs() >= 0.5 {
                    this.opacity_slider.update(cx, |state, cx| {
                        state.set_value(s.opacity as f32, window, cx);
                    });
                }
                this.reload_tags(cx);
                cx.notify();
            },
        ));

        let initial_opacity = settings.read(cx).get().opacity;
        let opacity_slider = cx.new(|_| {
            SliderState::new()
                .min(OPACITY_MIN as f32)
                .max(OPACITY_MAX as f32)
                .step(1.0)
                .default_value(initial_opacity as f32)
        });
        subs.push(cx.subscribe_in(
            &opacity_slider,
            window,
            |this, _state, event: &SliderEvent, _window, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let v = value.end().round() as u32;
                this.settings
                    .update(cx, |store, cx| store.edit(cx, |s| s.opacity = v));
                cx.notify();
            },
        ));

        let p = settings.read(cx).get().pomodoro;
        let (num_focus, sub) = number_field(window, cx, p.focus_mins, |s, v| {
            s.pomodoro.focus_mins = v;
        });
        subs.push(sub);
        let (num_short, sub) = number_field(window, cx, p.short_break_mins, |s, v| {
            s.pomodoro.short_break_mins = v;
        });
        subs.push(sub);
        let (num_long, sub) = number_field(window, cx, p.long_break_mins, |s, v| {
            s.pomodoro.long_break_mins = v;
        });
        subs.push(sub);
        let (num_rounds, sub) = number_field(window, cx, p.rounds_per_long_break, |s, v| {
            s.pomodoro.rounds_per_long_break = v;
        });
        subs.push(sub);

        let mut me = Self {
            store,
            settings,
            section: Section::General,
            tags: Vec::new(),
            new_tag,
            num_focus,
            num_short,
            num_long,
            num_rounds,
            opacity_slider,
            rename: None,
            palette_for: None,
            delete_confirm: None,
            error: None,
            _subs: subs,
        };
        me.reload_tags(cx);
        // 窗口自己的第一帧也要用上当前主题（`System` 要读本窗口的 appearance）
        let theme = me.settings.read(cx).get().theme;
        tx::apply(theme, Some(window), cx);
        me
    }

    fn reload_tags(&mut self, cx: &mut Context<Self>) {
        self.submit(
            cx,
            |store| async move { store.list_tags_with_counts().await },
            |this, result, cx| {
                match result {
                    Ok(tags) => this.tags = tags,
                    Err(e) => {
                        this.error = Some(e.to_string());
                        log::error!("读取标签失败: {e}");
                    }
                }
                cx.notify();
            },
        );
    }

    fn create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_tag.read(cx).value().to_string();
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.submit_in(
            window,
            cx,
            move |store| async move { store.create_tag(name, None).await },
            |this, result, window, cx| {
                match result {
                    Ok(_) => {
                        this.error = None;
                        this.new_tag
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        // BUG-0011：新标签还没有任何任务关联，主窗的标签清单
                        // 必须收到广播才会重新拉取，否则快速添加里选不到它
                        this.settings
                            .update(cx, |store, cx| store.notify_changed(cx));
                    }
                    // 重名等冲突把原因显示在页脚，不弹窗打断
                    Err(e) => this.error = Some(e.to_string()),
                }
                this.reload_tags(cx);
                cx.notify();
            },
        );
    }

    fn begin_rename(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tag_id: &str,
        name: &str,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("标签名"));
        input.update(cx, |state, cx| state.set_value(name, window, cx));
        self.rename = Some((tag_id.to_string(), input));
        self.palette_for = None;
        self.delete_confirm = None;
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some((tag_id, input)) = self.rename.clone() else {
            return;
        };
        let name = input.read(cx).value().to_string();
        let name = name.trim().to_string();
        if name.is_empty() {
            self.error = Some("标签名不能为空".to_string());
            cx.notify();
            return;
        }
        self.submit(
            cx,
            move |store| async move { store.rename_tag(tag_id, name).await },
            |this, result, cx| {
                match result {
                    Ok(()) => {
                        this.rename = None;
                        this.error = None;
                        this.reload_tags(cx);
                        // 改名不影响任务数据，但主窗的标签 chip 要跟着变，广播一次
                        this.settings
                            .update(cx, |store, cx| store.notify_changed(cx));
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            },
        );
    }

    fn set_tag_color(&mut self, cx: &mut Context<Self>, tag_id: &str, hex: u32) {
        let id = tag_id.to_string();
        let color = color_to_hex(hex);
        self.submit(
            cx,
            move |store| async move { store.set_tag_color(id, Some(color)).await },
            |this, result, cx| {
                match result {
                    Err(e) => this.error = Some(e.to_string()),
                    Ok(()) => {
                        this.palette_for = None;
                        this.error = None;
                        this.reload_tags(cx);
                        this.settings
                            .update(cx, |store, cx| store.notify_changed(cx));
                    }
                }
                cx.notify();
            },
        );
    }

    fn delete_tag(&mut self, cx: &mut Context<Self>, tag_id: &str) {
        let id = tag_id.to_string();
        self.submit(
            cx,
            move |store| async move { store.delete_tag(id).await },
            |this, result, cx| {
                match result {
                    Err(e) => this.error = Some(e.to_string()),
                    Ok(()) => {
                        this.delete_confirm = None;
                        this.error = None;
                        this.reload_tags(cx);
                        this.settings
                            .update(cx, |store, cx| store.notify_changed(cx));
                    }
                }
                cx.notify();
            },
        );
    }

    /// 提交一次读写层操作（与主窗同一套桥，见 [`crate::bridge`]）。
    fn submit<T, Fut, After>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Store) -> Fut + 'static,
        after: After,
    ) where
        T: 'static,
        Fut: std::future::Future<Output = toktok_core::Result<T>> + 'static,
        After: FnOnce(&mut Self, toktok_core::Result<T>, &mut Context<Self>) + 'static,
    {
        crate::bridge::submit(self.store.clone(), cx, work, after);
    }

    /// [`SettingsWindow::submit`] 需要窗口的版本。
    fn submit_in<T, Fut, After>(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(Store) -> Fut + 'static,
        after: After,
    ) where
        T: 'static,
        Fut: std::future::Future<Output = toktok_core::Result<T>> + 'static,
        After: FnOnce(&mut Self, toktok_core::Result<T>, &mut Window, &mut Context<Self>) + 'static,
    {
        crate::bridge::submit_in(self.store.clone(), window, cx, work, after);
    }

    /// 组件库的 `Switch` 是受控组件：回调只给「想要的新值」，写回由我们做。
    fn switch(
        &self,
        cx: &mut Context<Self>,
        id: &'static str,
        on: bool,
        apply: impl Fn(&mut AppSettings, bool) + 'static,
    ) -> Switch {
        let weak = cx.entity().downgrade();
        Switch::new(id).checked(on).with_size(Size::Small).on_click(
            move |checked: &bool, _window, cx: &mut App| {
                let value = *checked;
                let _ = weak.update(cx, |this, cx| {
                    this.settings
                        .update(cx, |store, cx| store.edit(cx, |s| apply(s, value)));
                });
            },
        )
    }

    // ------------------------------------------------------------------
    // 渲染
    // ------------------------------------------------------------------

    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        div()
            .h(px(HEADER_H))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .border_b_1()
            .border_color(tx::rgba(tx::BORDER))
            .bg(tx::rgba(tx::BG_SUB))
            .child(
                div()
                    .id("settings-drag")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .pl_3()
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tx::rgba(tx::TEXT_MUTED))
                            .child("设置"),
                    ),
            )
            .child(
                div()
                    .id("settings-close")
                    .cursor_pointer()
                    .px_3()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_sm()
                    .text_color(tx::rgba(tx::TEXT_MUTED))
                    .hover(|s| s.bg(tx::rgba(tx::BG_HOVER)).text_color(tx::rgba(tx::TEXT)))
                    .on_click(cx.listener(|_this, _, window, _cx| window.remove_window()))
                    .child("✕"),
            )
    }

    fn render_nav(&self, cx: &mut Context<Self>) -> Div {
        let mut nav = div()
            .w(px(NAV_W))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(tx::rgba(tx::BG_SUB));

        for section in Section::ALL {
            let selected = self.section == section;
            nav = nav.child(
                div()
                    .id(section.id())
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .when(selected, |d| {
                        d.bg(tx::rgba(tx::BG_ACTIVE))
                            .text_color(tx::rgba(tx::ACCENT))
                    })
                    .when(!selected, |d| d.text_color(tx::rgba(tx::TEXT_MUTED)))
                    .hover(|s| s.bg(tx::rgba(tx::BG_HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.section = section;
                        cx.notify();
                    }))
                    .child(section.label()),
            );
        }
        nav
    }

    fn render_content(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let body = match self.section {
            Section::General => self.render_general(cx),
            Section::Pomodoro => self.render_pomodoro(cx),
            Section::Tags => self.render_tags(cx),
        };

        let mut wrap = div()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(body);

        if let Some(err) = &self.error {
            wrap = wrap.child(
                div()
                    .mt_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(tx::rgba(tx::DANGER).opacity(0.08))
                    .text_xs()
                    .text_color(tx::rgba(tx::DANGER))
                    .child(err.clone()),
            );
        }
        wrap
    }

    fn render_general(&self, cx: &mut Context<Self>) -> Div {
        let s = self.settings.read(cx).get();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_title("外观"))
            .child(setting_row_stacked(
                "主题",
                "跟随系统时使用 Windows 的深浅色设置",
                self.theme_row(cx, s.theme),
            ))
            .child(section_title("窗口"))
            .child(setting_row(
                "始终置顶",
                "让窗口浮在其他应用之上",
                self.switch(cx, "switch-topmost", s.topmost, |s, v| s.topmost = v),
            ))
            .child(setting_row(
                "显示已完成",
                "任务列表包含已勾选的条目",
                self.switch(cx, "switch-completed", s.show_completed, |s, v| {
                    s.show_completed = v
                }),
            ))
            .child(setting_row_stacked(
                "窗口透明度",
                "50% – 100%，调低后待办小窗会透出桌面背景",
                self.opacity_row(cx, s.opacity),
            ))
    }

    /// 透明度滑杆 + 百分比读数。滑杆本身由组件库渲染，事件沿
    /// `SliderEvent::Change/Release` 发回并写入设置（见 `SettingsWindow::new`）。
    fn opacity_row(&self, _cx: &mut Context<Self>, opacity: u32) -> Stateful<Div> {
        div()
            .id("opacity-row")
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Slider::new(&self.opacity_slider).horizontal().w_full()),
            )
            .child(
                div()
                    .w(px(44.0))
                    .flex_shrink_0()
                    .text_right()
                    .text_sm()
                    .text_color(tx::rgba(tx::TEXT_MUTED))
                    .child(format!("{opacity}%")),
            )
    }

    /// 三选一的分段控件。组件库没有 segmented control，用一排胶囊 Button 拼，
    /// 选中态染成强调色，其余 `ghost()`。
    ///
    /// 选中态**不能**用 gpui 的 `.hover()` 追加效果：`Button::render` 内部恒定注册
    /// 一次 hover 样式，叠加会 panic "hover style already set"。要换色就走
    /// `ButtonCustomVariant`，hover / active 一并配在变体里。
    fn theme_row(&self, cx: &mut Context<Self>, current: ThemeChoice) -> Div {
        let mut row = div().flex().flex_row().flex_wrap().gap_1();
        for choice in ThemeChoice::ALL {
            let button = Button::new(SharedString::from(format!("theme-{}", choice.as_str())))
                .label(choice.label())
                .xsmall()
                .rounded(px(999.0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settings
                        .update(cx, |store, cx| store.edit(cx, |s| s.theme = choice));
                    // 订阅回调也会应用一次，这里先应用是为了让本帧立刻变色
                    let theme = this.settings.read(cx).get().theme;
                    tx::apply(theme, Some(window), cx);
                    cx.notify();
                }));
            row = row.child(if current == choice {
                let accent = tx::rgba(tx::ACCENT);
                let solid: Hsla = accent.into();
                button
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(solid)
                            .foreground(rgb(0xFFFFFF).into())
                            .hover(solid)
                            .active(solid),
                    )
                    .bg(accent)
                    .text_color(rgb(0xFFFFFF))
            } else {
                button.ghost()
            });
        }
        row
    }

    fn render_pomodoro(&self, cx: &mut Context<Self>) -> Div {
        let s = self.settings.read(cx).get();
        let p = s.pomodoro;

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_title("时长（分钟）"))
            .child(setting_row(
                "专注",
                "1 – 180",
                NumberInput::new(&self.num_focus)
                    .with_size(Size::Small)
                    .w(px(112.0)),
            ))
            .child(setting_row(
                "短休息",
                "1 – 60",
                NumberInput::new(&self.num_short)
                    .with_size(Size::Small)
                    .w(px(112.0)),
            ))
            .child(setting_row(
                "长休息",
                "1 – 120",
                NumberInput::new(&self.num_long)
                    .with_size(Size::Small)
                    .w(px(112.0)),
            ))
            .child(setting_row(
                "长休间隔",
                "连续几轮专注后长休息",
                NumberInput::new(&self.num_rounds)
                    .with_size(Size::Small)
                    .w(px(112.0)),
            ))
            .child(section_title("提醒"))
            .child(setting_row(
                "系统通知",
                "每个阶段结束时弹桌面通知",
                self.switch(cx, "switch-notify", p.notify, |s, v| s.pomodoro.notify = v),
            ))
    }

    fn render_tags(&mut self, cx: &mut Context<Self>) -> Div {
        let tags = self.tags.clone();
        let rename_id = self.rename.as_ref().map(|(id, _)| id.clone());
        let palette_for = self.palette_for.clone();
        let delete_confirm = self.delete_confirm.clone();

        let mut list = div().flex().flex_col().gap_1();

        if tags.is_empty() {
            list = list.child(
                div()
                    .py_4()
                    .text_xs()
                    .text_color(tx::rgba(tx::TEXT_FAINT))
                    .child("还没有标签。给任务打标签，或直接在下面新建。"),
            );
        }

        for item in &tags {
            let tag = &item.tag;
            let id = tag.id.clone();
            let hex = tag.color_hex();

            if delete_confirm.as_deref() == Some(tag.id.as_str()) {
                let del_id = id.clone();
                let cancel = cx.listener(|this, _, _, cx| {
                    this.delete_confirm = None;
                    cx.notify();
                });
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(tx::rgba(tx::DANGER).opacity(0.06))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(tx::rgba(tx::DANGER))
                                .child(format!("删除「{}」？任务本身不会被删除", tag.name)),
                        )
                        .child(small_button(
                            SharedString::from(format!("tag-del-cancel-{}", tag.id)),
                            "取消",
                            false,
                            cancel,
                        ))
                        .child(small_button(
                            SharedString::from(format!("tag-del-confirm-{}", tag.id)),
                            "删除",
                            true,
                            cx.listener(move |this, _, _, cx| {
                                this.delete_tag(cx, &del_id);
                            }),
                        )),
                );
                continue;
            }

            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .hover(|s| s.bg(tx::rgba(tx::BG_HOVER)))
                // 色点：点击展开调色板
                .child(
                    div()
                        .id(SharedString::from(format!("tag-dot-{}", tag.id)))
                        .cursor_pointer()
                        .size(px(14.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(hex))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.palette_for = if this.palette_for.as_deref() == Some(&id) {
                                None
                            } else {
                                Some(id.clone())
                            };
                            cx.notify();
                        })),
                );

            // 名称 / 改名输入
            if rename_id.as_deref() == Some(tag.id.as_str()) {
                let input = self.rename.as_ref().map(|(_, i)| i.clone()).unwrap();
                row = row
                    .child(div().flex_1().min_w_0().child(Input::new(&input)))
                    .child(small_button(
                        SharedString::from(format!("tag-rename-save-{}", tag.id)),
                        "保存",
                        false,
                        cx.listener(|this, _, _window, cx| this.commit_rename(cx)),
                    ))
                    .child(small_button(
                        SharedString::from(format!("tag-rename-cancel-{}", tag.id)),
                        "取消",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.rename = None;
                            cx.notify();
                        }),
                    ));
            } else {
                let name = tag.name.clone();
                let for_rename = tag.id.clone();
                let del_id = tag.id.clone();
                row = row
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .text_color(tx::rgba(tx::TEXT))
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(tx::rgba(tx::TEXT_FAINT))
                            .child(format!("{} 进行中", item.active)),
                    )
                    .child(small_button(
                        SharedString::from(format!("tag-rename-{}", tag.id)),
                        "✎",
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.begin_rename(window, cx, &for_rename, &name);
                        }),
                    ))
                    .child(small_button(
                        SharedString::from(format!("tag-delete-{}", tag.id)),
                        "✕",
                        true,
                        cx.listener(move |this, _, _, cx| {
                            this.delete_confirm = Some(del_id.clone());
                            this.palette_for = None;
                            cx.notify();
                        }),
                    ));
            }

            list = list.child(row);

            if palette_for.as_deref() == Some(tag.id.as_str()) {
                let mut palette = div().flex().flex_row().items_center().gap_2().px_2().pb_2();
                for hex in TAG_PALETTE {
                    let tid = tag.id.clone();
                    palette = palette.child(
                        div()
                            .id(SharedString::from(format!("pal-{}-{hex:06X}", tag.id)))
                            .cursor_pointer()
                            .size(px(18.0))
                            .rounded_full()
                            .bg(rgb(hex))
                            .border_1()
                            .border_color(tx::rgba(if hex == tag.color_hex() {
                                tx::TEXT
                            } else {
                                tx::BORDER
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_tag_color(cx, &tid, hex);
                            })),
                    );
                }
                list = list.child(palette);
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_title("全部标签"))
            .child(list)
            .child(
                div()
                    .mt_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(tx::rgba(tx::TEXT_FAINT))
                            .child("新建标签"),
                    )
                    .child(Input::new(&self.new_tag)),
            )
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.render_header(cx);
        let nav = self.render_nav(cx);
        let content = self.render_content(cx);

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tx::rgba(tx::BG))
            .text_color(tx::rgba(tx::TEXT))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(nav)
                    .child(content),
            )
    }
}

// ---------------------------------------------------------------------------
// 小构件
// ---------------------------------------------------------------------------

fn section_title(text: &'static str) -> Div {
    div()
        .mt_2()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tx::rgba(tx::TEXT_FAINT))
        .child(text)
}

fn setting_row(label: &'static str, hint: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .py_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .child(div().text_sm().child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(tx::rgba(tx::TEXT_FAINT))
                        .child(hint),
                ),
        )
        .child(control)
}

/// 控件较宽时用上下分层：标题 + 说明占一行，控件整行铺在下面。
///
/// `setting_row` 是左右两栏布局，控件宽度超过剩余空间时会被挤出面板（分段控件
/// 就踩过这个坑，"深色"直接被裁掉一半）。这里不靠 `flex_wrap` 兜底——折行后
/// `justify_between` 会把控件丢在奇怪的位置，不如明确分层。
fn setting_row_stacked(label: &'static str, hint: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .py_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .child(div().text_sm().child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(tx::rgba(tx::TEXT_FAINT))
                        .child(hint),
                ),
        )
        .child(control)
}

fn small_button(
    id: impl Into<ElementId>,
    label: &'static str,
    danger: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let button = Button::new(id.into())
        .label(label)
        .ghost()
        .xsmall()
        .on_click(on_click);
    if danger { button.danger() } else { button }
}

/// 绑定一个整数字段：`NumberInput` 负责 −/＋ 与文本输入，这里只做
/// 「文本 → 数字 → 写设置」，越界钳制交给 `AppSettings::edit`（REQ-0005 AC-3）。
fn number_field(
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
    initial: u32,
    apply: impl Fn(&mut AppSettings, u32) + 'static,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| {
        let mut state = InputState::new(window, cx);
        state.set_value(initial.to_string(), window, cx);
        state
    });
    let sub = cx.subscribe_in(&input, window, move |this, input, event, _window, cx| {
        if matches!(event, InputEvent::Change) {
            let text = input.read(cx).value().to_string();
            if let Ok(v) = text.trim().parse::<u32>() {
                this.settings
                    .update(cx, |store, cx| store.edit(cx, |s| apply(s, v)));
            }
        }
    });
    (input, sub)
}
