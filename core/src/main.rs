//! Programm `digger-core`: der Routing-Kern als eigener Prozess.
//!
//! - `digger-core --version` nennt Version und Plattform. Damit prüft das
//!   Plugin, ob der Kern vorhanden ist und zur Plugin-Version passt.
//! - `digger-core run` beantwortet eine Anfrage von der Standardeingabe
//!   (siehe `digger_core::protocol`).

use digger_core::{protocol, VERSION};
use std::io::{Read, Write};
use std::process::ExitCode;

fn version_json() -> String {
    format!(
        "{{\"name\":\"digger-core\",\"version\":\"{}\",\"os\":\"{}\",\"arch\":\"{}\"}}",
        VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn run() -> ExitCode {
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("digger-core: Standardeingabe nicht lesbar: {error}");
        return ExitCode::from(2);
    }
    let response = protocol::handle(&input);
    let text = serde_json::to_string(&response).expect("die Antwort ist als JSON darstellbar");
    let mut stdout = std::io::stdout().lock();
    if writeln!(stdout, "{text}")
        .and_then(|_| stdout.flush())
        .is_err()
    {
        return ExitCode::from(2);
    }
    if response.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("{}", version_json());
            ExitCode::SUCCESS
        }
        Some("run") => run(),
        _ => {
            eprintln!("digger-core {VERSION}");
            eprintln!("Aufruf: digger-core --version | run");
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
