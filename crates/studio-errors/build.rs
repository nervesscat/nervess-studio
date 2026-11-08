//! Records the short git sha of the build (when there is a checkout), for error records.
fn main() {
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    let sha = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    println!(
        "cargo:rustc-env=NERVESS_GIT_SHA={}",
        sha.unwrap_or_default()
    );
}
