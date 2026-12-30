fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        println!("cargo:rerun-if-changed=src/macos/macos_bridge.m");
        cc::Build::new()
            .file("src/macos/macos_bridge.m")
            .flag("-fobjc-arc")
            .flag("-Wno-deprecated-declarations")
            .compile("inkcap_macos_bridge");

        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=CoreGraphics");
        println!("cargo:rustc-link-lib=framework=Vision");
        println!("cargo:rustc-link-lib=framework=Security");
        if std::env::var_os("CARGO_FEATURE_LAN_SHARE").is_some() {
            println!("cargo:rerun-if-changed=src/macos/share.m");
            cc::Build::new()
                .file("src/macos/share.m")
                .flag("-fobjc-arc")
                .compile("inkcap_share_bridge");
        }

        if std::env::var("CARGO_FEATURE_CLIPBOARD").is_ok() {
            println!("cargo:rerun-if-changed=src/macos/clipboard_bridge.m");
            cc::Build::new()
                .file("src/macos/clipboard_bridge.m")
                .flag("-fobjc-arc")
                .flag("-Wno-deprecated-declarations")
                .compile("inkcap_macos_clipboard_bridge");

            println!("cargo:rustc-link-lib=framework=ApplicationServices");
            println!("cargo:rustc-link-lib=framework=ImageIO");
        }
    }
}
