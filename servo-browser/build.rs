use std::{env, fs, path::PathBuf};

fn main() {
    // Reserve virtual address space, not committed RAM. Debug Servo's style
    // traversal can exhaust MSVC's 1 MiB default on deep documents.
    println!("cargo:rustc-link-arg-bin=zro-servo=/STACK:33554432");
    println!("cargo:rerun-if-changed=../dist/index.html");
    println!("cargo:rerun-if-changed=../dist/assets");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut assets =
        String::from("fn asset(path:&str)->Option<(&'static str,&'static [u8])>{match path {\n");
    for entry in fs::read_dir("../dist/assets").expect("run pnpm build first") {
        let path = entry.unwrap().path();
        let mime = match path.extension().and_then(|s| s.to_str()) {
            Some("js") => "text/javascript",
            Some("css") => "text/css",
            Some("png") => "image/png",
            Some("woff2") => "font/woff2",
            _ => continue,
        };
        let route = format!("/assets/{}", path.file_name().unwrap().to_str().unwrap());
        assets.push_str(&format!(
            "{route:?}=>Some(({mime:?},include_bytes!({:?}))),\n",
            path.canonicalize().unwrap()
        ));
    }
    assets.push_str("_=>None,}}");
    fs::write(out.join("assets.rs"), assets).unwrap();
}
