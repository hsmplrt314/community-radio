mod config;
mod error;
mod runtime;

use std::{env, path::PathBuf, process::ExitCode};

use tracing::error;

const DEFAULT_CONFIG: &str = "community_radio_config.toml";

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_target(false).init();

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);

    let config_path =
        args.next().map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG));

    if args.next().is_some() {
        return Err("Unexpected arguments".into())
    }

    let config = config::Config::load(&config_path)?;

    smol::block_on(runtime::run(config))
}
