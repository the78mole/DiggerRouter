//! Übernimmt die Version aus der Umgebungsvariablen `DIGGER_VERSION`.
//!
//! Der Build-Workflow setzt sie auf die Version, die paulhatch/semantic-version
//! berechnet hat. Ohne die Variable gilt die Version aus `Cargo.toml`.

fn main() {
    println!("cargo:rerun-if-env-changed=DIGGER_VERSION");
    let version = std::env::var("DIGGER_VERSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=DIGGER_CORE_VERSION={}", version.trim());
}
