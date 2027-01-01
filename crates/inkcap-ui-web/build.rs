use std::{env, fs, path::PathBuf};

fn main() {
    const TEMPLATE: &str = "src/assets/settings.html";
    println!("cargo:rerun-if-changed={TEMPLATE}");
    // Strip optional markup and its event handlers together before embedding.
    let template = fs::read_to_string(TEMPLATE).unwrap();
    let mut html = String::new();
    let mut block = None;
    for line in template.lines() {
        match line.trim() {
            "<!-- clipboard -->" | "// clipboard" | "/* clipboard */" => {
                assert!(block.replace(cfg!(feature = "clipboard")).is_none());
            }
            "<!-- lan-share -->" | "// lan-share" | "/* lan-share */" => {
                assert!(block.replace(cfg!(feature = "lan-share")).is_none());
            }
            "<!-- end -->" | "// end" | "/* end */" => assert!(block.take().is_some()),
            _ if block.unwrap_or(true) => {
                html.push_str(line);
                html.push('\n');
            }
            _ => {}
        }
    }
    assert!(block.is_none(), "unterminated settings feature block");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    pack(&out, "settings", html.as_bytes());
    if cfg!(feature = "lan-share") {
        const PANEL: &str = "src/assets/share_panel.html";
        println!("cargo:rerun-if-changed={PANEL}");
        pack(&out, "share_panel", &fs::read(PANEL).unwrap());
    }
}

fn pack(out: &std::path::Path, name: &str, html: &[u8]) {
    let mut data = (html.len() as u32).to_le_bytes().to_vec();
    data.extend(miniz_oxide::deflate::compress_to_vec(html, 9));
    fs::write(out.join(format!("{name}.deflate")), data).unwrap();
}
