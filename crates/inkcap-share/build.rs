use std::{env, fs, path::PathBuf};

fn main() {
    const PAGE: &str = "src/assets/remote_web.html";
    println!("cargo:rerun-if-changed={PAGE}");
    let html = fs::read(PAGE).unwrap();
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&html, 9);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("remote.zlib"), compressed).unwrap();
}
