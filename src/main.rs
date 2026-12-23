#![forbid(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]
use std::process::ExitCode;

use diskcanopy::ui::window;
use diskcanopy::{cli, sys};

fn main() -> ExitCode {
    let args = cli::Args::parse(std::env::args_os().skip(1));
    if !args.as_ref().is_ok_and(cli::Args::wants_window) {
        sys::attach_console();
    }
    match args {
        Err(e) => {
            eprintln!("{e}\n\n{}", cli::HELP);
            ExitCode::from(2)
        }
        Ok(a) if a.wants_window() => match window::run(a) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                window::show_error(&format!("DiskCanopy could not open its window. {e}"));
                ExitCode::FAILURE
            }
        },
        Ok(a) => ExitCode::from(cli::run(&a)),
    }
}
