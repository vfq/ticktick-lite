//! 构建脚本：把图标与版本资源嵌进 exe。
//!
//! 只在 Windows target 下执行；其它平台直接跳过，避免 CI 的 Linux runner
//! 因为找不到 rc.exe 而失败。
//!
//! **不在这里嵌 manifest**：rustc 自带的 manifest 资源 id 也是 1，两份同时
//! 存在会让链接器报 `CVT1100 duplicate resource: MANIFEST`。DPI 感知改为
//! 运行时 `SetProcessDpiAwarenessContext`（见 `platform.rs`，BUG-0005）。

fn main() {
    println!("cargo:rerun-if-changed=assets/toktok.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // 判断的是**目标平台**，不是构建脚本自身运行的主机
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // 必须先把工具链路径告诉 winresource：不设的话它执行
    // `reg query HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots` 找 SDK，
    // 本机安全策略把 reg.exe 列了黑名单，查询会被拦（BUG-0005）。
    //
    // `WindowsResource::new()` 就会探测工具链，而它**优先读 `RC_PATH`**，
    // 所以要在 new 之前设好，才能连一次注册表查询都不发生。
    let Some(dir) = find_sdk_rc_dir() else {
        println!("cargo:warning=未找到 Windows SDK 的 rc.exe，跳过资源嵌入（exe 无图标/版本信息）");
        return;
    };
    // build script 是单线程的，这里设置进程环境变量是安全的
    unsafe {
        std::env::set_var("RC_PATH", std::path::Path::new(&dir).join("rc.exe"));
    }

    let mut res = winresource::WindowsResource::new();
    res.set_toolkit_path(&dir);

    res.set_icon("assets/toktok.ico");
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

/// 返回包含 `rc.exe` 的目录，例如
/// `C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64`。
///
/// 与 winresource 的查找规则保持一致，只是不碰注册表。
fn find_sdk_rc_dir() -> Option<String> {
    let pf86 = std::env::var("ProgramFiles(x86)").ok()?;
    let bin = std::path::Path::new(&pf86)
        .join("Windows Kits")
        .join("10")
        .join("bin");
    if !bin.is_dir() {
        return None;
    }

    let mut versions: Vec<([u32; 4], std::ffi::OsString)> = Vec::new();
    for entry in std::fs::read_dir(&bin).ok()?.filter_map(Result::ok) {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name();
        let Some(text) = name.to_str() else { continue };
        let parts: Option<Vec<u32>> = text.split('.').map(|p| p.parse().ok()).collect();
        if let Some(parts) = parts
            && parts.len() == 4
        {
            versions.push(([parts[0], parts[1], parts[2], parts[3]], name));
        }
    }
    // 新版本优先
    versions.sort_by(|a, b| b.0.cmp(&a.0));

    let candidates = versions
        .iter()
        .map(|(_, name)| bin.join(name))
        .chain(std::iter::once(bin.clone()));
    for dir in candidates {
        for arch in ["x64", "x86"] {
            let arch_dir = dir.join(arch);
            if arch_dir.join("rc.exe").is_file() {
                return Some(arch_dir.display().to_string());
            }
        }
    }
    None
}
