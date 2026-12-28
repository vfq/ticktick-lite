---
id: GUIDE-0003
title: 发布检查清单
status: active
updated: 2026-12-28
---

# 发布检查清单

## 1. 代码

- [ ] `cargo fmt --all -- --check` 通过（本机）
- [ ] CI `CI` workflow 全绿（`fmt` / `clippy (core)` / `test (core)` / `docs`）
- [ ] 本机 `cargo check --workspace --all-targets` 与 `cargo check -p toktok-app --no-default-features` 均 0 error 0 warning（CI 覆盖不到 app/plugin，见 ADR-0002）
- [ ] 本机 `cargo build --release -p toktok-app` 产出 `target/release/toktok.exe`，且能正常启动（gpui 的 Windows 后端在 CI 的 Linux runner 上编不了，**发布包只能本地构建**，见 ADR-0002）
- [ ] 产物 PE `Subsystem == 2`（GUI 子系统，双击不弹控制台黑框；读法见 [BUG-0009](../bugs/BUG-0009-console-window-in-release.md)）
- [ ] 记录 exe 大小与构建耗时（写进 release notes，便于对比相邻版本有没有异常膨胀）
- [ ] 无 `TODO` / `dbg!` / `println!` 残留（`rg -n 'dbg!|println!' crates plugins`）
- [ ] `Cargo.lock` 已提交且与 `Cargo.toml` 一致

## 2. 数据

- [ ] schema 版本号已递增，迁移函数幂等（对同一库执行两次不报错）
- [ ] 老版本数据库能直接打开（用上一版的 `data.db` 副本试一次）
- [ ] 导出 JSON 的 `format_version` 与结构一致
- [ ] 导入兼容性：用上一版导出的 JSON（以及 v1 字符串标签样例）导入新版本，缺字段自动补齐、未知字段被忽略，重复导入不产生副本
- [ ] 设置项的新键与旧键兼容逻辑有测试覆盖
- [ ] 窗口位置键 `ui.window_x/y` 只由位置写入流程改动，不覆盖其他设置

## 3. 文档

- [ ] 本次改动的 REQ / BUG / ADR 状态已置为 `implemented` / `fixed` / `accepted`
- [ ] `docs/README.md` 索引表已更新
- [ ] `README.md` 的功能表与实际行为一致（历史上出现过"文档说能，代码没做"）
- [ ] `docs/design/ui-spec.html` 与实际界面一致（若改了布局或配色）

## 4. 真机验证（CI 覆盖不到，必须人工）

- [ ] 窗口可拖动；双击标题栏行为符合预期
- [ ] **窗口位置记忆**：拖动到别处 → 退出 → 重开回到原位；隐藏到托盘后再召回位置不变；把窗口拖到副屏后拔掉副屏再启动回落居中
- [ ] **窗口透明度**：设置 → 常规 → 拖动透明度滑杆主窗实时透出桌面；重启后保持；100% 时不透明且文字清晰
- [ ] 置顶开关生效，重启后保持
- [ ] `✕` 退出进程（任务管理器里消失）；`—` 隐藏到托盘、番茄钟继续计时
- [ ] 重复启动只唤出已有窗口，不产生第二个进程与第二个托盘图标
- [ ] 隐藏到托盘时**设置窗口同时关闭、不残留**；托盘菜单「显示 / 退出」正常
- [ ] 设置窗口：打开 → 关闭 → 再打开（不产生两个窗口），可拖动
- [ ] 设置改动即时生效：改「显示已完成」主窗立刻变化；改番茄钟时长后下一次 Idle 按新值计
- [ ] 番茄钟：默认不展开；点标题栏 🍅 展开/收起；收起后计时不断、标题栏显示 `MM:SS`
- [ ] **系统通知**：番茄钟到点弹出，应用名为「Toktok」（不是「Windows PowerShell」）；关掉 `pomodoro.notify` 后不再弹
- [ ] 标签：多选、改色、改名、删除（任务保留）、点击 chip 筛选、筛选条可移除
- [ ] **首页标签 ×**：快速添加选择行的标签 pill 点 × 直接删除、只断关联任务保留；点名称仍切换选中
- [ ] **无关联标签可选**：设置窗新建的标签立刻出现在首页选择行并能选中创建任务
- [ ] **长标签名**：30 字以上标签在首页 pill、任务行、筛选条、编辑器、设置窗均截断不撑出视口
- [ ] 新增同名标签报「标签「x」已存在」，不产生重复行
- [ ] 清单 chip 行在 5 个清单 + 长名下不遮挡
- [ ] 导出 JSON：选 vault → 选路径 → 文件可解析，`format_version == 3` 且 `tags[].color` 为 `#RRGGBB`
- [ ] 导入 JSON：选文件 → toast 汇报导入 / 跳过数量；重复导入同一文件全部跳过

## 5. 发布

```bash
# 1) 本机出二进制
cargo build --release -p toktok-app
sha256sum target/release/toktok.exe

# 2) 打 tag 并上传
git tag -a v0.x.0 -m "v0.x.0"
git push origin v0.x.0
gh release create v0.x.0 target/release/toktok.exe \
  --title "v0.x.0" --notes-file docs/CHANGELOG.md
```

- [ ] tag 与 `Cargo.toml` 的 `version` 一致
- [ ] release notes 里列出破坏性变更（如导出格式升级）
- [ ] 上传的是 `target/release/toktok.exe` 本体，附 SHA256；不要上传整个 `target/`
- [ ] tag 指向的提交其 `CI` run 必须全绿。注意 `ci.yml` 只在 `push: branches: [main]` 触发，
  **tag 本身不会产生新的 run**，所以要在打 tag 前确认 HEAD 那次 run 的结论

## 6. 发布记录

| 版本 | 日期 | 提交 | exe 大小 | SHA256（前 16 位） | CI run |
|---|---|---|---|---|---|
| v0.1.0 | 2026-11-29 | `6852da1` | 24.0 MB | `f53fd85095a236b6` | `46230246231`（4/4 绿） |
| v0.2.0 | 2026-11-30 | `aee4870` | 29.4 MB | `ba5942e73d03ea9b` | `46450016278`（4/4 绿） |
| v0.2.1 | 2026-12-03 | `ce27d03` | 29.4 MB | `ae4eb2715fe6936a` | `47014248394`（4/4 绿） |
| v0.2.2 | 2026-12-03 | `53a1930` | 29.4 MB | `a1e6f25540adc7b8` | `47019546026`（4/4 绿） |
| v0.3.0 | 2026-12-25 | `f4b2c4a` | 29.9 MB | `cc0b5a663db5c2f1` | `51733355518`（5/5 绿） |
| v0.4.0 | 2026-12-28 | `102b1e3` | 30.5 MB | `d80135f6dcae78da` | `52268844633`（5/5 绿） |

发布包与提交的对应关系靠这张表追溯：`gh release view <tag>` 看资产，
再用 `sha256sum` 对比本机产物，即可确认上传的二进制确实来自该提交。
