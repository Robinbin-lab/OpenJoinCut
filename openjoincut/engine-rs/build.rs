fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    cc::Build::new()
        .file("native/apple_preview.m")
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .compile("ojc_preview");
    for framework in ["Foundation", "AVFoundation", "CoreMedia", "CoreGraphics"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rerun-if-changed=native/apple_preview.m");
    let prefix = std::env::var("FFMPEG_PREFIX").unwrap_or_else(|_| {
        if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
            "/opt/homebrew".into()
        } else {
            "/usr/local".into()
        }
    });
    cc::Build::new()
        .file("native/direct_concat.c")
        .include(format!("{prefix}/include"))
        .flag("-std=c11")
        .compile("ob_direct_concat");
    println!("cargo:rustc-link-search=native={prefix}/lib");
    for lib in ["avformat", "avcodec", "avutil"] {
        println!("cargo:rustc-link-lib={lib}");
    }
    println!("cargo:rerun-if-changed=native/direct_concat.c");
    println!("cargo:rerun-if-changed=native/timing_plan.h");
    println!("cargo:rerun-if-env-changed=FFMPEG_PREFIX");
}
