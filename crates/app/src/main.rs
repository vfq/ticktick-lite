//! Toktok —— 桌面悬浮小窗 Todo 应用
//!
//! 技术栈：Rust + gpui（经 gpui-kit 单一依赖引入）+ SQLite（经 toasty ORM）。
//! 功能：无边框置顶小窗、多清单、任务标签与优先级颜色、
//! 已完成任务按清单导出 JSON、番茄钟插件、系统托盘。
//!
//! 分层：`toktok-core`（模型与纯规则，无 IO）、`toktok-store`（toasty + tokio，
//! 异步读写）、本 crate（gpui 同步 UI）。见 `docs/adr/ADR-0008`。

// 发布版不挂控制台：msvc 默认把 bin 编成 CONSOLE 子系统（PE OptionalHeader
// Subsystem = 3），双击 exe 会先弹一个黑框，随后窗口才出来——看着像命令行程序崩了。
// 改成 GUI 子系统（= 2）后由系统直接进 WinMain，不分配控制台。
// debug 刻意保留控制台：日志走 stderr，本机调试要看得见（BUG-0009）。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod platform;
mod settings_store;
mod single_instance;
mod state;
mod theme_ext;
mod tray;
mod view;

use gpui_kit::prelude::*;
use gpui_kit::*;
use toktok_core::AppSettings;
use toktok_store::Store;

fn main() {
    env_logger::init();

    // 单实例：第二个进程只负责把已有窗口叫到前台，然后立刻退出。
    // 否则关闭（隐藏到托盘）后再双击 exe 会起新进程 + 新托盘图标（BUG-0010）。
    if single_instance::already_running() {
        single_instance::activate_existing();
        return;
    }

    // 必须早于任何窗口创建：失败后系统会拒绝再改（BUG-0005）
    platform::enable_per_monitor_dpi();

    // 通知要显示成「Toktok」而不是 PowerShell，必须先把 AUMID 写进注册表
    platform::register_aumid();

    // 窗口创建前允许阻塞：打开库 + 跑迁移 + 读设置都发生在这一小段
    let store = Store::open(&state::db_path()).expect("无法打开数据库");
    state::ensure_seeded(&store).expect("初始化种子数据失败");
    let initial_settings = store.block_on(store.load_settings()).unwrap_or_else(|e| {
        log::error!("读取设置失败，使用默认值: {e}");
        AppSettings::default()
    });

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
        let settings =
            cx.new(|cx| settings_store::SettingsStore::new(store.clone(), initial_settings, cx));
        let store2 = store.clone();
        let settings2 = settings.clone();
        // open_window 返回 (窗口句柄, 根视图实体)
        let (window_handle, _root) = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| view::RootView::new(window, cx, store2, settings2))
        })
        .expect("无法创建主窗口");

        // gpui-pre-windows 0.3.10 的 WindowsWindow::new 在 show=true 时走
        // `SetWindowPlacement(hwnd, placement)`，但该 placement 是从刚创建（尚无
        // WS_VISIBLE）的窗口 GetWindowPlacement 读回来的，showCmd 仍是 SW_HIDE，
        // 于是窗口对象建好了却不显示。这里显式补一次 ShowWindow（BUG-0003）。
        //
        // 顺带应用主题：`System` 要读窗口的 appearance，只能在窗口建好之后。
        let theme = initial_settings.theme;
        let _ = window_handle.update(cx, |_, window, cx| {
            theme_ext::apply(theme, Some(window), cx);
            platform::show_window(window);
        });

        tray::spawn_tray(cx, window_handle);
    });
}
