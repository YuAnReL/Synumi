fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    for file in ["src/input.m", "src/system.m", "src/screenshot.m", "src/native.h"] {
        println!("cargo:rerun-if-changed={file}");
    }
    cc::Build::new()
        .files(["src/input.m", "src/system.m", "src/screenshot.m"])
        .flag("-fobjc-arc")
        .flag("-mmacosx-version-min=13.0")
        .compile("synumi_macos");
    for framework in [
        "AppKit",
        "AVFoundation",
        "ApplicationServices",
        "CoreImage",
        "CoreMedia",
        "CoreVideo",
        "ScreenCaptureKit",
        "Security",
        "ServiceManagement",
        "UniformTypeIdentifiers",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
