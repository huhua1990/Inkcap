fn main() {
    #[cfg(target_os = "windows")]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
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
}
