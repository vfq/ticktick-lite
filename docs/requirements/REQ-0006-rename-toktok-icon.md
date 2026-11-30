---
id: REQ-0006
title: 应用更名为 Toktok，并补齐品牌图标与 exe 资源
status: implemented
updated: 2026-11-30
---

# REQ-0006 更名为 Toktok + 品牌图标

## 1. 背景

产品名 `ticktick-lite` / 「滴答 Lite」既冗长又与原产品 TickTick 强绑定，
对外分发时容易混淆。更名为 **Toktok**（钟表滴答声的拟声），短、可发音、与待办的时间属性相关。

同时 v0.1.0 的 exe **没有图标与版本资源**：任务管理器里是默认图标，
`FileVersion` 为空，资源管理器显示为通用可执行文件。这是发布包的硬伤。

## 2. 范围（已与决策者确认）

**只改应用内标识，仓库与本地目录保持不变。**

| 项 | 改 | 不改 |
|---|---|---|
| 包名 / 二进制 / AUMID / 数据目录 / 导出字段 / 界面文案 | ✓ | |
| GitHub 仓库名 `vfq/ticktick-lite` | | ✓ 保持，避免旧链接失效 |
| 本地工作目录 `E:/projects/ticktick-lite` | | ✓ 保持 |

旧数据库**完全不处理**：不检测、不备份、不提示。新版本使用新的数据目录，
v0.1.0 的数据留在原位，需要时手工导出。

## 3. 标识映射

| 位置 | 原值 | 新值 |
|---|---|---|
| crate 名 | `ticktick-core` / `ticktick-app` / `ticktick-plugin-pomodoro` | `toktok-core` / `toktok-app` / `toktok-plugin-pomodoro` |
| 二进制 | `ticktick.exe` | `toktok.exe` |
| AUMID | `vfq.TickTickLite.Desktop` | `vfq.Toktok.Desktop` |
| 数据目录 | `%APPDATA%\ticktick-lite\TickTickLite\data\data.db` | `%APPDATA%\toktok\Toktok\data\data.db` |
| 兜底库文件名 | `ticktick-data.db` | `toktok-data.db` |
| 导出 `app` 字段 | `"ticktick-lite"` | `"toktok"` |
| 导出 `format_version` | `2` | `3` |
| 导出默认文件名 | `ticktick-<vault>-已完成.json` | `toktok-<vault>-已完成.json` |
| 通知应用名 / 托盘提示 / 标题栏 | 滴答 Lite | Toktok |

`format_version` 升到 3 的理由：`app` 字段变了，消费方（若有）需要能区分来源。
结构未变，仍是 `tags: [{name, color}]`。

## 4. 图标

### 4.1 设计

| 元素 | 说明 |
|---|---|
| 底 | 256×256 圆角方形（rx=60），蓝色对角渐变 `#5FA8FF → #2F6FE4 → #1B47C4` |
| 主体 | 白色对勾，笔画 28，圆头圆角 —— 直接表达「完成」 |
| 右上 | 橙色圆点 `#FFB020`，r=18 —— 代表计时/提醒，与番茄钟呼应 |

**尺寸分级**：16 / 24 px 使用简化版（去掉橙点、对勾笔画加粗到 34），
避免小尺寸下两个元素糊成一团；32 px 以上用完整版。

### 4.2 产出

`crates/app/assets/`：

| 文件 | 用途 |
|---|---|
| `icon.svg` | 矢量源文件，改配色/形状从这里改 |
| `icon-16/24/32/48/64/128/256.png` | 分尺寸位图，RGBA |
| `toktok.ico` | 7 个尺寸打包（PNG 内嵌格式），供 exe 资源与资源管理器 |
| `icon-32.png` | 托盘图标（`include_bytes!` 内嵌） |

### 4.3 嵌入

`crates/app/build.rs`（`winresource`）：

- `set_icon("assets/toktok.ico")` → 任务栏 / 资源管理器 / Alt+Tab 图标
- `set("ProductName"/"FileDescription"/"FileVersion"/"ProductVersion")` → 属性页不再空白
- `set_manifest(...)` → **PerMonitorV2 DPI 感知**，解决 125%/150% 缩放下界面发虚
- 仅在 `CARGO_CFG_TARGET_OS == "windows"` 时执行，Linux CI 不受影响
- 资源嵌入失败只打 `cargo:warning`，不让构建挂掉

托盘图标走 `png` crate 解码 `icon-32.png` 后交给 `tray_icon::Icon::from_rgba`，
替换原先「代码画红点」的实现。

## 5. 验收标准

- [x] AC-1 全仓 `grep -rn "ticktick\|TickTick\|滴答" crates plugins Cargo.toml` 无命中
- [x] AC-2 `cargo check --workspace --all-targets` 通过，`Cargo.lock` 中包名为 `toktok-*`
- [ ] AC-3 资源管理器与任务栏显示新图标（需 `cargo build --release` 后肉眼确认）
- [ ] AC-4 exe 属性页显示 `FileDescription = Toktok — 桌面待办`、`FileVersion = 0.2.0`
- [ ] AC-5 托盘图标为新图标，不再是红点
- [ ] AC-6 通知弹窗应用名为 Toktok（AUMID 已换，需真机确认注册表生效）
- [ ] AC-7 125% 缩放下界面清晰（PerMonitorV2 生效）
- [x] AC-8 导出 JSON 的 `app == "toktok"`、`format_version == 3`

## 6. 验证

- 自动：CI `fmt` / `clippy (core)` / `test (core)`（断言已改为 v3）
- 手动：本机 release 构建后看图标、属性页、托盘、通知

## 7. 变更记录

| 日期 | 版本 | 说明 |
|---|---|---|
| 2026-11-30 | v1 | 初稿并实施。范围经确认：只改应用内标识；旧库不处理 |
