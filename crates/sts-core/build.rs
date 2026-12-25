//! The log says which commit the app was built from: the version number alone stays the same for months.
fn main() {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    println!("cargo::rustc-env=STS_COMMIT={}", git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "no commit".into()));
    println!("cargo::rerun-if-changed=build.rs");
    // Changes with every commit and every switch of branch
    if let Some(f) = git(&["rev-parse", "--git-path", "logs/HEAD"]).filter(|f| std::path::Path::new(f).exists()) {
        println!("cargo::rerun-if-changed={f}");
    }
}
