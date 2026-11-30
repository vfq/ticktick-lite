# AGENTS.md

本文件是**给自动化代理与协作者的硬约束**，优先级高于个人习惯。

## 1. 本机只做格式校验

- ✅ 允许：`cargo fmt --all`、`cargo fmt --all -- --check`
- ⚠️ 受限：`cargo check` —— **仅在阶段验收时执行一次**，由人工确认，不产出二进制
- ⚠️ 受限：`cargo test -p toktok-store` —— 同样只在阶段验收时执行。理由：读写层的三类
  失败（`Runtime` 在 async 上下文里 drop、`Store::open` 的 `block_on`、`in_list` 的所有权）
  `cargo check` 全都发现不了，只能真跑一次临时库；但每次都要跑全量仍是 CI 的职责
- ⚠️ 受限：`cargo build -p toktok-app`（debug）—— **仅在用户明确要求"本机 debug 编译验收"时执行**，
  用于真机点验图标、DPI、主题、弹窗这类 CI 看不出来的东西；日常编译仍以 CI 为准
- ⚠️ 受限：`cargo build --release -p toktok-app` —— **仅打发布包时执行**，由人工确认；
  CI 侧没有可用 Windows runner，发布二进制只能本机出（`windows-check.yml` 的托管 runner 长挂 queued）
- ❌ 禁止：`cargo run`、`cargo clippy`（这些一律走 CI）

理由见 [ADR-0002](adr/ADR-0002-ci-self-hosted-qc.md)。动机有两条：
1. 保持本地与 CI 的结果一致，避免"本机能跑、CI 挂"；
2. 本项目 `target/` 上的 cargo 并发会互相锁死 `.o` 文件（Windows 报「拒绝访问 os error 5」），
   所以同一时刻只允许一个 cargo 进程。

发布构建前必须确认 CI 全绿——本机出包不等于跳过 CI 的正确性门禁。

## 2. 改动必须同时落文档

提交前逐项确认：

| 你做了什么 | 必须提交 |
|---|---|
| 新增功能 / 改变已有行为 | `docs/requirements/REQ-xxxx-*.md` |
| 修复缺陷 | `docs/bugs/BUG-xxxx-*.md`（含「根因」「回归测试」） |
| 新增依赖 / 跨模块技术选型 | `docs/adr/ADR-xxxx-*.md` |
| 以上任意一项 | `docs/README.md` 索引表对应行 + 文档 `updated` 字段 |

文档骨架见 [README.md](README.md)。CI 的 `docs` job 会校验 front matter 的四字段。

**所有文档一律放 `docs/`，仓库根目录不放任何 `.md` / `.html`。**
本文件即因此从根目录移入此处（见 [ADR-0006](adr/ADR-0006-docs-only-in-docs.md)）。
副作用：Claude Code / Codex 等工具默认只自动发现根目录的 `AGENTS.md`，
新会话需要显式指明 `docs/AGENTS.md`，或把本文件路径写进工具配置。

## 3. 提交规范

- 分支：`main` 受保护，一律走 PR
- 标题：`feat(tags): ...` / `fix(titlebar): ...` / `chore(ci): ...`
- 正文第一行引用文档 id，例如 `Refs: BUG-0001`

## 4. 依赖与版本

- **依赖只在根 `Cargo.toml` 的 `[workspace.dependencies]` 声明**，子 crate 一律
  `xxx.workspace = true`，不得出现版本号字符串（见 [ADR-0007](adr/ADR-0007-workspace-dependencies.md)）。
  唯一例外是 `optional`：Cargo 不允许在 workspace 层声明，须写在使用的 crate 里。
- `gpui-kit` 与 `notify-rust` 使用**精确版本**（`=0.8.1` / `=4.18.2`）。
  `gpui-kit` 的 caret 范围会在次版本引入 `gpui-pre` 升级，属于破坏性变更。
  注意 `=4.18` 是错的——`=` 精确匹配，`=4.18` 不匹配 `4.18.2`。
- 升级 `gpui-kit` 必须：跑一次 `windows-check` workflow + 真机点验 + 写 ADR。

## 5. 平台事实（易踩坑，已核实）

- `window.start_window_move()` 在 Windows 是**空实现**，窗口拖动只能用 `window_control_area(WindowControlArea::Drag)`。
- `WindowKind::Normal` 在 Windows **没有** `WS_CAPTION`，`appears_transparent: false` 不等于"原生标题栏"。自绘标题栏是唯一可行做法。
- `WindowKind::AnchoredPopup` 在 Windows 直接返回不支持，任何下拉都必须走窗内联展开。
- 拖动区（`window_control_area`）会吞掉子元素的点击，按钮必须放在拖动区**外**。
