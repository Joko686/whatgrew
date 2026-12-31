use std::process::ExitCode;

use clap::Parser;
use whatgrew::error::Error;

fn main() -> ExitCode {
    let cli = whatgrew::cli::Cli::parse();
    match whatgrew::app::run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("whatgrew: {error}");
            // The same code that clap uses for arguments it rejects.
            if matches!(error, Error::Usage(_)) { ExitCode::from(2) } else { ExitCode::FAILURE }
        }
    }
}
