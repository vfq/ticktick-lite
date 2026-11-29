---
id: GUIDE-0001
title: 构建与运行
status: active
updated: 2026-11-29
---

# 构建与运行

## 前置条件

- **Windows 10/11**（本项目仅支持 Windows：`windows` crate、`tray-icon`、`gpui-pre-windows` 均为平台专属）
- **Visual Studio Build Tools**，勾选 "Desktop development with C++" + Windows SDK
  （`rusqlite` 的 `bundled` 特性需要 C 编译器编译 SQLite）
- Rust 工具链由 `rust-toolchain.toml` 自动锁定为 **1.100**，并自动安装 `rustfmt`

## 本机允许的命令

本机**只做格式校验**，理由见 [ADR-0002](../adr/ADR-0002-ci-self-hosted-qc.md)。

```bash
cargo fmt --all              # 格式化（提交前必做）
cargo fmt --all -- --check   # 检查是否已格式化（CI 同款）
```

编译与测试一律走 GitHub Actions，本机不跑 `cargo build` / `test` / `clippy`。

**例外一（阶段验收）**：允许人工执行一次 Check。只 Check、不产出二进制——跳过 codegen 与链接，快且不占磁盘：

```bash
cargo check --workspace --all-targets                 # 默认特性（含番茄钟插件）
cargo check -p ticktick-app --no-default-features     # 关掉 pomodoro feature 的 cfg 分支
```

第二条不能省：插件是用 `#[cfg(feature = "pomodoro")]` 装配的，关掉特性后
`RootView` 的字段、标题栏入口、`sync_pomodoro_config` 都会走另一套分支，
CI（只跑 core）永远覆盖不到。历史上这里最容易留下 `unused_mut` 之类的告警。

**例外二（打发布包）**：出可分发二进制时允许在本机执行（见下一节）。

## 本机打发布包

```bash
cargo build --release -p ticktick-app
# 产物：target/release/ticktick.exe（单文件，运行时不需要任何附带 DLL）
```

发布 profile 定义在根 `Cargo.toml`：

| 选项 | 取值 | 理由 |
|---|---|---|
| `lto` | `thin` | 体积收益接近 fat，编译时间约为 1/3。fat LTO 在低配机上链接阶段容易 OOM |
| `codegen-units` | `1` | 单 CGU 让跨模块内联更彻底 |
| `strip` | `symbols` | 去掉调试符号，exe 明显变小；堆栈里仍有函数名 |
| `panic` | 默认 `unwind` | **不要改 `abort`**：gpui 在窗口回调外层有 `catch_unwind`，abort 会把单个回调的 panic 升级成整个进程退出 |

首次全量约 20–40 分钟，之后增量 1–3 分钟。`target/` 只保留一份，切换 debug/release 会各占一份
（全量后 `target/` 约 4–6 GB）。

自检：

```bash
ls -lh target/release/ticktick.exe
./target/release/ticktick.exe        # 应正常出窗，无控制台报错
```

## 通过 CI 获取构建产物（可选）

1. 推送后打开仓库的 Actions 页面，确认 `CI` workflow 通过。
2. 需要 Windows 二进制时，手动触发 `windows-check` workflow：
   ```bash
   gh workflow run windows-check.yml -f full_build=true
   gh run watch
   ```
3. 构建产物从该 run 的 Artifacts 下载。

> 本账户的 GitHub 托管 runner 因计费无法分配，`windows-check` 会一直 queued，
> **因此发布包以「本机打发布包」为主路径**，这条 CI 路径保留给将来接入
> Windows self-hosted runner 时使用。不要在发版时依赖它。

## 数据文件位置

```
%APPDATA%\ticktick-lite\TickTickLite\data\data.db
```

- 使用 WAL 模式，因此同目录会有 `data.db-wal` / `data.db-shm`，三者需一起备份
- 该目录已加入 `.gitignore`，不要提交
- schema 版本记录在 `schema_meta` 表，启动时自动迁移

## 常见问题

**Q: `cargo fmt` 报 `'cargo-fmt.exe' is not installed`**
A: `rust-toolchain.toml` 已声明 `components = ["rustfmt"]`，执行任意 `cargo` 命令时会自动安装。
若仍未装，手动执行 `rustup component add rustfmt`。

**Q: 编译报「拒绝访问 (os error 5)」**
A: 有另一个 cargo 进程正在使用同一个 `target/`。关掉它再重试。
**同一时刻只允许一个 cargo 进程**，这是本项目的硬约束。

**Q: 首次编译很慢**
A: `gpui-kit` 的依赖链（`gpui-pre` + Windows 图形栈）首次编译约 10–45 分钟，属正常。
CI 上用 `CARGO_TARGET_DIR` 固定缓存目录复用增量。
