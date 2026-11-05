#[cfg(target_os = "windows")]
use std::path::{Path, PathBuf};

fn main() {
    tauri_build::build();

    // 把 libmpv-2.dll 复制到可执行文件旁边（Windows 隐式查找路径）。
    // 开发期从仓库根的 .deps/ 取；也可以用 OPENJOINCUT_MPV_DLL 指定。
    #[cfg(target_os = "windows")]
    copy_mpv_dll();

    #[cfg(target_os = "macos")]
    {
        let prefix = std::env::var("MPV_PREFIX").unwrap_or_else(|_| {
            if cfg!(target_arch = "aarch64") { "/opt/homebrew".into() } else { "/usr/local".into() }
        });
        cc::Build::new()
            .file("native/preview_macos.m")
            .file("native/lifecycle_macos.m")
            .include(format!("{prefix}/include"))
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-Wno-deprecated-declarations")
            .compile("openjoincut_preview");
        println!("cargo:rustc-link-lib=framework=Cocoa");
        println!("cargo:rustc-link-lib=framework=OpenGL");
        println!("cargo:rerun-if-changed=native/preview_macos.m");
        println!("cargo:rerun-if-changed=native/lifecycle_macos.m");
        println!("cargo:rerun-if-env-changed=MPV_PREFIX");
    }
}

#[cfg(target_os = "windows")]
fn copy_mpv_dll() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let candidates = [
        std::env::var("OPENJOINCUT_MPV_DLL").ok().map(PathBuf::from),
        Some(manifest.join("../../../.deps/endpne/build/x64/libmpv-2.dll")),
        Some(manifest.join("vendor/libmpv-2.dll")),
    ];

    let Some(src) = candidates.into_iter().flatten().find(|p| p.exists()) else {
        println!("cargo:warning=未找到 libmpv-2.dll，预览功能将不可用");
        return;
    };

    // OUT_DIR = <target>/<profile>/build/<pkg>-<hash>/out  → 上 3 级 = <target>/<profile>
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let Some(profile_dir) = out_dir.ancestors().nth(3) else {
        return;
    };
    let dst = profile_dir.join("libmpv-2.dll");

    let need_copy = match (std::fs::metadata(&src), std::fs::metadata(&dst)) {
        (Ok(a), Ok(b)) => a.len() != b.len() || a.modified().ok() != b.modified().ok(),
        _ => true,
    };
    if need_copy {
        if let Err(e) = std::fs::copy(&src, &dst) {
            println!("cargo:warning=复制 libmpv 失败: {e}");
        } else {
            println!("cargo:warning=libmpv 已就位: {}", dst.display());
        }
    }
    println!("cargo:rerun-if-changed={}", Path::new(&src).display());
}
