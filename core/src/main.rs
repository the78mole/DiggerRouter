//! Routing-Kern von DiggerRouter.
//!
//! Das Python-Plugin startet dieses Programm als eigenen Prozess. Bisher kennt
//! es nur `--version`. Damit prüft das Plugin, ob der Kern für die Plattform
//! vorhanden ist und zur Plugin-Version passt.

use std::process::ExitCode;

/// Version des Kerns, beim Bauen festgelegt (siehe `build.rs`).
pub const VERSION: &str = env!("DIGGER_CORE_VERSION");

fn version_json() -> String {
    format!(
        "{{\"name\":\"digger-core\",\"version\":\"{}\",\"os\":\"{}\",\"arch\":\"{}\"}}",
        VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("{}", version_json());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("digger-core {VERSION}");
            eprintln!("Aufruf: digger-core --version");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_json_nennt_die_version() {
        let json = version_json();
        assert!(json.starts_with('{') && json.ends_with('}'));
        assert!(json.contains(&format!("\"version\":\"{VERSION}\"")));
    }
}
