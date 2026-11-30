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
| 读写层 | `crates/store` | `Db` 生命周期、tokio runtime、命令循环、全部查询实现 | `core` + `toasty` + `tokio` |
| 模型层 | `crates/core` | `#[derive(Model)]` 定义、纯业务规则（排序键、标签颜色派生、导出 DTO） | `toasty`（仅宏与类型），无 IO |

### 读写层的形状

`Store` 持有后台线程 + tokio runtime + 独占的 `Db`；对外只暴露 async 方法，
内部把每次调用变成一条 `Command` 投进 channel，用 `oneshot` 取回结果：

```rust
pub struct Store { tx: UnboundedSender<Command> }

impl Store {
    /// 起后台线程；runtime 与 Db 都留在那条线程里，UI 线程永不接触 Db
    pub fn spawn(db_path: PathBuf) -> Result<Self>;

    pub async fn list_tasks(&self, filter: TaskFilter) -> Result<Vec<Task>> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Command::ListTasks { filter, reply })?;
        rx.await?
    }
}
```

后台线程里：

```rust
runtime.block_on(async move {
    let mut db = Db::builder().models(models!(..)).connect(url).await?;
    MIGRATIONS.apply(&db).await?;
    while let Some(cmd) = rx.recv().await {
        match cmd {
            Command::ListTasks { filter, reply } => { let _ = reply.send(query(&mut db, filter).await); }
            ..
        }
    }
})
```

### 显示层的形状

UI 回调只做两件事：发命令、把结果写回自身状态。

```rust
let store = self.store.clone();
cx.spawn(async move |this, cx| {
    let tasks = store.list_tasks(filter).await;
    this.update(cx, |view, cx| {
        view.tasks = tasks.unwrap_or_default();
        cx.notify();
    });
}).detach();
```

`cx.spawn` 的 future 跑在 gpui 的 foreground executor 上，await 期间不阻塞渲染线程，
回执到达后回到 UI 线程更新——这是 gpui 官方支持的模式，不需要额外线程同步原语。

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

- 新增 `crates/store`；`crates/core` 去掉 `db.rs` 的连接管理，只留 Model 与规则
- `rusqlite` 从直接依赖降为 toasty 的传递依赖（0.32 → 0.40，由 toasty 决定）
- 现有 17 个集成测试改为 `#[tokio::test]`，直接对 `Store` 断言，不需要 gpui
- 导出逻辑留在 core（纯数据变换），由显示层调用后写文件
