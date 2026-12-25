//! Windows 平台能力：窗口置顶、隐藏/显示（托盘还原）、通知用的 AUMID 注册。

use gpui_kit::{Window, WindowBackgroundAppearance};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible, SW_HIDE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
};
use windows::core::PCWSTR;

/// 兜底声明进程级 PerMonitorV2 DPI 感知。
///
/// 实测无需自己嵌清单：rustc 给 `*-pc-windows-msvc` 生成的默认清单里已经带了
/// `<dpiAware>true/pm</dpiAware>` + `<dpiAwareness>PerMonitorV2</dpiAwareness>`，
/// 进程启动时就已经是 PerMonitorV2。因此这里的调用基本都会返回
/// `E_ACCESSDENIED`（已设定过不能再改），走 info 而不是 warn——这不是故障。
///
/// 之所以保留：一旦将来 rustc 的默认清单变了，这行还能兜住。自己嵌清单反而会
/// 撞上 `CVT1100 duplicate resource: MANIFEST`（BUG-0005）。
pub fn enable_per_monitor_dpi() {
    unsafe {
        if let Err(e) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) {
            log::info!("DPI 感知无需运行时设置（清单已声明 PerMonitorV2）: {e}");
        }
    }
}

/// 应用的 AppUserModelID。非 MSIX 打包的应用必须注册它，否则系统通知要么
/// 显示成「Windows PowerShell」（未设 app_id），要么直接发送失败（app_id 未注册）。
pub const AUMID: &str = "vfq.Toktok.Desktop";

/// 从 gpui 窗口取原生 HWND。
///
/// 注意必须使用完全限定语法：`Window::window_handle()` 这个 inherent 方法
/// 返回的是 gpui 的 `AnyWindowHandle`，而非原生句柄。
pub fn hwnd_of(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut core::ffi::c_void)),
        _ => None,
    }
}

/// rfd 文件对话框的父窗口快照。
///
/// gpui 的 `Window` 不是 `Send`，带不进后台线程；而文件对话框必须挪到后台线程
/// 去弹（见 [`crate::view::RootView::import_json`] 的说明，BUG-0014）。这里把
/// 原生 HWND 拷出来（`RawWindowHandle` 整体不是 `Send`，只能存 Win32 这一种），
/// 后台线程用它调 `FileDialog::set_parent`，对话框仍以主窗为 owner（模态、
/// 不会被主窗盖住）。
#[derive(Clone, Copy)]
pub struct DialogParent {
    window: Win32WindowHandle,
}

impl HasWindowHandle for DialogParent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: 句柄取自仍然存活的 gpui 窗口，对话框弹出期间窗口不会被销毁
        // （关闭主窗会连同对话框一起结束）。
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(self.window)) })
    }
}

impl HasDisplayHandle for DialogParent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: Windows 的 display handle 是空标记，没有生命周期约束。
        Ok(unsafe {
            DisplayHandle::borrow_raw(RawDisplayHandle::Windows(WindowsDisplayHandle::new()))
        })
    }
}

/// 取窗口的原生句柄快照，供后台线程上的 rfd 对话框当 owner。
pub fn dialog_parent(window: &Window) -> Option<DialogParent> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(DialogParent { window: h }),
        _ => None,
    }
}

/// 切换窗口置顶（始终悬浮于其他窗口之上）。
pub fn set_topmost(window: &Window, topmost: bool) {
    if let Some(hwnd) = hwnd_of(window) {
        let z = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                z,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// 当前窗口在桌面上是否可见（未隐藏 / 未在创建期）。
///
/// 用于判断「窗口位置观察者」收到的边界是不是真实的用户移动——创建期与
/// 隐藏到托盘时读到的边界不能写回数据库，否则下次启动会落在错误位置。
pub fn is_window_visible(window: &Window) -> bool {
    hwnd_of(window)
        .map(|hwnd| unsafe { IsWindowVisible(hwnd).as_bool() })
        .unwrap_or(false)
}

/// 按整窗透明度（百分比）设置窗口背景是否透明。
///
/// 透明度本身由视图根元素 `.opacity(alpha)` 逐图元叠加到 DComp 的预乘 alpha
/// 交换链上；这里负责把窗口清屏色从「不透明白」切到「全透明」——否则半透明
/// 内容底下仍垫着一层不透明底，看不到桌面。返回是否处于半透明模式。
pub fn set_window_translucency(window: &Window, opacity_percent: u32) -> bool {
    let translucent = opacity_percent < 100;
    window.set_background_appearance(if translucent {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    });
    translucent
}

/// 把窗口客户区左上角精确摆到逻辑坐标 (x, y)。
///
/// gpui-pre-windows 按 `WindowBounds::Windowed` 创建窗口时，把窗口高度方向的
/// 边框偏移 `height_offset` 均分到上下两边（`height_offset / 2`）。但无标题栏的
/// `WS_THICKFRAME` 窗口实际偏移是「上 0、下 8」（100% DPI），于是按保存位置
/// 复原时每次都会比上次高 4 物理像素，反复重启一路向上漂（BUG-0013）。
///
/// 这里在窗口建好后按实测偏差平移一次：逻辑坐标乘窗口自己的 `scale` 得到目标
/// 物理像素，与 `ClientToScreen` 读到的实际客户区原点求差，再用 `SetWindowPos`
/// 整体移动（`SWP_NOSIZE` 不改尺寸）。跨 DPI 显示器也成立。
///
/// **不要在 `window_handle.update` / `window.defer` 的闭包里调用**：
/// `SetWindowPos` 会同步派发 `WM_MOVE`，gpui 的移动回调当场再借一次窗口，
/// 撞上 `RefCell already borrowed`。调用方应在 `update` 返回之后直接拿 `hwnd` 调。
pub fn move_client_origin_to(hwnd: HWND, scale: f32, x: i32, y: i32) {
    let target_x = (x as f32 * scale).round() as i32;
    let target_y = (y as f32 * scale).round() as i32;
    unsafe {
        let mut client = POINT::default();
        if !ClientToScreen(hwnd, &mut client).as_bool() {
            return;
        }
        let (dx, dy) = (target_x - client.x, target_y - client.y);
        if dx == 0 && dy == 0 {
            return;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            rect.left + dx,
            rect.top + dy,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// 隐藏窗口到托盘。
pub fn hide_window(window: &Window) {
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// 从托盘还原并前置窗口。
pub fn show_window(window: &Window) {
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// 把 UTF-16 字符串转成带 NUL 结尾的缓冲，供 `RegSetValueExW` 使用。
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 在 `HKCU\SOFTWARE\Classes\AppUserModelId\<AUMID>` 注册应用标识。
///
/// 只需成功一次，之后所有通知复用；失败只 `warn`——通知会退化成
/// 「能弹但显示成 PowerShell」，不影响计时器主流程。
pub fn register_aumid() {
    let subkey = wide(&format!("SOFTWARE\\Classes\\AppUserModelId\\{AUMID}"));
    let mut key = HKEY::default();
    unsafe {
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        );
        if status.0 != 0 {
            log::warn!(
                "注册 AUMID 失败（0x{:X}），系统通知可能显示为 PowerShell",
                status.0
            );
            return;
        }
        let name = wide("DisplayName");
        let value = wide("Toktok");
        let bytes: Vec<u8> = value.iter().flat_map(|u| u.to_le_bytes()).collect();
        let set = RegSetValueExW(
            key,
            PCWSTR::from_raw(name.as_ptr()),
            0,
            REG_SZ,
            Some(&bytes),
        );
        if set.0 != 0 {
            log::warn!("写入 DisplayName 失败（0x{:X}）", set.0);
        }
        let _ = RegCloseKey(key);
    }
}
