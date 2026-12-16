use std::path::PathBuf;

use community_radio::broadcast;
use tracing::error;

fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    if let Err(err) = run() {
        error!("{err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);

    let directory = PathBuf::from(args.next().ok_or("A radio data directory is required")?);

    let _silence = PathBuf::from(args.next().ok_or("A standby file is required")?);

    let address: std::net::SocketAddr = args
        .next()
        .unwrap_or_else(|| "127.0.0.1:8000".into())
        .into_string()
        .map_err(|_| "Invalid listening address encoding")?
        .parse()?;

    let max_listeners: usize = args
        .next()
        .unwrap_or_else(|| "100".into())
        .into_string()
        .map_err(|_| "Invalid listener capacity encoding")?
        .parse()?;

    if !(1..=1000).contains(&max_listeners) {
        return Err("Invalid listener capacity".into())
    }

    let native_address = args.next();

    if args.next().is_some() {
        return Err("Unexpected arguments".into())
    }

    if !address.ip().is_loopback() {
        return Err("Radio probe requires a loopback address".into())
    }

    let limits = broadcast::BroadcastLimits {
        max_listeners,
        max_connections: max_listeners + 16,
        ..broadcast::BroadcastLimits::default()
    };

    #[cfg(feature = "p2p")]
    if let Some(native_address) = native_address {
        use community_radio::p2p::service::NativeConfig;

        let native = NativeConfig {
            bind: native_address
                .into_string()
                .map_err(|_| "Invalid native address encoding")?
                .parse()?,
            max_listeners: 8,
            max_connections: 16,
        };

        native.validate()?;

        return broadcast::run_with_transports(
            directory.join("radio.sqlite3"),
            directory.join("cache"),
            address,
            limits,
            Default::default(),
            Some(native),
        )
    }

    #[cfg(not(feature = "p2p"))]
    if native_address.is_some() {
        return Err("Native broadcasting requires --features p2p".into())
    }

    broadcast::run_with_limits(
        directory.join("radio.sqlite3"),
        directory.join("cache"),
        address,
        limits,
    )
}
