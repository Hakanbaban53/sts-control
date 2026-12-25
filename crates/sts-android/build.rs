fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    // A library with a missing symbol links fine and then fails when the app starts: fail here instead
    println!("cargo:rustc-link-arg=-Wl,--no-undefined");
    // The virtual bench has C++ in it (meshopt), which asks only for Android's `libstdc++`: that has no C++ runtime
    if std::env::var_os("CARGO_FEATURE_BENCH").is_some() {
        println!("cargo:rustc-link-arg=-lc++_static");
        println!("cargo:rustc-link-arg=-lc++abi");
    }
}
