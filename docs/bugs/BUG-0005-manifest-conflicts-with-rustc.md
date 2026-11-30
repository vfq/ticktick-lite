---
id: BUG-0005
title: build.rs 的 DPI 清单与 rustc 内建清单冲突，链接期报 CVT1100
status: fixed
severity: blocker
owner: vfq
created: 2026-11-30
updated: 2026-11-30
---

# BUG-0005 build.rs 的清单与 rustc 内建清单冲突

## 现象

`cargo build -p toktok-app` 在链接阶段失败：

```
CVTRES : fatal error CVT1100: duplicate resource.  type:MANIFEST, name:1, language:0x0409
LINK   : fatal error LNK1123: failure during conversion to COFF: file invalid or corrupt
```

同时构建日志里夹着一条环境相关的拦截：

```
PROGRAM BLOCKED BY SECURITY POLICY: reg.exe
```

## 根因

两件事，都不在应用代码里：

1. **manifest 重复**。`build.rs` 用 `winresource` 写入自定义清单（DPI PerMonitorV2），
   而 rustc 给 `*-pc-windows-msvc` 目标**自带**一份 manifest 资源，两边都用
   `CREATEPROCESS_MANIFEST_RESOURCE_ID = 1`。两份 `1 24` 同时进 `.res`/COFF，
   `cvtres` 在转换时报重复。加 `/MANIFEST:NO` 无效——那只抑制 `link.exe`
   自己生成清单，管不到两处已有的资源。

   这份 `build.rs` 是更名时新增的，此前从未真正走到链接；v0.1.0 的 release
   没有它，所以问题这次才暴露。

2. **`reg.exe` 被安全策略拦截**。`winresource::WindowsResource::new()` 会探测
   Windows SDK 路径，未指定时执行 `reg query HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots`。
   在本机安全策略下 `reg.exe` 属于黑名单程序，查询被拦。

## 修复

1. **不嵌 manifest**，DPI 感知改为运行时声明：

   ```rust
   // platform.rs
   pub fn enable_per_monitor_dpi() {
       unsafe {
           let _ = SetProcessDpiAwarenessContext(
               DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
           );
       }
   }
   ```

   在 `main` 的第一行调用（必须早于任何窗口创建，否则返回 `ERROR_ACCESS_DENIED`）。
   效果与清单声明等价，且不受 rustc 资源 id 影响。需给 `windows` crate 开
   `Win32_UI_HiDpi` feature。

2. **在 `new()` 之前设 `RC_PATH`**。`get_sdk()` 的第一分支就是读 `RC_PATH`，
   因此只要先自己按「版本号倒序 + x64 优先」找到 `rc.exe` 并写进环境变量，
   winresource 连一次注册表查询都不会发。

## 回归验证

- `cargo build -p toktok-app` 通过，无 `CVT1100` / `LNK1123`，无 `reg.exe` 拦截
- `(Get-Item toktok.exe).VersionInfo` 读到 `FileDescription: Toktok — 桌面待办`、
  `ProductName: Toktok`、`FileVersion: 0.1.0`，说明 rc 资源确实编进去了
- 真机 125% 缩放下窗口与文字按物理像素渲染，不再发虚（REQ-0005 AC-8）

## 备注

`docs/CHANGELOG.md` 的 v0.2.0 曾把「PerMonitorV2 DPI 感知」记在 manifest 名下，
实现方式已改为运行时 API，效果不变。

## 补充：运行时声明其实一直是空转（2026-11-30 复查）

真机跑起来日志里一直有这条：

```
WARN toktok::platform 设置 DPI 感知失败（可能已被预设）: 拒绝访问。 (0x80070005)
```

查了 exe 里内嵌的清单才明白不是「可能已被预设」，而是**必然已被预设**。rustc
给 `*-pc-windows-msvc` 生成的默认清单本身就写着：

```xml
<dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
```

进程在加载时就已经是 PerMonitorV2，`SetProcessDpiAwarenessContext` 自然返回
`E_ACCESSDENIED`。所以：

- 「不嵌 manifest」这个修复方向是对的（本来也不需要它，rustc 直接给）
- 运行时那行调用留着当兜底，但日志级别从 `warn` 降到 `info`，措辞改成
  「无需运行时设置」——它不是故障，不该在日志里吓人

核对方法（不需要任何工具链）：

```python
d = open('target/debug/toktok.exe', 'rb').read()
i = d.find(b'PerMonitorV2')
print(d[i-260:i+80])
```

**顺带更正上文「回归验证」第三条**：本机 DPI 实测 `GetDpiForSystem() = 96`，
即 100% 缩放，那条「125% 缩放下不发虚」并没有真被验证过，属于当时的臆断。
AC-8 的正确结论见 REQ-0005：清单已声明 PerMonitorV2，逐显示器 DPI 由 gpui 按
`GetDpiForWindow` 取，代码路径成立；125% 的目视核对需要在显示设置里真的切一次。
