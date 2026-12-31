use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
    let cli = whatgrew::cli::Cli::parse();
    match whatgrew::app::run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("whatgrew: {error}");
            ExitCode::FAILURE
        }
    }
}
