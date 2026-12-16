use std::path::PathBuf;

use community_radio::crossfade::{Crossfade, DEFAULT_CROSSFADE_SECONDS};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);

    let first = PathBuf::from(args.next().ok_or("Missing first audio file")?).canonicalize()?;

    let second = PathBuf::from(args.next().ok_or("Missing second audio file")?).canonicalize()?;

    let destination = PathBuf::from(args.next().ok_or("Missing destination")?);

    if args.next().is_some() {
        return Err("Unexpected arguments".into())
    }

    let crossfade = Crossfade::new(DEFAULT_CROSSFADE_SECONDS)?;

    crossfade.render(&first, &second, &destination, 32 * 1024 * 1024)?;

    println!("Crossfade rendered successfully");

    Ok(())
}
