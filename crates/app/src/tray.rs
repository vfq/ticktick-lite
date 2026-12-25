//! 系统托盘：显示/隐藏窗口、退出。
//!
//! gpui 无内置托盘，这里使用 `tray-icon` crate + 轮询桥：
//! 托盘事件经 crossbeam channel 取出，在 gpui 前台 executor 中处理。

use std::cell::RefCell;
use std::time::Duration;

use gpui_kit::*;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::platform;

const MENU_ID_SHOW: &str = "tray-show";
const MENU_ID_QUIT: &str = "tray-quit";

thread_local! {
    /// `TrayIcon` 由主线程显式持有，**不能**放进 detach 轮询任务的局部变量里：
    /// 轮询 `loop` 永不自然结束，`cx.quit()` 时 gpui 只 PostQuitMessage 并 shutdown 窗口，
    /// 不会同步 drop 该循环任务里的局部 `_tray`——`TrayIcon::drop` 里的
    /// `Shell_NotifyIconW(NIM_DELETE)` 就不会执行，进程退出后 Explorer 留下幽灵图标，
    /// 直到鼠标划过才惰性清理（BUG-0017）。
    static TRAY: RefCell<Option<tray_icon::TrayIcon>> = const { RefCell::new(None) };
}

/// 在主线程立即从系统通知栏移除托盘图标（幂等，可重复调用）。
///
/// `TrayIcon::drop` 会同步调 `Shell_NotifyIconW(NIM_DELETE)` 并销毁其隐藏窗口，
/// 不依赖后续消息泵或任务析构顺序。调用方必须在主线程调用（本 crate 所有调用点均在主线程）。
pub fn remove_tray_icon() {
    let taken = TRAY.with(|t| t.borrow_mut().take());
    if taken.is_some() {
        drop(taken);
        log::info!("托盘图标已主动移除");
    }
}

/// 载入应用图标（32×32 PNG，构建期内嵌，不依赖运行时文件）。
///
/// PNG 已是 RGBA（colortype 6），直接交给 tray-icon；解码失败返回 `None`，
/// 托盘仍会创建，只是没有图标——不能让图标问题阻断整个托盘。
fn make_icon() -> Option<Icon> {
    let bytes = include_bytes!("../assets/icon-32.png");
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes.as_slice()));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let rgba = buf[..info.buffer_size()].to_vec();
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

/// 安装托盘并启动事件轮询。窗口句柄用于“显示窗口”时还原。
pub fn spawn_tray(cx: &mut App, handle: AnyWindowHandle) {
    let menu = Menu::new();
    let show_item = MenuItem::with_id(MENU_ID_SHOW, "显示窗口", true, None);
    let quit_item = MenuItem::with_id(MENU_ID_QUIT, "退出", true, None);
    let _ = menu.append_items(&[&show_item, &quit_item]);

    let Some(icon) = make_icon() else {
        log::warn!("无法创建托盘图标，跳过托盘");
        return;
    };

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Toktok")
        .with_icon(icon)
        .build();

    let Ok(tray) = tray else {
        log::warn!("托盘创建失败: {:?}", tray.err());
        return;
    };
    TRAY.with(|t| *t.borrow_mut() = Some(tray));

    // 兜底 1：App::shutdown 收集 quit_observers 时会同步调用 on_app_quit 闭包本体
    // （`let future = on_quit(cx)`），因此闭包内非 async 部分的 remove_tray_icon()
    // 会在所有退出路径（cx.quit()、系统结束会话等）上同步执行，先于退出后的 block_on。
    cx.on_app_quit(|_cx| {
        remove_tray_icon();
        async {}
    })
    .detach();

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;

            let mut show = false;
            let mut quit = false;

            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Down,
                    ..
                } = event
                {
                    show = true;
                }
            }
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                match event.id().0.as_str() {
                    MENU_ID_SHOW => show = true,
                    MENU_ID_QUIT => quit = true,
                    _ => {}
                }
            }

            if show {
                let _ = cx.update(|app| {
                    let _ = handle.update(app, |_view, window, _app| {
                        platform::show_window(window);
                    });
                });
            }
            if quit {
                // 兜底 2：先同步删掉托盘图标再请求退出（当前就在主线程前台任务里）
                remove_tray_icon();
                let _ = cx.update(|cx| {
                    cx.quit();
                });
                break;
            }
        }
    })
    .detach();
}
