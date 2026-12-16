use thiserror::Error;

use crate::source::SourceUrl;

const MAX_PROVIDER_LEN: usize = 64;
const MAX_SOURCE_ID_LEN: usize = 256;
const MAX_TITLE_LEN: usize = 256;
const MAX_ARTIST_LEN: usize = 128;

pub const DEFAULT_MAX_DURATION: u64 = 7200;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResolveError {
    #[error("Unsupported source provider")]
    UnsupportedProvider,

    #[error("Source is unavailable")]
    Unavailable,

    #[error("Source resolution timed out")]
    Timeout,

    #[error("Invalid track metadata: {0}")]
    InvalidMetadata(&'static str),

    #[error("Track duration exceeds the permitted limit")]
    DurationExceeded,

    #[error("Live streams are not supported")]
    LiveStream,

    #[error("Playlists are not supported")]
    Playlist,

    #[error("Source resolver failed")]
    BackendFailure,
}

pub type Result<T> = std::result::Result<T, ResolveError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMetadata {
    provider: String,
    source_id: String,
    title: String,
    artist: Option<String>,
    duration: u64,
}

impl TrackMetadata {
    pub fn new(
        provider: String,
        source_id: String,
        title: String,
        artist: Option<String>,
        duration: u64,
    ) -> Result<Self> {
        validate_text("provider", &provider, MAX_PROVIDER_LEN)?;
        validate_text("source_id", &source_id, MAX_SOURCE_ID_LEN)?;
        validate_text("title", &title, MAX_TITLE_LEN)?;

        if let Some(artist) = &artist {
            validate_text("artist", artist, MAX_ARTIST_LEN)?;
        }

        if duration == 0 {
            return Err(ResolveError::InvalidMetadata("duration"))
        }

        Ok(Self { provider, source_id, title, artist, duration })
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn source_id(&self) -> &str {
        &self.source_id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn artist(&self) -> Option<&str> {
        self.artist.as_deref()
    }

    pub fn duration(&self) -> u64 {
        self.duration
    }
}

pub struct MetadataPolicy {
    max_duration: u64,
}

impl Default for MetadataPolicy {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_DURATION)
    }
}

impl MetadataPolicy {
    pub fn new(max_duration: u64) -> Self {
        Self { max_duration }
    }

    pub fn validate(&self, metadata: &TrackMetadata) -> Result<()> {
        if metadata.duration() > self.max_duration {
            return Err(ResolveError::DurationExceeded)
        }

        Ok(())
    }
}

pub trait Resolver: Send + Sync {
    fn resolve(&self, source: &SourceUrl) -> Result<TrackMetadata>;
}

fn validate_text(field: &'static str, value: &str, max_len: usize) -> Result<()> {
    if value.trim().is_empty() || value.len() > max_len || value.chars().any(char::is_control) {
        return Err(ResolveError::InvalidMetadata(field))
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::source::SourcePolicy;

    fn metadata(duration: u64) -> Result<TrackMetadata> {
        TrackMetadata::new(
            "test".into(),
            "track-1".into(),
            "Example Track".into(),
            Some("Example Artist".into()),
            duration,
        )
    }

    #[test]
    fn accepts_valid_metadata() {
        let track = metadata(180).unwrap();

        assert_eq!(track.provider(), "test");
        assert_eq!(track.source_id(), "track-1");
        assert_eq!(track.title(), "Example Track");
        assert_eq!(track.artist(), Some("Example Artist"));
        assert_eq!(track.duration(), 180);
    }

    #[test]
    fn accepts_missing_artist() {
        let track =
            TrackMetadata::new("test".into(), "track-1".into(), "Example Track".into(), None, 180)
                .unwrap();

        assert_eq!(track.artist(), None);
    }

    #[test]
    fn accepts_unicode_metadata() {
        let track = TrackMetadata::new(
            "test".into(),
            "track-1".into(),
            "夜の音楽".into(),
            Some("Björk".into()),
            180,
        )
        .unwrap();

        assert_eq!(track.title(), "夜の音楽");
        assert_eq!(track.artist(), Some("Björk"));
    }

    #[test]
    fn rejects_empty_provider() {
        let result =
            TrackMetadata::new("".into(), "track-1".into(), "Example Track".into(), None, 180);

        assert_eq!(result, Err(ResolveError::InvalidMetadata("provider")));
    }

    #[test]
    fn rejects_empty_source_id() {
        let result =
            TrackMetadata::new("test".into(), "".into(), "Example Track".into(), None, 180);

        assert_eq!(result, Err(ResolveError::InvalidMetadata("source_id")));
    }

    #[test]
    fn rejects_empty_title() {
        let result = TrackMetadata::new("test".into(), "track-1".into(), " ".into(), None, 180);

        assert_eq!(result, Err(ResolveError::InvalidMetadata("title")));
    }

    #[test]
    fn rejects_empty_artist() {
        let result = TrackMetadata::new(
            "test".into(),
            "track-1".into(),
            "Example Track".into(),
            Some("".into()),
            180,
        );

        assert_eq!(result, Err(ResolveError::InvalidMetadata("artist")));
    }

    #[test]
    fn rejects_oversized_title() {
        let result = TrackMetadata::new(
            "test".into(),
            "track-1".into(),
            "a".repeat(MAX_TITLE_LEN + 1),
            None,
            180,
        );

        assert_eq!(result, Err(ResolveError::InvalidMetadata("title")));
    }

    #[test]
    fn rejects_control_characters() {
        let result = TrackMetadata::new(
            "test".into(),
            "track-1".into(),
            "Example\r\nTrack".into(),
            None,
            180,
        );

        assert_eq!(result, Err(ResolveError::InvalidMetadata("title")));
    }

    #[test]
    fn rejects_zero_duration() {
        assert_eq!(metadata(0), Err(ResolveError::InvalidMetadata("duration")));
    }

    #[test]
    fn accepts_duration_within_limit() {
        let policy = MetadataPolicy::new(300);

        assert!(policy.validate(&metadata(180).unwrap()).is_ok());
    }

    #[test]
    fn accepts_duration_at_limit() {
        let policy = MetadataPolicy::new(300);

        assert!(policy.validate(&metadata(300).unwrap()).is_ok());
    }

    #[test]
    fn rejects_duration_above_limit() {
        let policy = MetadataPolicy::new(300);

        assert_eq!(policy.validate(&metadata(301).unwrap()), Err(ResolveError::DurationExceeded));
    }

    #[test]
    fn enforces_default_duration_limit() {
        let policy = MetadataPolicy::default();

        assert!(policy.validate(&metadata(DEFAULT_MAX_DURATION).unwrap()).is_ok());

        assert_eq!(
            policy.validate(&metadata(DEFAULT_MAX_DURATION + 1).unwrap()),
            Err(ResolveError::DurationExceeded)
        );
    }

    struct TestResolver;

    impl Resolver for TestResolver {
        fn resolve(&self, source: &SourceUrl) -> Result<TrackMetadata> {
            if source.as_str() != "https://example.org/track" {
                return Err(ResolveError::Unavailable)
            }

            metadata(180)
        }
    }

    #[test]
    fn resolves_source_through_interface() {
        let policy = SourcePolicy::new(vec!["example.org".into()]);
        let source = policy.validate("https://example.org/track").unwrap();

        let resolver: &dyn Resolver = &TestResolver;
        let track = resolver.resolve(&source).unwrap();

        assert_eq!(track.title(), "Example Track");
        assert_eq!(track.duration(), 180);
    }

    #[test]
    fn propagates_resolution_failure() {
        let policy = SourcePolicy::new(vec!["example.org".into()]);
        let source = policy.validate("https://example.org/missing").unwrap();

        let resolver: &dyn Resolver = &TestResolver;

        assert_eq!(resolver.resolve(&source), Err(ResolveError::Unavailable));
    }
}
