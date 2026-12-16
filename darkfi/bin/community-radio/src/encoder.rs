use crate::audio::{BITRATE, CHANNELS, SAMPLE_RATE};

pub struct Encoder {
    sample_rate: String,
    channels: String,
}

impl Default for Encoder {
    fn default() -> Self {
        Self { sample_rate: SAMPLE_RATE.to_string(), channels: CHANNELS.to_string() }
    }
}

impl Encoder {
    pub fn arguments<'a>(&'a self, input: &'a str) -> Vec<&'a str> {
        vec![
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-xerror",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
            input,
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-vn",
            "-sn",
            "-dn",
            "-c:a",
            "libvorbis",
            "-b:a",
            BITRATE,
            "-ar",
            &self.sample_rate,
            "-ac",
            &self.channels,
            "-f",
            "ogg",
            "pipe:1",
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_first_audio_stream() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| args == ["-map", "0:a:0"]));
    }

    #[test]
    fn selects_vorbis_encoder() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| args == ["-c:a", "libvorbis"]));
    }

    #[test]
    fn configures_audio_bitrate() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| args == ["-b:a", BITRATE]));
    }

    #[test]
    fn configures_sample_rate() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| args == ["-ar", "48000"]));
    }

    #[test]
    fn configures_stereo_channels() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| args == ["-ac", "2"]));
    }

    #[test]
    fn excludes_non_audio_streams() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.contains(&"-vn"));
        assert!(args.contains(&"-sn"));
        assert!(args.contains(&"-dn"));
    }

    #[test]
    fn removes_source_metadata() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| args == ["-map_metadata", "-1"]));
        assert!(args.windows(2).any(|args| args == ["-map_chapters", "-1"]));
    }

    #[test]
    fn restricts_input_protocols() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.windows(2).any(|args| { args == ["-protocol_whitelist", "file,pipe"] }));
    }

    #[test]
    fn preserves_input_path() {
        let encoder = Encoder::default();
        let input = "/work/source file";

        let args = encoder.arguments(input);

        assert!(args.windows(2).any(|args| args == ["-i", input]));
    }

    #[test]
    fn supports_binary_input() {
        let encoder = Encoder::default();
        let args = encoder.arguments("pipe:0");

        assert!(args.windows(2).any(|args| args == ["-i", "pipe:0"]));
    }

    #[test]
    fn writes_ogg_to_stdout() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert_eq!(&args[args.len() - 3..], &["-f", "ogg", "pipe:1"]);
    }

    #[test]
    fn disables_interactive_input() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.contains(&"-nostdin"));
    }

    #[test]
    fn stops_on_encoding_errors() {
        let encoder = Encoder::default();
        let args = encoder.arguments("/work/source");

        assert!(args.contains(&"-xerror"));
    }
}
