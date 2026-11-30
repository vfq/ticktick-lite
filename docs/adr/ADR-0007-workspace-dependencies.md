---
id: ADR-0007
title: 依赖版本与特性统一在根 Cargo.toml 的 workspace.dependencies 中管理
status: accepted
date: 2026-11-30
updated: 2026-11-30
deciders: [vfq]
related: [ADR-0001]
---

# ADR-0007 依赖统一在 workspace 层管理

## 背景

项目由三个 crate 组成（`crates/core`、`crates/app`、`plugins/pomodoro`）。
根 `Cargo.toml` 虽有 `[workspace.dependencies]`，但只覆盖了一部分，其余仍在子 crate 里硬编码：

| 依赖 | 出现位置 | 当时写法 |
|---|---|---|
| `log` | core / app / pomodoro | 三处各写 `"0.4"` |
| `gpui-kit` | app / pomodoro | 两处各写 `"0.8.1"` |
| `tempfile` | core（dev） | `"3"` |
| `directories` / `rfd` / `tray-icon` / `raw-window-handle` / `windows` / `env_logger` | app | 各自硬编码 |
| `notify-rust` | pomodoro | `"4"` |

后果有两个：

1. **版本漂移**：同一依赖在不同 crate 里可以写成不同约束，Cargo 会解析出多个版本，
   或在不该升级时悄悄升级。`gpui-kit` 尤其危险——它的 caret 范围会在次版本引入
   `gpui-pre` 升级，属破坏性变更。
2. **升级要改多处**：改一次版本得在 2~3 个文件里同步，漏一处就产生双版本树。

## 决策

**所有依赖的版本、特性、平台开关只在根 `Cargo.toml` 的 `[workspace.dependencies]` 声明。**
子 crate 一律用 `xxx.workspace = true`，不再出现任何版本号字符串。

根文件按用途分组（内部 crate / 数据序列化 / 错误日志 / GUI 平台 / 插件 / 测试），
每组带注释说明为什么选它或为什么锁版本。

### 例外：`optional`

Cargo 不允许在 `[workspace.dependencies]` 里声明 `optional`（它属于「使用方式」而非「依赖定义」）。
因此 `ticktick-plugin-pomodoro` 的 optional 标记留在使用的 crate 里：

```toml
# crates/app/Cargo.toml
ticktick-plugin-pomodoro = { workspace = true, optional = true }
```

`features` 则支持两层叠加：workspace 声明的 features 自动继承，使用处可再追加。

### 顺带修正精确版本

`docs/AGENTS.md §4` 一直写着「`gpui-kit` 与 `notify-rust` 使用精确版本（`=0.8.1` / `=4.18`）」，
但实现里是 caret 范围（`"0.8.1"` / `"4"`）——文档与代码不一致。本次统一时对齐：

```toml
gpui-kit = "=0.8.1"
notify-rust = "=4.18.2"
```

注意 `=4.18` 是**错**的写法：`=` 是精确匹配，`=4.18` 只匹配 `4.18.0`，不匹配锁文件里的
`4.18.2`。AGENTS.md 中的 `=4.18` 一并改为 `=4.18.2`。

## 验证

`Cargo.lock` **字节级未变**，两条 check 通过：

```bash
cargo check --workspace --all-targets              # 4m41s，0 error 0 warning
cargo check -p ticktick-app --no-default-features  # 1m46s，0 error 0 warning
git diff --stat Cargo.lock                         # 无输出
```

lock 不变是关键证据：这次是纯粹的**声明位置重构**，解析结果与之前完全一致，
连把 caret 收紧成精确版本都没有触发重新解析（因为锁文件里本来就是那两个版本）。

## 代价

单 crate 脱离 workspace 独立构建会失去版本信息（`workspace = true` 无法解析）。
本项目是应用而非对外发布的库，没有「单独把某个 crate 拿出去用」的场景，可接受。

## 影响

- 根 `Cargo.toml`：`[workspace.dependencies]` 补全至 18 项，分 6 组带注释
- 三个子 crate 的 `Cargo.toml`：全部改为 `.workspace = true`，仅保留 `optional` 与 feature 定义
- `docs/AGENTS.md §4`：新增「依赖只在根声明」硬约束，修正 `=4.18` → `=4.18.2`
- `docs/overview.md`：依赖策略一句同步为 `=0.8.1`
