fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    if std::env::var_os("CARGO_FEATURE_DESKTOP").is_some() {
        println!("cargo:rerun-if-changed=../dist");
        println!("cargo:rerun-if-changed=desktop/tauri.conf.json");
    }
    tauri_build::build()
}
