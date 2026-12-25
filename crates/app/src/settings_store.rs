//! 应用设置的跨窗口共享实体。
//!
//! 主窗与设置窗都持有同一个 `Entity<SettingsStore>`，任何一侧 `edit()` 都会
//! 落库并 `emit` 事件，另一侧订阅后立即同步——不存在"设置里改了但主窗没变"。
//! 设计见 `docs/adr/ADR-0003-settings-storage.md`。
//!
//! 落库是异步的（读写层在 tokio 线程上），但**内存值同步生效**：先改内存、再
//! 广播、最后后台写盘。写盘失败只记日志不回滚——用户刚拨的开关不应自己弹回去。

use gpui_kit::EventEmitter;
use gpui_kit::prelude::*;
use toktok_core::AppSettings;
use toktok_core::settings::clamp_opacity;
use toktok_store::Store;

/// 设置已变更。订阅方通常只需在回调里重读 [`SettingsStore::get`]。
#[derive(Debug, Clone, Copy)]
pub struct SettingsChanged;

pub struct SettingsStore {
    store: Store,
    settings: AppSettings,
}

impl EventEmitter<SettingsChanged> for SettingsStore {}

impl SettingsStore {
    /// `initial` 由 `main` 在建窗口前同步读好——设置必须在第一帧渲染时就正确，
    /// 否则窗口会先闪一下默认值再跳到用户设置。
    pub fn new(store: Store, initial: AppSettings, _cx: &mut Context<Self>) -> Self {
        Self {
            store,
            settings: initial,
        }
    }

    pub fn get(&self) -> AppSettings {
        self.settings
    }

    /// 改设置：内存生效 → 钳制 → 广播 → 后台落库。
    ///
    /// 值没有实际变化时既不落库也不广播，避免订阅方被无意义刷新（例如拖动滑杆）。
    pub fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut AppSettings)) {
        let mut next = self.settings;
        f(&mut next);
        next.opacity = clamp_opacity(next.opacity);
        next.pomodoro = next.pomodoro.clamped();
        if next == self.settings {
            return;
        }
        self.settings = next;
        self.persist(cx);
        cx.emit(SettingsChanged);
        cx.notify();
    }

    /// 设置本身没变、但依赖它的数据变了（如标签改名/改色）时，用它通知订阅方刷新。
    pub fn notify_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SettingsChanged);
        cx.notify();
    }

    fn persist(&self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let settings = self.settings;
        cx.spawn(async move |_this, _cx| {
            if let Err(e) = store.save_settings(settings).await {
                log::error!("保存设置失败: {e}");
            }
        })
        .detach();
    }
}
