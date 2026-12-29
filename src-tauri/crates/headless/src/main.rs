//! Run the repository's hook recordings without starting the desktop,
//! opening a port, installing hooks or reading the user's settings.
mod replay;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("--list"), None) => println!("{}", replay::names().join("\n")),
        (Some("--verify"), None) => match replay::verify(false) {
            Ok(count) => println!("{count} recordings matched"),
            Err(why) => {
                eprintln!("{why}");
                return ExitCode::FAILURE;
            }
        },
        (Some(name), None) if replay::names().iter().any(|n| n == name) => {
            println!("{}", serde_json::to_string_pretty(&replay::run(name)).unwrap());
        }
        _ => {
            eprintln!("Usage: waku-headless --list | --verify | <recording>");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
