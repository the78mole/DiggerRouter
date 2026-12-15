//! Program `digger-core`: the routing core as a process of its own.
//!
//! - `digger-core --version` names version and platform. With it the plugin
//!   checks whether the core is available and matches the plugin version.
//! - `digger-core run` answers a request from standard input (see
//!   `digger_core::protocol`). A line `cancel` after it cancels a running
//!   routing.
//!
//! @relation(ARCH-003, ARCH-014, scope=file)

use digger_core::{protocol, VERSION};
use std::io::{BufRead, BufReader, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Version, level of the sequence and platform of the core (ARCH-016).
///
/// @relation(ARCH-016, scope=function)
fn version_json() -> String {
    format!(
        "{{\"name\":\"digger-core\",\"version\":\"{}\",\"protocol\":{},\"os\":\"{}\",\"arch\":\"{}\"}}",
        VERSION,
        protocol::PROTOCOL,
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn write_line(text: &str) -> std::io::Result<()> {
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{text}")?;
    stdout.flush()
}

/// Answers a request and cancels on the line `cancel` (RTE-041).
///
/// @relation(ARCH-014, RTE-041, scope=function)
fn run() -> ExitCode {
    // Read exactly one request. What follows are commands to the running
    // core.
    let mut input = BufReader::new(std::io::stdin());
    let request = {
        let mut values = serde_json::Deserializer::from_reader(&mut input).into_iter();
        values.next()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let response = match request {
        Some(Ok(request)) => {
            let flag = Arc::clone(&cancel);
            std::thread::spawn(move || {
                for line in input.lines() {
                    match line {
                        Ok(line) if line.trim() == "cancel" => flag.store(true, Ordering::Relaxed),
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
            });
            protocol::respond(request, &cancel, &mut |event| {
                let text =
                    serde_json::to_string(event).expect("the message can be represented as JSON");
                // Without a reader messages are lost, the answer counts.
                let _ = write_line(&text);
            })
        }
        Some(Err(error)) if error.is_io() => {
            eprintln!("digger-core: cannot read standard input: {error}");
            return ExitCode::from(2);
        }
        Some(Err(error)) => protocol::invalid_request(&error),
        None => protocol::handle(""),
    };
    let text = serde_json::to_string(&response).expect("the answer can be represented as JSON");
    if write_line(&text).is_err() {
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
            eprintln!("Usage: digger-core --version | run");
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
