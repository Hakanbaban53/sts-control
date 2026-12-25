//! Windows' own installer (MSI) goes by the version inside a program.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows")
        && let Err(e) = winresource::WindowsResource::new().set("ProductName", "Steel's Plazma").compile()
    {
        println!("cargo::warning=the program gets no version: {e}");
    }
}
