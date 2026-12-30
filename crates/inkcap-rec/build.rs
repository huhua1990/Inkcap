fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        println!("cargo:rerun-if-changed=src/macos_rec_bridge.m");
        let mut build = cc::Build::new();
        #[cfg(feature = "lan-share")]
        build.define("INKCAP_LAN_SHARE", None);
        build.file("src/macos_rec_bridge.m")
            .flag("-fobjc-arc")
            .flag("-Wno-deprecated-declarations")
            .compile("inkcap_macos_rec_bridge");

        for fw in [
            "AppKit",
            "Foundation",
            "CoreGraphics",
            "CoreMedia",
            "CoreVideo",
            "CoreAudio",
            "AudioToolbox",
            "AVFoundation",
            "VideoToolbox",
            "ScreenCaptureKit",
            "ImageIO",
            "UniformTypeIdentifiers",
            "QuartzCore",
        ] {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    }

    #[cfg(target_os = "windows")]
    if target_os == "windows" {
        let mut res = winresource::WindowsResource::new();
        let ico_path = "../../packaging/windows/AppIcon.ico";
        if std::path::Path::new(ico_path).exists() {
            res.set_icon(ico_path);
        }
        let manifest_path = "../../packaging/windows/inkcap.exe.manifest";
        if std::path::Path::new(manifest_path).exists() {
            res.set_manifest_file(manifest_path);
        }
        let _ = res.compile();
    }
}
