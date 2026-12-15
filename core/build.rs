//! Takes the version from the environment variable `DIGGER_VERSION`.
//!
//! The build workflow sets it to the version that paulhatch/semantic-version
//! has computed. Without the variable the version from `Cargo.toml` applies.

fn main() {
    println!("cargo:rerun-if-env-changed=DIGGER_VERSION");
    let version = std::env::var("DIGGER_VERSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=DIGGER_CORE_VERSION={}", version.trim());
}
