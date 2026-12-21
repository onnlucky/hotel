// The version tl reports (git describe, else the version in Cargo.toml) and the prefix it is
// installed under (TL_PREFIX when it is built, else /usr/local), where it finds lib/tl.

fn main() {
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-env-changed=TL_PREFIX");
    let described = std::process::Command::new("git")
        .args(["describe"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|v| !v.is_empty());
    let version = described.unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=TL_VERSION={}", version);
    let prefix = std::env::var("TL_PREFIX").ok().filter(|p| !p.is_empty()).unwrap_or("/usr/local".into());
    println!("cargo:rustc-env=TL_PREFIX={}", prefix);
}
