//! 显示层 ↔ 读写层的桥。
//!
//! gpui 的 UI 是同步单线程的，读写层（`toktok-store`）是 async 的。二者只能用
//! 「派出去、回调回来」的方式衔接：UI 线程发起一次请求后立即返回，结果到达时
//! 再回到 UI 线程改状态。分层理由见 `docs/adr/ADR-0008-layered-store-toasty.md`。
//!
//! 两个坑都封在这里，调用方不必再关心：
//!
//! 1. `cx.spawn` 的 future 跑在 **gpui 的 executor** 上，不是 tokio runtime。
//!    在里面直接 await 数据库 IO 会因为「没有 reactor」panic；`Store` 的方法
//!    自己会把活派回 tokio，UI 侧 await 的只是一个完成通知。
//! 2. 结果回来时窗口可能已经关闭、实体已经释放，`update` 会返回 `Err`，吞掉即可。

use std::future::Future;

use gpui_kit::Window;
use gpui_kit::prelude::*;
use toktok_store::Store;

/// 后台跑一次存储操作，完成后在 UI 线程执行 `after`。
pub(crate) fn submit<T, R, Fut, After>(
    store: Store,
    cx: &mut Context<T>,
    work: impl FnOnce(Store) -> Fut + 'static,
    after: After,
) where
    T: 'static,
    R: 'static,
    Fut: Future<Output = toktok_core::Result<R>> + 'static,
    After: FnOnce(&mut T, toktok_core::Result<R>, &mut Context<T>) + 'static,
{
    cx.spawn(async move |this, cx| {
        let out = work(store).await;
        let _ = this.update(cx, |this, cx| after(this, out, cx));
    })
    .detach();
}

/// [`submit`] 需要窗口的版本（典型场景：拿到数据后要新建输入框实体）。
pub(crate) fn submit_in<T, R, Fut, After>(
    store: Store,
    window: &Window,
    cx: &mut Context<T>,
    work: impl FnOnce(Store) -> Fut + 'static,
    after: After,
) where
    T: 'static,
    R: 'static,
    Fut: Future<Output = toktok_core::Result<R>> + 'static,
    After: FnOnce(&mut T, toktok_core::Result<R>, &mut Window, &mut Context<T>) + 'static,
{
    cx.spawn_in(window, async move |this, cx| {
        let out = work(store).await;
        let _ = this.update_in(cx, |this, window, cx| after(this, out, window, cx));
    })
    .detach();
}
