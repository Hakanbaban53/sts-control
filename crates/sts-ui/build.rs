//! `desktop`: Windows, Linux, macOS. The window title, firmware flashing and the system file dialog exist only there.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(desktop)");
    let on = |k: &str, v: &str| std::env::var(k).is_ok_and(|x| x == v);
    if !on("CARGO_CFG_TARGET_ARCH", "wasm32") && !on("CARGO_CFG_TARGET_OS", "android") {
        println!("cargo::rustc-cfg=desktop");
    }
    // The icon Windows shows for the program. Needs Windows' own tools: a check from another system goes on without it
    if on("CARGO_CFG_TARGET_OS", "windows") {
        println!("cargo::rerun-if-changed=../../packaging/desktop/icon.ico");
        if let Err(e) = winresource::WindowsResource::new().set_icon("../../packaging/desktop/icon.ico").set("ProductName", "Steels Control").compile() {
            println!("cargo::warning=the program gets no icon: {e}");
        }
    }
}
