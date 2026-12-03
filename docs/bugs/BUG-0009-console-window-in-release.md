---
id: BUG-0009
title: release 版启动时先弹一个控制台黑框
status: fixed
updated: 2026-12-03
---

# BUG-0009 release 版带控制台窗口

## 1. 现象

双击 `toktok.exe`（release 产物），先出现一个黑色控制台窗口，随后主窗才出来。
黑框一直挂在任务栏上，像「命令行程序崩了」——用户第一次拿到 v0.2.0 的第一反应
就是「这软件怎么是命令行的」。

关掉黑框，应用一起退出：控制台是这个进程自己的，不是外挂的。

## 2. 根因

`rustc` 给 `*-pc-windows-msvc` 的 **bin** 目标默认写 `CONSOLE` 子系统
（PE OptionalHeader 的 `Subsystem` 字段 = `3`）。系统加载时因此先 `AllocConsole`，
再进 `mainCRTStartup`。

要的是 `WINDOWS_GUI`（= `2`）：由 `WinMainCRTStartup` 进入，不分配控制台。

## 3. 诊断

不用 dumpbin，直接读 PE 头里那个 `u16`：

```python
import struct
d = open("toktok.exe", "rb").read()
pe = struct.unpack_from("<I", d, 0x3c)[0]        # e_lfanew
sub = struct.unpack_from("<H", d, pe + 24 + 68)[0]  # OptionalHeader.Subsystem
print(sub)  # 3 = CONSOLE（有问题），2 = WINDOWS_GUI（正确）
```

修复前实测 `3`，修复后 `2`。这条检查比「双击看看」可靠得多，也能进自动化。

## 4. 修复

`crates/app/src/main.rs` 顶部加一个内部属性：

```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```

- 只在非 debug 构建切换，**debug 保留控制台**：`env_logger` 写 stderr，本机调试要看得见
- 不写死 `windows_subsystem = "windows"`：那样 debug 版也没日志了，排查问题只能靠猜

## 5. 副作用

release 版没有 stderr 了，`log::error!` 之类写不出去。当前日志只在开发阶段有价值，
发布版不落文件；若以后要支持用户回传日志，改为写
`%LOCALAPPDATA%\toktok\logs\` 的文件 appender，而不是把控制台加回来。

## 6. 验收

- [x] `target/release/toktok.exe` 的 PE `Subsystem == 2`
- [x] 双击（而非从终端启动）不出现黑框，主窗正常
- [x] debug 构建仍带控制台，能看日志
