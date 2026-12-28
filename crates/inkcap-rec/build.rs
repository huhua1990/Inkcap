fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/macos_rec_bridge.m");
        cc::Build::new()
            .file("src/macos_rec_bridge.m")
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
}
