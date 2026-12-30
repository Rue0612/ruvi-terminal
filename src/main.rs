//! The program that the harness starts.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use ruvi_terminal::mcp;
use ruvi_terminal::program::{INSIDE, become_program};
use ruvi_terminal::tool::Tool;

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
        None => match serve_agent() {
            Ok(()) => return ExitCode::SUCCESS,
            Err(err) => eprintln!("{}: {err}", env!("CARGO_PKG_NAME")),
        },
        Some(_) => eprintln!("{}: see --help", env!("CARGO_PKG_NAME")),
    }
    ExitCode::FAILURE
}

/// Answers the harness until it closes standard input.
fn serve_agent() -> io::Result<()> {
    let built = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    let mut tool = Tool::new(std::env::current_exe()?, built);
    mcp::serve(io::stdin().lock(), io::stdout().lock(), |arguments| {
        tool.call(arguments)
            .map(|text| mcp::Answer { text, photo: None })
    })
}
