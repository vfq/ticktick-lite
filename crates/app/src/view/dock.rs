//! 副窗口的并排 + 磁吸底座（REQ-0014）：设置窗、任务编辑、清单编辑、导出选项、
//! 删除确认全部走这一套打开方式。
//!
//! 行为约定：
//! - 打开时根据主窗在显示器可见工作区中的位置，自动选左侧或右侧横向并排、顶边对齐；
//! - 标题栏自绘，`window_control_area(Drag)` 走系统 HTCAPTION 拖动，随时可自由移动；
//! - 拖动中不抢光标；松手且位置稳定约 200ms 后，若靠近主窗左/右并排位置则自动吸附
//!   对齐；吸附状态下主窗移动副窗跟着平移；把副窗拉远即脱开，恢复普通浮动窗口。
//!
//! **线程 / 借用纪律**：所有 `SetWindowPos`（`platform::move_client_origin_to`）
//! 与 `SetWindowLongPtrW(GWLP_HWNDPARENT)` 都在 `window_handle.update` 与点击闭包外
//! 执行（一次性修正放在前台 spawn 任务里，吸附移动直接在 spawn 循环里调用），避免
//! `SetWindowPos` 同步派发 `WM_MOVE` 重入窗口借用导致 `RefCell already borrowed`。

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::ThemeChoice;
use toktok_core::dock::{self, DockMachine, DockSide, Rect};
use windows::Win32::Foundation::HWND;

use crate::platform;
use crate::theme_ext as tx;

pub const SECONDARY_HEADER_H: f32 = 34.0;
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 描述一个待打开的吸附副窗口的外观与初始尺寸。
#[derive(Clone, Copy)]
pub struct DockedSpec {
    pub title: &'static str,
    pub width: f32,
    pub height: f32,
    pub min_height: Option<f32>,
    pub resizable: bool,
    pub topmost: bool,
    pub theme: ThemeChoice,
}

/// 统一自绘标题栏：左侧整条是拖动区，右侧 ✕ 关闭（关闭只关本窗口，不动主窗）。
pub fn secondary_header(drag_id: &'static str, title: &str) -> Div {
    div()
        .h(px(SECONDARY_HEADER_H))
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
                .id(drag_id)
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
                        .child(title.to_string()),
                ),
        )
        .child(
            div()
                .id("dock-close")
                .cursor_pointer()
                .px_3()
                .h_full()
                .flex()
                .items_center()
                .text_sm()
                .text_color(tx::rgba(tx::TEXT_MUTED))
                .hover(|s| s.bg(tx::rgba(tx::BG_HOVER)).text_color(tx::rgba(tx::TEXT)))
                .on_click(|_, window, _| window.remove_window())
                .child("✕"),
        )
}

/// 在 `main_handle` 所在显示器可见工作区里挑一块给主窗用（重叠面积最大）。
fn visible_rect_for(main_rect: Rect, cx: &App) -> Rect {
    let candidates: Vec<Rect> = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.visible_bounds();
            Rect::new(
                b.origin.x.as_f32(),
                b.origin.y.as_f32(),
                b.size.width.as_f32(),
                b.size.height.as_f32(),
            )
        })
        .collect();
    let Some(first) = candidates.first().copied() else {
        return Rect::new(0.0, 0.0, 1920.0, 1040.0);
    };
    candidates
        .into_iter()
        .max_by(|a, b| {
            a.overlap_area(main_rect)
                .partial_cmp(&b.overlap_area(main_rect))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|best| {
            if best.overlap_area(main_rect) > 0.0 {
                best
            } else {
                first
            }
        })
        .unwrap_or(first)
}

/// 直接在调用方持有的主窗 `&Window` 上读客户区逻辑矩形（不借任何 RefCell）。
///
/// **不能**在这里用 `main_handle.update(...)`：打开副窗口的入口都在主窗的点击
/// 回调里，主窗窗口与根视图正处于借用中，再 `update` 主窗会失败（Err），
/// 拿到兜底的居中坐标后按错误的 `DockSide` 吸附就会把副窗盖到主窗身上。
fn main_client_rect_of(main_window: &Window) -> (Option<HWND>, Rect) {
    let hwnd = platform::hwnd_of(main_window);
    let rect = hwnd
        .and_then(|h| platform::client_rect_logical(h, main_window.scale_factor()))
        .unwrap_or_else(|| {
            let b = main_window.bounds();
            Rect::new(
                b.origin.x.as_f32(),
                b.origin.y.as_f32(),
                b.size.width.as_f32(),
                b.size.height.as_f32(),
            )
        });
    (hwnd, rect)
}

/// 打开一个与主窗横向并排的副窗口，并挂上磁吸 / 跟随控制器。
pub fn open_docked<V: Render>(
    main_window: &Window,
    spec: DockedSpec,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    open_docked_impl(main_window, spec, false, build, cx)
}

/// 打开一个初始**居中浮在宿主窗口正上方**的副窗口（用于编辑器的临时范围确认窗：
/// 不遮挡主窗列表、owner 为宿主窗所以始终位于其上；用户仍可自由拖动并保留靠拢磁吸）。
pub fn open_centered_on_host<V: Render>(
    host_window: &Window,
    spec: DockedSpec,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    open_docked_impl(host_window, spec, true, build, cx)
}

fn open_docked_impl<V: Render>(
    host_window: &Window,
    spec: DockedSpec,
    center_on_host: bool,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    let main_handle = host_window.window_handle();
    let (main_hwnd, main_rect) = main_client_rect_of(host_window);
    let visible = visible_rect_for(main_rect, cx);
    let (pos, side_opt) = if center_on_host {
        let rx = main_rect.x + (main_rect.w - spec.width) / 2.0;
        let ry = main_rect.y + (main_rect.h - spec.height) / 2.0;
        let max_x = (visible.right() - spec.width).max(visible.x);
        let max_y = (visible.bottom() - spec.height).max(visible.y);
        let x = rx.clamp(visible.x, max_x).round() as i32;
        let y = ry.clamp(visible.y, max_y).round() as i32;
        ((x, y), None)
    } else {
        let (p, s) = dock::initial_dock_pos(main_rect, spec.width, spec.height, visible);
        (p, Some(s))
    };

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(pos.0 as f32), px(pos.1 as f32)),
            size(px(spec.width), px(spec.height)),
        ))),
        titlebar: None,
        is_resizable: spec.resizable,
        window_min_size: spec.min_height.map(|mh| size(px(spec.width), px(mh))),
        ..Default::default()
    };

    let (new_handle, view) = gpui_kit::open_window(options, cx, build)?;

    // 先应用主题、补显式显示、设窗口标题（GPUI Normal 窗口没有系统标题栏，
    // 但 Win32 窗口文本仍会显示在任务栏 / Alt+Tab 里），读 hwnd 与 scale。
    let mut own: Option<(HWND, f32)> = None;
    let _ = new_handle.update(cx, |_, window, cx| {
        tx::apply(spec.theme, Some(&mut *window), cx);
        window.set_window_title(spec.title);
        platform::show_window(window);
        if let Some(hwnd) = platform::hwnd_of(window) {
            own = Some((hwnd, window.scale_factor()));
        }
    });

    // SetWindowLongPtrW 改 owner 与 SetWindowPos 移动都会同步派发 WM_MOVE，
    // 必须放到前台 spawn 任务里、脱离当前点击 / 更新闭包后再执行。
    if let Some((own_hwnd, scale)) = own {
        cx.spawn(async move |_cx| {
            if let Some(mhwnd) = main_hwnd {
                platform::set_window_owner(own_hwnd, mhwnd);
            }
            platform::move_client_origin_to(own_hwnd, scale, pos.0, pos.1);
        })
        .detach();

        if spec.topmost {
            let _ = new_handle.update(cx, |_, w, _| platform::set_topmost(w, true));
        }

        attach_docking(new_handle, main_handle, pos, side_opt, cx).detach();
    }

    Ok((new_handle, view))
}

/// 启动副窗口的磁吸轮询任务。窗口关闭后 `own_handle.update` 返回 `Err`，循环自行结束。
///
/// 返回未 detach 的 `Task<()>` 供测试或调用方持有；正常路径直接 `.detach()`，
/// 靠窗口句柄失效自终止，不需要在每个视图里存 Task 字段。
pub fn attach_docking(
    own_handle: AnyWindowHandle,
    main_handle: AnyWindowHandle,
    initial_pos: (i32, i32),
    initial_side: Option<DockSide>,
    cx: &mut App,
) -> Task<()> {
    let own_hwnd = own_handle
        .update(cx, |_, w, _| platform::hwnd_of(w))
        .ok()
        .flatten();

    cx.spawn(async move |cx| {
        let mut machine = match initial_side {
            Some(side) => DockMachine::new(side, initial_pos),
            None => DockMachine::new_floating(initial_pos),
        };
        loop {
            cx.background_executor().timer(POLL_INTERVAL).await;

            // 窗口已关闭则退出轮询
            let Ok((scale, own_visible)) = own_handle.update(cx, |_, w, _| {
                (w.scale_factor(), platform::is_window_visible(w))
            }) else {
                break;
            };
            let Some(own_hwnd) = own_hwnd else { break };
            if !own_visible {
                continue;
            }
            // 主窗隐藏到托盘时暂停跟随与吸附（副窗本已随 hide_to_tray 关闭，这里再兜一层）
            let Ok(main_vis) = main_handle.update(cx, |_, w, _| platform::is_window_visible(w))
            else {
                break;
            };
            if !main_vis {
                continue;
            }

            // 纯读坐标（ClientToScreen / GetClientRect 不发消息，闭包里安全）
            let main_pair = main_handle.update(cx, |_, w, _| {
                platform::hwnd_of(w)
                    .and_then(|h| platform::client_rect_logical(h, w.scale_factor()))
            });
            let Ok(Some(main_rect)) = main_pair else {
                continue;
            };
            let Some(own_rect) = platform::client_rect_logical(own_hwnd, scale) else {
                continue;
            };
            // visible_rect_for 需要 &App，通过只读 update 拿一次显示器工作区列表
            let visible = own_handle
                .update(cx, |_, _w, app| visible_rect_for(main_rect, app))
                .ok();
            let Some(visible) = visible else { continue };

            let pos = (own_rect.x.round() as i32, own_rect.y.round() as i32);
            let mouse_down = platform::left_button_down();
            // 注意：这里已在所有 `.update` 闭包之外，SetWindowPos 不会重入借用
            if let Some(target) =
                machine.tick(pos, own_rect.w, own_rect.h, main_rect, visible, mouse_down)
            {
                platform::move_client_origin_to(own_hwnd, scale, target.0, target.1);
            }
        }
    })
}
