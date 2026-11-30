---
id: ADR-0006
title: 所有文档一律放 docs/，仓库根目录不放 .md / .html
status: accepted
date: 2026-11-30
updated: 2026-11-30
deciders: [vfq]
related: [ADR-0002]
---

# ADR-0006 所有文档一律放 docs/

## 背景

项目最高准则第 2 条要求「所有需求及 bugfix 均需加入到项目的 docs 对应目录」。
但在 v0.1.0 发布过程中，仓库根目录累积了四个文档：

| 文件 | 当时的理由 |
|---|---|
| `README.md` | GitHub 仓库首页自动渲染 |
| `CHANGELOG.md` | Keep a Changelog 的通行位置，`gh release create` 常用 |
| `AGENTS.md` | Claude Code / Codex 等工具默认扫描根目录 |
| `design/ui-spec.html` | 设计稿独立成目录的惯例 |

这构成对准则的实质违反：文档分散在两处，「docs 是单一事实来源」不成立，
追溯需求时要在根目录与 `docs/` 之间来回找。

## 决策

**仓库根目录不放任何 `.md` / `.html` 文件。** 全部收进 `docs/`：

| 原位置 | 新位置 | 职责 |
|---|---|---|
| `README.md` | `docs/overview.md` | 项目概览（功能表 / 架构 / 构建 / 导出格式） |
| `CHANGELOG.md` | `docs/CHANGELOG.md` | 版本变更记录 |
| `AGENTS.md` | `docs/AGENTS.md` | 代理与协作者硬约束 |
| `design/ui-spec.html` | `docs/design/ui-spec.html` | 界面规范与原型 |

`docs/README.md` 同时承担两个职责：仓库门面（项目简介 + 关键入口）+ 文档索引。

CI 的 `docs front matter` job 校验范围保持 `docs/*/*.md` 不变——根级文档
（`overview.md` / `CHANGELOG.md` / `AGENTS.md` / `README.md`）不参与 `id` / `status` 体系，
因为它们不是需求、缺陷或决策。

## 代价与缓解

### 1. GitHub 仓库首页

根目录没有 `README.md` 时，GitHub 按 `.github/README.md` → **`docs/README.md`** 顺序回退。
本项目的 `docs/README.md` 开头即为项目简介，因此首页仍能正常展示。
相对链接由 GitHub 按 `docs/` 解析，不会 404。

**不采用**「根目录留一个极简指针 README」：那仍然是文档，等于把例外固化成常态。

### 2. 代理工具自动发现 `AGENTS.md` 失效

Claude Code / Codex 默认只读仓库根的 `AGENTS.md`（或 `CLAUDE.md`）。
移入 `docs/` 后需要：

- 新会话显式指定 `docs/AGENTS.md`，或
- 在工具的个人级配置里指向该路径（如 `~/.claude/CLAUDE.md` 里 import）

**这是有意识的取舍**：准则的确定性优先于工具便利性。若将来某工具只认根目录，
应当在工具侧配置解决，而不是把文档搬回根目录。

### 3. `gh release create --notes-file`

命令里的路径改为 `docs/CHANGELOG.md`，已同步进
[release-checklist](../guides/release-checklist.md)。

## 验证

```bash
# 根目录不应有任何 .md / .html
find . -maxdepth 1 \( -name '*.md' -o -name '*.html' \) -print    # 期望：无输出

# CI 的 docs job 仍应通过
gh run watch
```

## 影响

- `docs/README.md` 索引表新增「根级文档」小节，列明四个文件与职责
- `docs/AGENTS.md` 自身新增「所有文档一律放 docs/」条款，防止下次又漂回根目录
- `crates/app/src/theme_ext.rs`、`rust-toolchain.toml`、`ADR-0002`
  中指向 `design/ui-spec.html`、`AGENTS.md` 的引用路径同步更新
