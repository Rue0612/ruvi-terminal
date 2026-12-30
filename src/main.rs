//! The program that the harness starts.

use std::ffi::OsString;
use std::process::ExitCode;

use ruvi_terminal::program::{INSIDE, become_program};

const HELP: &str = "\
Lets a coding agent of Ruvi's harness try programs with a screen.
The harness starts it. There is nothing to run by hand.

Options:
  --version  Show the version
  --help     Show this help";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.split_first() {
        Some((first, rest)) if first == INSIDE => {
            eprintln!("{}: {}", env!("CARGO_PKG_NAME"), become_program(rest));
        }
        Some((first, _)) if first == "--version" => {
            println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some((first, _)) if first == "--help" => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        // The actions for agents come next (`README.md`).
        _ => eprintln!("{}: nothing to do yet", env!("CARGO_PKG_NAME")),
    }
    ExitCode::FAILURE
}
