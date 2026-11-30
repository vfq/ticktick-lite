---
id: ADR-0008
title: 显示层与读写层分离，读写层用 toasty + 独立 tokio runtime
status: accepted
date: 2026-11-30
updated: 2026-11-30
deciders: [vfq]
related: [REQ-0004, ADR-0003]
---

# ADR-0008 显示层 / 读写层分离

## 背景

需求要求「所有 SQLite 操作改用 toasty ORM，不直接写 SQL」。实测 toasty 0.11 有两个硬性质：

1. **全部 async**——`create!().exec(&mut db).await`、`Task::get_by_id(&mut db, &id).await`；
2. **需要 `&mut Db`**（独占），不是 `&Db`。

而 gpui 的 UI 线程是**同步、单线程**的：渲染与事件回调都不能 `.await`。
如果直接在 UI 回调里 `block_on`，界面会冻结；如果给 `Db` 套 `Mutex` 再在 UI 线程 await，
仍然要在这条线程上驱动 async，等于把 runtime 塞进渲染线程。

## 决策

**按职责切成三层，层间只通过消息与类型交互，不共享连接。**

| 层 | crate | 职责 | 依赖 |
|---|---|---|---|
| 显示层 | `crates/app` | gpui 视图、交互、订阅 | `core`（类型）+ `store`（接口） |
| 读写层 | `crates/store` | `Db` 生命周期、tokio runtime、`#[derive(Model)]` 实体、全部查询实现 | `core` + `toasty` + `tokio` |
| 模型层 | `crates/core` | 领域类型、纯业务规则（排序键、标签颜色派生、设置解析、导出 DTO） | 无 IO、无 toasty、无 gpui |

实体定义（`#[derive(Model)]`）留在读写层而不是模型层：`toasty` 的宏会引入
`Deferred` 之类的字段类型，把它们带进 core 会让「纯领域类型」这层名不副实。
读取时由 store 把实体转成 core 的 `Task` / `Vault` / `Tag`，toasty 的类型不出 `crates/store`。

### 读写层的形状

`Store` 持有 tokio runtime 与独占的 `Db`（`Arc<Mutex<Db>>`，锁保证「同一时刻只有一个
`&mut Db`」），对外只暴露 async 方法，内部把每次调用 `spawn` 到自己的 runtime：

```rust
#[derive(Clone)]
pub struct Store {
    rt: Handle,
    db: Arc<Mutex<Db>>,
    _runtime: Arc<RuntimeGuard>,   // 见下文「踩坑 2」
}

impl Store {
    async fn run<T, F, Fut>(&self, f: F) -> Result<T>
    where F: FnOnce(Arc<Mutex<Db>>) -> Fut + Send + 'static { .. }

    pub async fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<Task>> {
        self.run(move |db| async move {
            let mut db = db.lock().await;
            repo::list_tasks(&mut db, &filter).await
        })
        .await
    }
}
```

**为什么不是命令通道 + 常驻线程**：初稿设计的是「一条 `Command` 进 mpsc + `oneshot` 取回执」，
实施时确认 `Db: Send + Sync` 且 `Mutex<Db>` 已足够表达独占语义，通道只会多一条线程、
一个 20 多分支的 `enum Command` 和一层手写分发，收益为零。`rt.spawn` 本身就是那个「投递」动作。

### 显示层的形状

UI 回调只做两件事：发起请求、把结果写回自身状态。两个动作收在 `crates/app/src/bridge.rs`：

```rust
pub(crate) fn submit<T, R, Fut, After>(store, cx, work, after) {
    cx.spawn(async move |this, cx| {
        let out = work(store).await;
        let _ = this.update(cx, |this, cx| after(this, out, cx));
    })
    .detach();
}
```

`cx.spawn` 的 future 跑在 gpui 的 foreground executor 上，await 期间不阻塞渲染线程，
回执到达后回到 UI 线程更新——这是 gpui 官方支持的模式，不需要额外线程同步原语。
`update` 返回 `Err` 表示窗口已关、实体已释放，直接吞掉。

读取侧额外做了一件事：**一次取回整份视图快照**（`Store::load_snapshot`），
清单 / 标签 / 计数 / 任务 / 专注统计六个查询放在同一次 `run` 里，只锁一次 `Db`、只跨线程一次。
UI 每次重载只有一个 await，也就不会出现「清单已换、任务还是旧的」这种半新半旧的渲染。
并发保护用代数（`data_gen`）：快照回来时代数已变说明期间发起过更新的刷新，直接丢弃。

## 实测依据

在 `E:\tmp\toasty-spike`（独立工程，不污染仓库）跑通并记录：

| 验证项 | 结果 |
|---|---|
| `toasty::Db: Send + Sync` | ✓ 可以跨线程持有 |
| String 主键（UUID v7 字符串） | ✓ 建表与读写正常 |
| 一对多（`#[has_many]` + `#[belongs_to]`） | ✓ 嵌套创建可用 |
| 多字段排序 + limit | ✓ `order_by((a.desc(), b.asc())).limit(2)` |
| `Option<T>` 的 `is_none()` | ✓ |
| 事务 | ✓ `db.transaction().await` |
| 级联删除 | ✓ 删 vault 后 tasks 归零 |
| **中间表（多对多）** | **✗ 删 task 后 `task_tags` 残留**，必须显式删 |
| 唯一约束冲突 | 返回 `UNIQUE constraint failed: tags.name: Error code 2067`，需在 store 层映射成 `Error::Conflict` |

## 实施中踩到的三个坑

以下三条都是实施阶段才发现、且都会在真机上直接炸掉的问题，记在此处避免重犯。

**1. `in_list` 只接受 `Vec<T>`，不接受 `&Vec<T>`。**
`Path::in_list(rhs: impl IntoExpr<List<U>>)`，而 `IntoExpr<List<T>>` 只对 `Vec<U>` 实现。
传 `&vec` 报 `the trait bound &Vec<String>: IntoExpr<List<String>> is not satisfied`。
标签过滤、级联删除的 id 集合都要**交出所有权**（必要时 `clone()`）。

**2. `Runtime` 不能在异步上下文里 drop。**
`Runtime` 的析构会阻塞等待 worker 退出，在 `#[tokio::test]` 或任何 async 上下文里
直接 panic：`Cannot drop a runtime in a context where blocking is not allowed`。
`Store` 内部用 `RuntimeGuard` 包一层，`Drop` 时调 `shutdown_background()`——不等待、不阻塞。

**3. `Store::open` 不能在异步上下文里调用。**
它内部 `Runtime::block_on` 跑迁移，在 async 上下文里同样 panic。
因此提供 `Store::open_async`（用 `handle.spawn(...).await` 代替 `block_on`）给测试与嵌入方；
`open` 只留给 `main`——那时窗口还没建，阻塞是安全的。

## 代价

1. **读写层接口全部变成 async**：`repo.rs` 的 624 行同步函数要重写，UI 侧约 20 处调用点
   要改成 `cx.spawn`。这是本次重构的主要工作量。
2. **多一层间接**：一次点击 = 一条消息 + 一次 oneshot，比直接函数调用多几微秒，
   相对于 SQLite 的一次查询可以忽略。
3. **不再能用 `&Connection` 临时开多个连接**：所有访问收敛到单一 `Db`，
   SQLite 的写入本来就是串行的，反而避免了 WAL 下的写冲突。

## 不采用的方案

| 方案 | 否决理由 |
|---|---|
| UI 线程 `block_on` 每次查询 | 冻结界面；gpui 的渲染与事件在同一线程 |
| `Mutex<Db>` + UI 线程 await | 仍需在渲染线程驱动 async，且持锁跨 await 容易死锁 |
| 保留 rusqlite 手写 SQL，只把 toasty 当门面 | 违反「不直接写 SQL」的需求 |
| 每个查询开一个 runtime | 每次建 runtime 的开销远大于查询本身，且 Db 无法复用 |

## 影响

- 新增 `crates/store`；`crates/core` 删掉 `db.rs` / `repo.rs`，只留 Model、设置与导出规则
- `rusqlite` 从 `[workspace.dependencies]` 中移除（toasty 的 SQLite 驱动自带，版本由 toasty 决定）
- 原 `core/tests/core_flow.rs`（17 个直连 rusqlite 的用例）替换为 `store/tests/store_flow.rs`
  的 9 个 `#[tokio::test]` 用例：粒度更粗但覆盖同一组行为（CRUD / OR 过滤 / 级联 / 冲突 / 导出 / 快照）
- 导出逻辑留在 core（纯数据变换），由显示层拿到 `ExportFile` 后自行写文件
- 插件也随之依赖 `toktok-store`：番茄钟记录同样经读写层落库，插件不再自己连库
