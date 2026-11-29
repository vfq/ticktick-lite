//! 滴答 Lite —— 桌面悬浮小窗 Todo 应用
//!
//! 技术栈：Rust + gpui（经 gpui-kit 单一依赖引入）+ SQLite。
//! 功能：无边框置顶小窗、多 vault 清单、任务标签与优先级颜色、
//! 已完成任务按 vault 导出 JSON、番茄钟插件、系统托盘。

mod platform;
mod settings_store;
mod state;
mod theme_ext;
mod tray;
mod view;

use gpui_kit::prelude::*;
use gpui_kit::*;
use ticktick_core::Database;

fn main() {
    env_logger::init();

    // 通知要显示成「滴答 Lite」而不是 PowerShell，必须先把 AUMID 写进注册表
    platform::register_aumid();

    let db = Database::new(state::db_path()).expect("无法打开数据库");
    state::ensure_seeded(&db).expect("初始化种子数据失败");

    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    app.run(move |cx| {
        gpui_kit::init(cx);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(theme_ext::WINDOW_W), px(theme_ext::WINDOW_H)),
                cx,
            ))),
            // 无边框小窗，标题栏自绘
            titlebar: None,
            window_min_size: Some(size(px(340.0), px(480.0))),
            ..Default::default()
        };

        // 设置是跨窗口的单一真相：主窗与设置窗共享同一个实体
        let settings = cx.new(|cx| settings_store::SettingsStore::new(db.clone(), cx));
        let db2 = db.clone();
        let settings2 = settings.clone();
        // open_window 返回 (窗口句柄, 根视图实体)
        let (window_handle, _root) = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| view::RootView::new(window, cx, db2, settings2))
        })
        .expect("无法创建主窗口");

        // gpui-pre-windows 0.3.10 的 WindowsWindow::new 在 show=true 时走
        // `SetWindowPlacement(hwnd, placement)`，但该 placement 是从刚创建（尚无
        // WS_VISIBLE）的窗口 GetWindowPlacement 读回来的，showCmd 仍是 SW_HIDE，
        // 于是窗口对象建好了却不显示。这里显式补一次 ShowWindow（BUG-0003）。
        let _ = window_handle.update(cx, |_, window, _| platform::show_window(window));

        tray::spawn_tray(cx, window_handle);
    });
}
