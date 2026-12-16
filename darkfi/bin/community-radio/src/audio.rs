use serde::Deserialize;
use thiserror::Error;

use crate::resolver::DEFAULT_MAX_DURATION;

pub use crate::SAMPLE_RATE;
pub const CHANNELS: u32 = 2;
pub const BITRATE: &str = "192k";
pub const CODEC: &str = "vorbis";
pub const CONTAINER: &str = "ogg";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AudioError {
    #[error("Invalid audio metadata")]
    InvalidMetadata,

    #[error("Invalid audio stream count")]
    InvalidStreamCount,

    #[error("Unsupported audio codec")]
    InvalidCodec,

    #[error("Unsupported audio container")]
    InvalidContainer,

    #[error("Invalid audio sample rate")]
    InvalidSampleRate,

    #[error("Invalid audio channel count")]
    InvalidChannels,

    #[error("Invalid audio duration")]
    InvalidDuration,

    #[error("Audio duration exceeds the permitted limit")]
    DurationExceeded,

    #[error("Invalid audio file size")]
    InvalidSize,
}

pub type Result<T> = std::result::Result<T, AudioError>;

#[derive(Debug, Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: Format,
}

#[derive(Debug, Deserialize)]
struct Stream {
    codec_name: String,
    codec_type: String,
    sample_rate: String,
    channels: u32,
}

#[derive(Debug, Deserialize)]
struct Format {
    format_name: String,
    duration: String,
    size: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AudioMetadata {
    pub duration: u64,
    pub size: u64,
}

pub fn probe_args(path: &str) -> Vec<&str> {
    vec![
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-show_entries",
        "stream=codec_name,codec_type,sample_rate,channels:format=format_name,duration,size",
        "-of",
        "json",
        "-i",
        path,
    ]
}

pub fn parse_metadata(input: &[u8]) -> Result<AudioMetadata> {
    let probe: Probe = serde_json::from_slice(input).map_err(|_| AudioError::InvalidMetadata)?;

    if probe.streams.len() != 1 {
        return Err(AudioError::InvalidStreamCount)
    }

    let stream = &probe.streams[0];

    if stream.codec_type != "audio" || stream.codec_name != CODEC {
        return Err(AudioError::InvalidCodec)
    }

    if probe.format.format_name != CONTAINER {
        return Err(AudioError::InvalidContainer)
    }

    let sample_rate =
        stream.sample_rate.parse::<u32>().map_err(|_| AudioError::InvalidSampleRate)?;

    if sample_rate != SAMPLE_RATE {
        return Err(AudioError::InvalidSampleRate)
    }

    if stream.channels != CHANNELS {
        return Err(AudioError::InvalidChannels)
    }

    let duration = probe.format.duration.parse::<f64>().map_err(|_| AudioError::InvalidDuration)?;

    if !duration.is_finite() || duration <= 0.0 {
        return Err(AudioError::InvalidDuration)
    }

    if duration > DEFAULT_MAX_DURATION as f64 {
        return Err(AudioError::DurationExceeded)
    }

    let size = probe.format.size.parse::<u64>().map_err(|_| AudioError::InvalidSize)?;

    if size == 0 {
        return Err(AudioError::InvalidSize)
    }

    Ok(AudioMetadata { duration: duration.ceil() as u64, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::json!({
            "streams": [
                {
                    "codec_name": "vorbis",
                    "codec_type": "audio",
                    "sample_rate": "48000",
                    "channels": 2
                }
            ],
            "format": {
                "format_name": "ogg",
                "duration": "5.000000",
                "size": "19695"
            }
        })
    }

    fn parse(value: serde_json::Value) -> Result<AudioMetadata> {
        parse_metadata(&serde_json::to_vec(&value).unwrap())
    }

    #[test]
    fn accepts_valid_audio_metadata() {
        assert_eq!(parse(fixture()).unwrap(), AudioMetadata { duration: 5, size: 19695 });
    }

    #[test]
    fn rejects_invalid_json() {
        assert_eq!(parse_metadata(b"invalid json"), Err(AudioError::InvalidMetadata));
    }

    #[test]
    fn rejects_missing_streams() {
        let mut value = fixture();

        value["streams"] = serde_json::json!([]);

        assert_eq!(parse(value), Err(AudioError::InvalidStreamCount));
    }

    #[test]
    fn rejects_multiple_streams() {
        let mut value = fixture();
        let stream = value["streams"][0].clone();

        value["streams"].as_array_mut().unwrap().push(stream);

        assert_eq!(parse(value), Err(AudioError::InvalidStreamCount));
    }

    #[test]
    fn rejects_non_audio_stream() {
        let mut value = fixture();

        value["streams"][0]["codec_type"] = "video".into();

        assert_eq!(parse(value), Err(AudioError::InvalidCodec));
    }

    #[test]
    fn rejects_unsupported_codec() {
        let mut value = fixture();

        value["streams"][0]["codec_name"] = "opus".into();

        assert_eq!(parse(value), Err(AudioError::InvalidCodec));
    }

    #[test]
    fn rejects_unsupported_container() {
        let mut value = fixture();

        value["format"]["format_name"] = "webm".into();

        assert_eq!(parse(value), Err(AudioError::InvalidContainer));
    }

    #[test]
    fn rejects_incorrect_sample_rate() {
        let mut value = fixture();

        value["streams"][0]["sample_rate"] = "44100".into();

        assert_eq!(parse(value), Err(AudioError::InvalidSampleRate));
    }

    #[test]
    fn rejects_invalid_sample_rate() {
        let mut value = fixture();

        value["streams"][0]["sample_rate"] = "invalid".into();

        assert_eq!(parse(value), Err(AudioError::InvalidSampleRate));
    }

    #[test]
    fn rejects_incorrect_channel_count() {
        let mut value = fixture();

        value["streams"][0]["channels"] = 1.into();

        assert_eq!(parse(value), Err(AudioError::InvalidChannels));
    }

    #[test]
    fn rejects_invalid_duration() {
        for duration in ["0", "-1", "NaN", "inf", "invalid"] {
            let mut value = fixture();

            value["format"]["duration"] = duration.into();

            assert_eq!(parse(value), Err(AudioError::InvalidDuration));
        }
    }

    #[test]
    fn rounds_fractional_duration_up() {
        let mut value = fixture();

        value["format"]["duration"] = "5.25".into();

        assert_eq!(parse(value).unwrap().duration, 6);
    }

    #[test]
    fn accepts_maximum_duration() {
        let mut value = fixture();

        value["format"]["duration"] = DEFAULT_MAX_DURATION.to_string().into();

        assert_eq!(parse(value).unwrap().duration, 7200);
    }

    #[test]
    fn rejects_duration_above_limit() {
        let mut value = fixture();

        value["format"]["duration"] = "7200.01".into();

        assert_eq!(parse(value), Err(AudioError::DurationExceeded));
    }

    #[test]
    fn rejects_invalid_file_size() {
        for size in ["0", "-1", "invalid"] {
            let mut value = fixture();

            value["format"]["size"] = size.into();

            assert_eq!(parse(value), Err(AudioError::InvalidSize));
        }
    }

    #[test]
    fn constructs_probe_arguments() {
        let args = probe_args("/work/track.part");

        assert!(args.contains(&"-show_entries"));
        assert!(args.contains(&"json"));

        assert!(args.windows(2).any(|args| { args == ["-protocol_whitelist", "file"] }));

        assert_eq!(&args[args.len() - 2..], &["-i", "/work/track.part"]);
    }
}
