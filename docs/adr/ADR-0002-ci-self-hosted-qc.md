---
id: ADR-0002
title: CI 使用自建 runner qc，本机只做格式校验
status: accepted
date: 2026-11-26
updated: 2026-11-29
deciders: [vfq]
related: [ADR-0001]
---

# ADR-0002 CI 使用自建 runner `qc`，本机只做格式校验

## 背景

两条约束同时存在：

1. **项目是 Windows-only**：`windows` crate 的 `SetWindowPos` / `ShowWindow`、`tray-icon`、
   `gpui-pre-windows` 都是 Windows 专属；沙箱内的 `ticktick-app` 无法在 Linux 上产出可执行文件。
2. **GitHub 托管 runner 在该账户上因计费问题无法分配**，因此只能用 self-hosted runner。

`qc-4c4g` 是一台国内腾讯云 Linux 主机（4C4G），已用于其他仓库的重编译任务。
它**不能**构建本项目的 app/plugin，但完全能跑与平台无关的部分。

## 决策

### 1. CI 只跑可跨平台部分

`.github/workflows/ci.yml` 四个 job，全部 `runs-on: [self-hosted, qc]`：

| job | 命令 | 作用 |
|---|---|---|
| `fmt` | `cargo fmt --all -- --check` | 格式门禁（唯一在本机也能跑的一项） |
| `clippy (core)` | `cargo clippy -p ticktick-core --all-targets --locked -- -D warnings` | core 的静态检查 |
| `test (core)` | `cargo test -p ticktick-core --locked` | core 的行为验证 |
| `docs` | 校验 `docs/**/*.md` 的 front matter 四字段 | 强制文档规范落地 |

选择 `ticktick-core` 而非 `--workspace`，是因为 app/plugin 依赖 `gpui-kit`，
其平台后端在 Linux 上虽然能编译，但我们的业务代码里 `RawWindowHandle::Win32` 等
分支会被 `cfg` 掉，产出的是"能编译但不代表 Windows 结果"的假信号——比不跑更糟。

### 2. Windows 侧用独立的手动 workflow

`.github/workflows/windows-check.yml`，`on: workflow_dispatch`，`runs-on: windows-latest`。
不进入 PR 门禁，仅在需要时手动触发，拿到 app/plugin 的真实编译结果。

若托管 runner 仍不可分配，退化路径是**阶段验收时由人工在本机跑一次 `cargo check`**
（只 Check、不产出二进制、不跑 release），这是唯一能证明代码可编译的途径。

### 3. 本机只允许 `cargo fmt`

[docs/AGENTS.md](../AGENTS.md) 明文规定：

- ✅ `cargo fmt --all` / `--check`
- ⚠️ `cargo check` —— 仅阶段验收，人工触发一次
- ⚠️ `cargo build --release` —— 仅打发布包，人工触发（见下方修订）
- ❌ `cargo build`（debug）/ `run` / `test` / `clippy`

第二条理由与技术洁癖无关：本项目 `target/` 上**并发运行两个 cargo 进程会互锁 `.o` 文件**，
Windows 报「拒绝访问 (os error 5)」，导致构建莫名失败。此坑已在开发中实际踩到一次。

## 修订（2026-11-29）：发布构建落回本机

`windows-check.yml` 依赖的 GitHub 托管 runner 在该账户上始终无法分配（计费原因），
意味着 CI 侧**没有任何路径能产出 Windows 二进制**。发布包因此改为在本机构建：

```bash
cargo build --release -p ticktick-app   # → target/release/ticktick.exe
```

这不是对「编译走 CI」原则的放弃，而是承认边界：**CI 负责正确性（fmt / clippy / test），
本机负责 Windows 产物**。二者的重叠区（core）仍由 CI 单点把关，本机不跑 core 的 test/clippy。

配套约束：

- 本机 release 构建前必须先确认 CI 全绿，不得在 CI 红的提交上出包。
- `[profile.release]` 固定为 `thin` LTO + `codegen-units=1` + `strip=symbols`，
  `panic` 保持 `unwind`（gpui 窗口回调外层有 `catch_unwind`）。
- 同一时刻只允许一个 cargo 进程，构建期间不并发跑 `check`/`fmt`。


## 后果

**正面**
- 本地与 CI 结果单一来源，避免"本机能跑、CI 挂"。
- 格式门禁零成本，且能拦住绝大多数低级合并冲突。
- 文档规范由 CI 强制，不依赖人的自觉。

**负面 / 风险**
- **app/plugin 存在验证盲区**：CI 不覆盖，只能靠阶段验收的 `cargo check` + 真机点验。
  缓解：所有改动只使用"仓库中已出现过的 API"或已在 ADR/REQ 中核实并标注行号的 API。
- runner 是单点：qc-4c4g 掉线则 CI 全部 queued。
- 公开仓库 + self-hosted 有安全风险：fork PR 可在你的机器上执行任意代码。

## 安全加固（必须保留）

1. 每个 job 加 `if`：`github.event_name != 'pull_request' || head.repo.full_name == github.repository`，拒绝 fork PR。
2. 不使用 `pull_request_target`。
3. `permissions: contents: read`；`checkout` 带 `persist-credentials: false`。
4. runner 跑在专用低权用户下，不放任何 secret / deploy key。
5. `CARGO_TARGET_DIR` 按 job 分目录，避免同机并发锁。
6. 仓库设置开启「Require approval for all outside collaborators」。

## 验收记录（2026-11-26）

| 项 | 结果 |
|---|---|
| runner | `qc-ticktick`（`/opt/actions-runner-ticktick`，服务 `actions.runner.vfq-ticktick-lite.qc-ticktick.service`），标签 `self-hosted, Linux, X64, qc` |
| 工具链 | 主机预装 `1.100.0`（含 rustfmt/clippy），与 `rust-toolchain.toml` 一致，CI 无需现下载 |
| 首次全绿 | run `45834088910`，`fmt` / `clippy (core)` / `test (core)` / `docs front matter` 四 job 全部 success |
| 安全加固 | `default_workflow_permissions=read`、`can_approve_pull_request_reviews=false`、`fork-pr-contributor-approval=all_external_contributors` 已通过 API 落实 |
| 远端协议 | 本机到 `github.com:22` 被网络阻断，remote 使用 **HTTPS**（`gh auth setup-git` 提供凭据），不要再改回 SSH |

首轮 clippy 共暴露 4 处告警（3 处预判 + 1 处 1.100 新增 `cloned_ref_to_slice_refs`），
修复记录见 [ci-and-runner 指南](../guides/ci-and-runner.md)。

> 注：`windows-check.yml` 仍指向 `windows-latest`。该账户托管 runner 是否可用尚未验证，
> 若不可用则按本文第 2 节的退化路径处理（阶段验收本机 `cargo check`）。
