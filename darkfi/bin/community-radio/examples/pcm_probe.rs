use std::{
    fs::OpenOptions,
    io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    thread,
};

use community_radio::{
    audio::CHANNELS,
    mixer::{Mixer, DEFAULT_FADE_SECONDS},
    pcm::{Decoder, StreamEncoder, BLOCK_FRAMES},
};

fn read_audio(path: &Path, limit: usize) -> io::Result<Vec<f32>> {
    let mut decoder = Decoder::open(path)?;
    let mut samples = Vec::new();

    loop {
        let block = decoder.read_block()?;

        if block.is_empty() {
            break
        }

        if samples.len() + block.len() > limit {
            return Err(io::Error::other("Diagnostic audio exceeds sample limit"))
        }

        samples.extend(block);
    }

    Ok(samples)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);

    let first = PathBuf::from(args.next().ok_or("Missing first input")?).canonicalize()?;

    let second = PathBuf::from(args.next().ok_or("Missing second input")?).canonicalize()?;

    let destination = PathBuf::from(args.next().ok_or("Missing destination")?);

    if args.next().is_some() {
        return Err("Unexpected arguments".into())
    }

    let mixer = Mixer::new(DEFAULT_FADE_SECONDS)?;
    let fade = mixer.samples();

    let first = read_audio(&first, fade * 6)?;
    let second = read_audio(&second, fade * 6)?;

    if first.len() < fade || second.len() < fade {
        return Err("Diagnostic input is too short".into())
    }

    let boundary = first.len() - fade;

    let mixed = mixer.mix(&first[boundary..], &second[..fade])?;

    let mut encoder = StreamEncoder::open()?;
    let mut output = encoder.take_output()?;

    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(destination)?;

    let reader = thread::spawn(move || io::copy(&mut output, &mut file));

    let block_size = BLOCK_FRAMES * CHANNELS as usize;

    for segment in [&first[..boundary], mixed.as_slice(), &second[fade..]] {
        for block in segment.chunks(block_size) {
            encoder.write_block(block)?;
        }
    }

    encoder.finish()?;

    let bytes = reader.join().map_err(|_| "Output reader failed")??;

    println!("PCM crossfade encoded: {bytes} bytes");

    Ok(())
}
