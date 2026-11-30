//! 构建脚本：把图标、版本资源与 DPI 感知清单嵌进 exe。
//!
//! 只在 Windows target 下执行；其它平台直接跳过，避免 CI 的 Linux runner
//! 因为找不到 rc.exe 而失败。

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Toktok" version="1.0.0.0" processorArchitecture="*"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0" processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=assets/toktok.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // 判断的是**目标平台**，不是构建脚本自身运行的主机
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/toktok.ico");
    res.set_manifest(MANIFEST);
    res.set("ProductName", "Toktok");
    res.set("FileDescription", "Toktok — 桌面待办");
    res.set("LegalCopyright", "MIT OR Apache-2.0");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    res.set("ProductVersion", &version);
    res.set("FileVersion", &version);

    // 资源嵌入失败不应让整个构建挂掉：没有图标的 exe 仍可运行，
    // 但要在日志里明确记录，避免"以为嵌进去了"。
    if let Err(e) = res.compile() {
        println!("cargo:warning=嵌入 Windows 资源失败（exe 将无图标/版本信息）: {e}");
    }
}
