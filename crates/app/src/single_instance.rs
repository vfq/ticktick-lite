//! 单实例保护：第二个进程不再自建窗口，而是把已有窗口叫到前台后退出。
//!
//! 没有这层保护时，用户点 ✕ 后再双击 exe，会起第二个进程、第二个托盘图标；
//! 旧窗口还藏在托盘里，观感就是「关不掉、越点越多」（BUG-0010）。
//!
//! 做法是一个命名互斥体 + 激活已有窗口：
//! - `Local\` 前缀 = 当前登录会话内唯一，多用户同时登录互不干扰
//! - 互斥体句柄要活到进程结束，存进 `OnceLock`

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    BOOL, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, RECT,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, SW_SHOW, SetForegroundWindow, ShowWindow,
};

/// gpui 的 Windows 窗口类名（实测 `Zed::Window`），用来在别人的进程里找主窗。
const WINDOW_CLASS: &str = "Zed::Window";
const MUTEX_NAME: &str = "Local\\Toktok-SingleInstance";

/// 互斥体句柄。`HANDLE` 是裸指针、不实现 `Send`/`Sync`，这里存成 `isize` 兜住——
/// 反正进程退出前不会释放。
struct MutexGuard(isize);

impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(HANDLE(self.0 as *mut c_void));
        }
    }
}

static MUTEX: OnceLock<MutexGuard> = OnceLock::new();

/// 尝试成为唯一实例。
///
/// 返回 `true` 表示**已经有一个实例在跑**，本进程应当尽快退出；
/// 返回 `false` 表示互斥体拿到了，正常启动。
pub fn already_running() -> bool {
    let name: Vec<u16> = MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(None, false, windows::core::PCWSTR(name.as_ptr())) };
    let Ok(handle) = handle else {
        // 建不出互斥体就当作没有别的实例：宁可多开，也不要把用户挡在门外
        log::warn!("创建单实例互斥体失败，按多实例继续");
        return false;
    };
    let dup = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _ = MUTEX.set(MutexGuard(handle.0 as isize));
    dup
}

/// 把已有实例的主窗叫出来：显示 + 置前。
///
/// 不按 pid 过滤——启动时本进程还没有窗口，枚举到的 `Zed::Window` 必然属于前一个实例。
/// 同一进程可能有多个同 class 窗口（主窗 + 设置窗），取面积最大的那个。
pub fn activate_existing() {
    let mut best: (i64, isize) = (0, 0);

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class);
            let best = &mut *(lparam.0 as *mut (i64, isize));
            if len > 0 && String::from_utf16_lossy(&class[..len as usize]) == WINDOW_CLASS {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    let area = (rect.right - rect.left) as i64 * (rect.bottom - rect.top) as i64;
                    if area > best.0 {
                        *best = (area, hwnd.0 as isize);
                    }
                }
            }
            BOOL(1)
        }
    }

    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut best as *mut _ as isize));
        if best.1 != 0 {
            let hwnd = HWND(best.1 as *mut c_void);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            // 让前台切换落到系统里再退出，否则新进程消失得太快会闪一下
            std::thread::sleep(std::time::Duration::from_millis(120));
        } else {
            log::warn!("检测到已有实例，但没找到它的窗口（可能正在启动）");
        }
    }
}
