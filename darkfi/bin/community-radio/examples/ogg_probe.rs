use std::{fs::File, io::BufReader, path::PathBuf};

use community_radio::{audio::SAMPLE_RATE, ogg::PageReader};
use tracing::{error, info};

fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    if let Err(err) = run() {
        error!("{err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(std::env::args_os().nth(1).ok_or("An Ogg audio file is required")?);

    let file = File::open(&path)?;
    let expected_size = file.metadata()?.len();

    let mut reader = PageReader::new(BufReader::new(file));

    let mut pages = 0u64;
    let mut bytes = 0u64;
    let mut position = 0u64;
    let mut serial = None;
    let mut sequence = 0u32;
    let mut ended = false;

    while let Some(page) = reader.next_page()? {
        if ended {
            return Err("Unexpected page after end of stream".into())
        }

        if pages == 0 {
            if !page.beginning() {
                return Err("Missing beginning of stream".into())
            }

            serial = Some(page.serial());
        }

        if serial != Some(page.serial()) {
            return Err("Unexpected logical stream".into())
        }

        if page.sequence() != sequence {
            return Err("Unexpected page sequence".into())
        }

        if let Some(granule) = page.granule_position() {
            if granule < position {
                return Err("Invalid granule position".into())
            }

            position = granule;
        }

        ended = page.end();

        bytes += page.bytes().len() as u64;
        pages += 1;
        sequence = sequence.wrapping_add(1);
    }

    if pages == 0 || !ended {
        return Err("Incomplete Ogg stream".into())
    }

    if bytes != expected_size {
        return Err("Unexpected audio size".into())
    }

    let duration = position as f64 / SAMPLE_RATE as f64;

    info!(
        pages,
        bytes,
        duration,
        serial = ?serial,
        "Ogg stream verified"
    );

    Ok(())
}
