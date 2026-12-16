use serde::Deserialize;

use crate::{
    resolver::{MetadataPolicy, ResolveError, Result, TrackMetadata},
    source::SourceUrl,
};

#[derive(Debug, Deserialize)]
struct Metadata {
    #[serde(rename = "_type")]
    kind: Option<String>,
    extractor_key: Option<String>,
    id: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    uploader: Option<String>,
    duration: Option<f64>,
    is_live: Option<bool>,
    live_status: Option<String>,
}

pub struct YtDlp {
    policy: MetadataPolicy,
}

impl Default for YtDlp {
    fn default() -> Self {
        Self::new(MetadataPolicy::default())
    }
}

impl YtDlp {
    pub fn new(policy: MetadataPolicy) -> Self {
        Self { policy }
    }

    pub fn metadata_args<'a>(&self, source: &'a SourceUrl) -> Vec<&'a str> {
        vec![
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-cache-dir",
            "--no-cookies",
            "--no-cookies-from-browser",
            "--no-playlist",
            "--skip-download",
            "--dump-single-json",
            "--socket-timeout",
            "15",
            "--retries",
            "1",
            "--extractor-retries",
            "1",
            "--",
            source.as_str(),
        ]
    }

    pub fn parse_metadata(&self, input: &[u8]) -> Result<TrackMetadata> {
        let metadata: Metadata =
            serde_json::from_slice(input).map_err(|_| ResolveError::InvalidMetadata("json"))?;

        match metadata.kind.as_deref() {
            Some("playlist" | "multi_video") => return Err(ResolveError::Playlist),
            None | Some("video") => {}
            _ => return Err(ResolveError::InvalidMetadata("type")),
        }

        if metadata.is_live == Some(true) ||
            matches!(
                metadata.live_status.as_deref(),
                Some("is_live" | "is_upcoming" | "post_live")
            )
        {
            return Err(ResolveError::LiveStream)
        }

        let provider = metadata
            .extractor_key
            .ok_or(ResolveError::InvalidMetadata("provider"))?
            .to_ascii_lowercase();

        let source_id = metadata.id.ok_or(ResolveError::InvalidMetadata("source_id"))?;

        let title = metadata.title.ok_or(ResolveError::InvalidMetadata("title"))?;

        let artist = metadata
            .artist
            .filter(|value| !value.trim().is_empty())
            .or_else(|| metadata.uploader.filter(|value| !value.trim().is_empty()));

        let duration = metadata.duration.ok_or(ResolveError::InvalidMetadata("duration"))?;

        if !duration.is_finite() || duration <= 0.0 || duration >= u64::MAX as f64 {
            return Err(ResolveError::InvalidMetadata("duration"))
        }

        let track = TrackMetadata::new(provider, source_id, title, artist, duration.ceil() as u64)?;

        self.policy.validate(&track)?;

        Ok(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{resolver::DEFAULT_MAX_DURATION, source::SourcePolicy};

    fn fixture() -> serde_json::Value {
        serde_json::json!({
            "extractor_key": "Youtube",
            "id": "example-track",
            "title": "Example Track",
            "artist": "Example Artist",
            "uploader": "Example Channel",
            "duration": 240.0,
            "is_live": false,
            "live_status": "not_live"
        })
    }

    fn parse(value: serde_json::Value) -> Result<TrackMetadata> {
        let input = serde_json::to_vec(&value).unwrap();

        YtDlp::default().parse_metadata(&input)
    }

    #[test]
    fn parses_track_metadata() {
        let track = parse(fixture()).unwrap();

        assert_eq!(track.provider(), "youtube");
        assert_eq!(track.source_id(), "example-track");
        assert_eq!(track.title(), "Example Track");
        assert_eq!(track.artist(), Some("Example Artist"));
        assert_eq!(track.duration(), 240);
    }

    #[test]
    fn accepts_explicit_video_type() {
        let mut value = fixture();

        value["_type"] = "video".into();

        assert!(parse(value).is_ok());
    }

    #[test]
    fn normalizes_provider_name() {
        let mut value = fixture();

        value["extractor_key"] = "Soundcloud".into();

        assert_eq!(parse(value).unwrap().provider(), "soundcloud");
    }

    #[test]
    fn prefers_artist_over_uploader() {
        let track = parse(fixture()).unwrap();

        assert_eq!(track.artist(), Some("Example Artist"));
    }

    #[test]
    fn falls_back_to_uploader() {
        let mut value = fixture();

        value["artist"] = serde_json::Value::Null;

        assert_eq!(parse(value).unwrap().artist(), Some("Example Channel"));
    }

    #[test]
    fn ignores_empty_artist() {
        let mut value = fixture();

        value["artist"] = " ".into();

        assert_eq!(parse(value).unwrap().artist(), Some("Example Channel"));
    }

    #[test]
    fn accepts_missing_artist_and_uploader() {
        let mut value = fixture();

        value.as_object_mut().unwrap().remove("artist");
        value.as_object_mut().unwrap().remove("uploader");

        assert_eq!(parse(value).unwrap().artist(), None);
    }

    #[test]
    fn accepts_unicode_metadata() {
        let mut value = fixture();

        value["title"] = "夜の音楽".into();
        value["artist"] = "Björk".into();

        let track = parse(value).unwrap();

        assert_eq!(track.title(), "夜の音楽");
        assert_eq!(track.artist(), Some("Björk"));
    }

    #[test]
    fn rejects_invalid_json() {
        let result = YtDlp::default().parse_metadata(b"invalid json");

        assert_eq!(result, Err(ResolveError::InvalidMetadata("json")));
    }

    #[test]
    fn rejects_missing_provider() {
        let mut value = fixture();

        value.as_object_mut().unwrap().remove("extractor_key");

        assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("provider")));
    }

    #[test]
    fn rejects_missing_source_id() {
        let mut value = fixture();

        value.as_object_mut().unwrap().remove("id");

        assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("source_id")));
    }

    #[test]
    fn rejects_missing_title() {
        let mut value = fixture();

        value.as_object_mut().unwrap().remove("title");

        assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("title")));
    }

    #[test]
    fn rejects_missing_duration() {
        let mut value = fixture();

        value.as_object_mut().unwrap().remove("duration");

        assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("duration")));
    }

    #[test]
    fn rejects_invalid_duration() {
        for duration in [0.0, -1.0] {
            let mut value = fixture();

            value["duration"] = duration.into();

            assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("duration")));
        }
    }

    #[test]
    fn rounds_fractional_duration_up() {
        let mut value = fixture();

        value["duration"] = 240.5.into();

        assert_eq!(parse(value).unwrap().duration(), 241);
    }

    #[test]
    fn accepts_maximum_duration() {
        let mut value = fixture();

        value["duration"] = DEFAULT_MAX_DURATION.into();

        assert_eq!(parse(value).unwrap().duration(), DEFAULT_MAX_DURATION);
    }

    #[test]
    fn rejects_duration_above_limit() {
        let mut value = fixture();

        value["duration"] = (DEFAULT_MAX_DURATION as f64 + 0.1).into();

        assert_eq!(parse(value), Err(ResolveError::DurationExceeded));
    }

    #[test]
    fn rejects_live_stream() {
        let mut value = fixture();

        value["is_live"] = true.into();

        assert_eq!(parse(value), Err(ResolveError::LiveStream));
    }

    #[test]
    fn rejects_active_and_unfinished_live_statuses() {
        for status in ["is_live", "is_upcoming", "post_live"] {
            let mut value = fixture();

            value["live_status"] = status.into();

            assert_eq!(parse(value), Err(ResolveError::LiveStream));
        }
    }

    #[test]
    fn accepts_recorded_live_performance() {
        let mut value = fixture();

        value["live_status"] = "was_live".into();

        assert!(parse(value).is_ok());
    }

    #[test]
    fn rejects_playlist() {
        let mut value = fixture();

        value["_type"] = "playlist".into();

        assert_eq!(parse(value), Err(ResolveError::Playlist));
    }

    #[test]
    fn rejects_multi_video_source() {
        let mut value = fixture();

        value["_type"] = "multi_video".into();

        assert_eq!(parse(value), Err(ResolveError::Playlist));
    }

    #[test]
    fn rejects_unresolved_url_result() {
        let mut value = fixture();

        value["_type"] = "url".into();

        assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("type")));
    }

    #[test]
    fn rejects_control_characters_in_title() {
        let mut value = fixture();

        value["title"] = "Example\r\nTrack".into();

        assert_eq!(parse(value), Err(ResolveError::InvalidMetadata("title")));
    }

    #[test]
    fn enforces_custom_duration_policy() {
        let adapter = YtDlp::new(MetadataPolicy::new(120));

        let input = serde_json::to_vec(&fixture()).unwrap();

        assert_eq!(adapter.parse_metadata(&input), Err(ResolveError::DurationExceeded));
    }

    #[test]
    fn constructs_metadata_arguments() {
        let policy = SourcePolicy::new(vec!["example.org".into()]);
        let source = policy.validate("https://example.org/Track?ID=ABC").unwrap();

        let adapter = YtDlp::default();
        let args = adapter.metadata_args(&source);

        assert!(args.contains(&"--ignore-config"));
        assert!(args.contains(&"--no-plugin-dirs"));
        assert!(args.contains(&"--no-cache-dir"));
        assert!(args.contains(&"--no-cookies"));
        assert!(args.contains(&"--no-cookies-from-browser"));
        assert!(args.contains(&"--no-playlist"));
        assert!(args.contains(&"--skip-download"));
        assert!(args.contains(&"--dump-single-json"));

        assert_eq!(&args[args.len() - 2..], &["--", "https://example.org/Track?ID=ABC"]);
    }
}
