use std::collections::HashSet;

use thiserror::Error;
use url::{Host, Url};

const MAX_URL_LEN: usize = 512;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SourceError {
    #[error("Invalid source URL")]
    InvalidUrl,

    #[error("Source URL is too long")]
    UrlTooLong,

    #[error("Only HTTPS source URLs are supported")]
    UnsupportedScheme,

    #[error("Source URLs must not contain credentials")]
    CredentialsNotAllowed,

    #[error("Invalid source hostname")]
    InvalidHost,

    #[error("Unsupported source provider")]
    UnsupportedProvider,

    #[error("Nonstandard source ports are not supported")]
    UnsupportedPort,
}

pub type Result<T> = std::result::Result<T, SourceError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceUrl {
    url: Url,
}

impl SourceUrl {
    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }
}

pub struct SourcePolicy {
    allowed_hosts: HashSet<String>,
}

impl SourcePolicy {
    pub fn new(allowed_hosts: Vec<String>) -> Self {
        Self {
            allowed_hosts: allowed_hosts
                .into_iter()
                .map(|host| host.to_ascii_lowercase())
                .collect(),
        }
    }

    pub fn supported_providers(&self) -> Vec<&'static str> {
        let mut providers = Vec::new();

        if self.allowed_hosts.contains("www.youtube.com") {
            providers.push("YouTube");
        }

        if self.allowed_hosts.contains("soundcloud.com") {
            providers.push("SoundCloud");
        }

        providers
    }

    pub fn validate(&self, input: &str) -> Result<SourceUrl> {
        if input.len() > MAX_URL_LEN {
            return Err(SourceError::UrlTooLong)
        }

        if input.is_empty() ||
            input.chars().any(|c| c.is_whitespace() || c.is_control()) ||
            input.contains('\\')
        {
            return Err(SourceError::InvalidUrl)
        }

        let mut url = Url::parse(input).map_err(|_| SourceError::InvalidUrl)?;

        if url.scheme() != "https" {
            return Err(SourceError::UnsupportedScheme)
        }

        if !url.username().is_empty() || url.password().is_some() {
            return Err(SourceError::CredentialsNotAllowed)
        }

        if url.port_or_known_default() != Some(443) {
            return Err(SourceError::UnsupportedPort)
        }

        let Some(Host::Domain(host)) = url.host() else { return Err(SourceError::InvalidHost) };

        if !host.contains('.') ||
            host.ends_with('.') ||
            host == "localhost" ||
            host.ends_with(".localhost") ||
            host.ends_with(".local") ||
            host.ends_with(".internal") ||
            host.ends_with(".home.arpa")
        {
            return Err(SourceError::InvalidHost)
        }

        if !self.allowed_hosts.contains(host) {
            return Err(SourceError::UnsupportedProvider)
        }

        if matches!(host, "www.youtube.com" | "youtube.com" | "youtu.be") {
            url = self.normalize_youtube(&url)?;
        } else if matches!(host, "soundcloud.com" | "www.soundcloud.com") {
            url = self.normalize_soundcloud(&url)?;
        } else if host == "on.soundcloud.com" {
            url = self.normalize_soundcloud_share(&url)?;
        }

        url.set_fragment(None);

        if url.as_str().len() > MAX_URL_LEN {
            return Err(SourceError::UrlTooLong)
        }

        Ok(SourceUrl { url })
    }

    fn normalize_soundcloud_share(&self, url: &Url) -> Result<Url> {
        if !self.allowed_hosts.contains("soundcloud.com") {
            return Err(SourceError::UnsupportedProvider)
        }

        let token = url.path().strip_prefix('/').ok_or(SourceError::InvalidUrl)?;
        let token = token.strip_suffix('/').unwrap_or(token);

        if token.is_empty() ||
            token.len() > 128 ||
            !token.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            return Err(SourceError::InvalidUrl)
        }

        if url.query_pairs().any(|(key, _)| key == "secret_token") {
            return Err(SourceError::InvalidUrl)
        }

        Url::parse(&format!("https://on.soundcloud.com/{token}"))
            .map_err(|_| SourceError::InvalidUrl)
    }

    fn normalize_soundcloud(&self, url: &Url) -> Result<Url> {
        if !self.allowed_hosts.contains("soundcloud.com") {
            return Err(SourceError::UnsupportedProvider)
        }

        let path = url.path().strip_prefix('/').ok_or(SourceError::InvalidUrl)?;
        let path = path.strip_suffix('/').unwrap_or(path);

        let segments: Vec<_> = path.split('/').collect();

        if segments.len() != 2 {
            return Err(SourceError::InvalidUrl)
        }

        let valid_segment = |segment: &str| {
            !segment.is_empty() &&
                segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        };

        if !segments.iter().all(|segment| valid_segment(segment)) {
            return Err(SourceError::InvalidUrl)
        }

        if matches!(
            segments[0],
            "discover" | "search" | "stream" | "upload" | "you" | "settings" | "charts"
        ) || matches!(
            segments[1],
            "sets" |
                "tracks" |
                "albums" |
                "reposts" |
                "likes" |
                "following" |
                "followers" |
                "popular-tracks"
        ) {
            return Err(SourceError::InvalidUrl)
        }

        if url.query_pairs().any(|(key, _)| key == "secret_token") {
            return Err(SourceError::InvalidUrl)
        }

        Url::parse(&format!("https://soundcloud.com/{}/{}", segments[0], segments[1]))
            .map_err(|_| SourceError::InvalidUrl)
    }

    fn normalize_youtube(&self, url: &Url) -> Result<Url> {
        if !self.allowed_hosts.contains("www.youtube.com") {
            return Err(SourceError::UnsupportedProvider)
        }

        let video_id = match url.host_str() {
            Some("youtu.be") => url.path().trim_start_matches('/').to_owned(),

            Some("youtube.com" | "www.youtube.com") => {
                if url.path() != "/watch" {
                    return Err(SourceError::InvalidUrl)
                }

                let mut ids = url
                    .query_pairs()
                    .filter(|(key, _)| key == "v")
                    .map(|(_, value)| value.into_owned());

                let id = ids.next().ok_or(SourceError::InvalidUrl)?;

                if ids.next().is_some() {
                    return Err(SourceError::InvalidUrl)
                }

                id
            }

            _ => return Err(SourceError::UnsupportedProvider),
        };

        if video_id.len() != 11 ||
            !video_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(SourceError::InvalidUrl)
        }

        Url::parse(&format!("https://www.youtube.com/watch?v={video_id}"))
            .map_err(|_| SourceError::InvalidUrl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> SourcePolicy {
        SourcePolicy::new(vec!["example.org".into(), "music.example.org".into()])
    }

    #[test]
    fn accepts_allowed_source() {
        let source = policy().validate("https://example.org/track").unwrap();

        assert_eq!(source.as_str(), "https://example.org/track");
    }

    #[test]
    fn accepts_explicitly_allowed_subdomain() {
        assert!(policy().validate("https://music.example.org/track").is_ok());
    }

    #[test]
    fn preserves_path_and_query_case() {
        let source = policy().validate("https://example.org/Track?ID=ABC").unwrap();

        assert_eq!(source.as_str(), "https://example.org/Track?ID=ABC");
    }

    #[test]
    fn normalizes_hostname() {
        let source = policy().validate("https://EXAMPLE.ORG/track").unwrap();

        assert_eq!(source.as_str(), "https://example.org/track");
    }

    #[test]
    fn removes_fragment() {
        let source = policy().validate("https://example.org/track#section").unwrap();

        assert_eq!(source.as_str(), "https://example.org/track");
    }

    #[test]
    fn rejects_unsupported_schemes() {
        for input in [
            "http://example.org/track",
            "ftp://example.org/track",
            "file:///etc/passwd",
            "data:text/plain,hello",
        ] {
            assert_eq!(policy().validate(input), Err(SourceError::UnsupportedScheme));
        }
    }

    #[test]
    fn rejects_credentials() {
        for input in ["https://alice@example.org/track", "https://alice:password@example.org/track"]
        {
            assert_eq!(policy().validate(input), Err(SourceError::CredentialsNotAllowed));
        }
    }

    #[test]
    fn rejects_ip_addresses() {
        for input in [
            "https://127.0.0.1/track",
            "https://192.168.1.1/track",
            "https://169.254.169.254/track",
            "https://[::1]/track",
            "https://2130706433/track",
        ] {
            assert_eq!(policy().validate(input), Err(SourceError::InvalidHost));
        }
    }

    #[test]
    fn rejects_local_hostnames() {
        for input in [
            "https://localhost/track",
            "https://server.local/track",
            "https://server.internal/track",
            "https://server.home.arpa/track",
            "https://server.localhost/track",
        ] {
            assert_eq!(policy().validate(input), Err(SourceError::InvalidHost));
        }
    }

    #[test]
    fn rejects_unsupported_providers() {
        assert_eq!(
            policy().validate("https://unsupported.org/track"),
            Err(SourceError::UnsupportedProvider)
        );
    }

    #[test]
    fn rejects_hostname_suffix_tricks() {
        for input in [
            "https://example.org.evil.org/track",
            "https://fake-example.org/track",
            "https://unlisted.example.org/track",
        ] {
            assert_eq!(policy().validate(input), Err(SourceError::UnsupportedProvider));
        }
    }

    #[test]
    fn rejects_nonstandard_ports() {
        assert_eq!(
            policy().validate("https://example.org:8080/track"),
            Err(SourceError::UnsupportedPort)
        );
    }

    #[test]
    fn accepts_standard_https_port() {
        assert!(policy().validate("https://example.org:443/track").is_ok());
    }

    #[test]
    fn rejects_malformed_urls() {
        for input in ["", "not-a-url", "example.org/track", "https://"] {
            assert_eq!(policy().validate(input), Err(SourceError::InvalidUrl));
        }
    }

    #[test]
    fn rejects_whitespace_and_control_characters() {
        for input in [
            "https://example.org/a b",
            "https://example.org/a\nb",
            "https://example.org/a\rb",
            "https://example.org/a\tb",
            "https://example.org\\track",
        ] {
            assert_eq!(policy().validate(input), Err(SourceError::InvalidUrl));
        }
    }

    #[test]
    fn rejects_oversized_urls() {
        let input = format!("https://example.org/{}", "a".repeat(MAX_URL_LEN));

        assert_eq!(policy().validate(&input), Err(SourceError::UrlTooLong));
    }

    #[test]
    fn rejects_sources_with_empty_allowlist() {
        let policy = SourcePolicy::new(Vec::new());

        assert_eq!(
            policy.validate("https://example.org/track"),
            Err(SourceError::UnsupportedProvider)
        );
    }

    fn youtube_policy() -> SourcePolicy {
        SourcePolicy::new(vec!["www.youtube.com".into(), "youtube.com".into(), "youtu.be".into()])
    }

    #[test]
    fn normalizes_short_youtube_url() {
        let source =
            youtube_policy().validate("https://youtu.be/-ydQ-qPD324?si=DUFOZ7qvdGGAukPs").unwrap();

        assert_eq!(source.as_str(), "https://www.youtube.com/watch?v=-ydQ-qPD324");
    }

    #[test]
    fn normalizes_youtube_hostname() {
        let source = youtube_policy().validate("https://youtube.com/watch?v=EEd1tVAJFiU").unwrap();

        assert_eq!(source.as_str(), "https://www.youtube.com/watch?v=EEd1tVAJFiU");
    }

    #[test]
    fn removes_youtube_tracking_parameters() {
        let source = youtube_policy()
            .validate("https://www.youtube.com/watch?v=EEd1tVAJFiU&si=test&t=30&list=test")
            .unwrap();

        assert_eq!(source.as_str(), "https://www.youtube.com/watch?v=EEd1tVAJFiU");
    }

    #[test]
    fn normalizes_equivalent_youtube_urls() {
        let policy = youtube_policy();

        let short = policy.validate("https://youtu.be/EEd1tVAJFiU").unwrap();

        let full = policy.validate("https://www.youtube.com/watch?v=EEd1tVAJFiU").unwrap();

        assert_eq!(short, full);
    }

    #[test]
    fn rejects_invalid_youtube_video_ids() {
        let policy = youtube_policy();

        for input in [
            "https://youtu.be/short",
            "https://youtu.be/EEd1tVAJFiU/extra",
            "https://youtu.be/EEd1tVAJFi!",
            "https://www.youtube.com/watch?v=",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?v=EEd1tVAJFiU&v=3xt8Mp8oWzc",
        ] {
            assert_eq!(policy.validate(input), Err(SourceError::InvalidUrl));
        }
    }

    #[test]
    fn rejects_youtube_playlist_url() {
        assert_eq!(
            youtube_policy().validate("https://www.youtube.com/playlist?list=example"),
            Err(SourceError::InvalidUrl)
        );
    }

    #[test]
    fn rejects_unapproved_youtube_alias() {
        let policy = SourcePolicy::new(vec!["www.youtube.com".into()]);

        assert_eq!(
            policy.validate("https://youtu.be/EEd1tVAJFiU"),
            Err(SourceError::UnsupportedProvider)
        );
    }

    #[test]
    fn rejects_unapproved_canonical_youtube_host() {
        let policy = SourcePolicy::new(vec!["youtu.be".into()]);

        assert_eq!(
            policy.validate("https://youtu.be/EEd1tVAJFiU"),
            Err(SourceError::UnsupportedProvider)
        );
    }

    fn soundcloud_policy() -> SourcePolicy {
        SourcePolicy::new(vec![
            "soundcloud.com".into(),
            "www.soundcloud.com".into(),
            "on.soundcloud.com".into(),
        ])
    }

    #[test]
    fn accepts_soundcloud_share_url() {
        let source = soundcloud_policy().validate("https://on.soundcloud.com/AbCd1234").unwrap();

        assert_eq!(source.as_str(), "https://on.soundcloud.com/AbCd1234");
    }

    #[test]
    fn removes_soundcloud_share_tracking_parameters() {
        let source = soundcloud_policy()
            .validate("https://on.soundcloud.com/AbCd1234?utm_source=clipboard")
            .unwrap();

        assert_eq!(source.as_str(), "https://on.soundcloud.com/AbCd1234");
    }

    #[test]
    fn removes_soundcloud_personalized_playlist_identity() {
        let source = soundcloud_policy()
            .validate(
                "https://soundcloud.com/artist/track?\
                 in_system_playlist=personalized-tracks%3A%3Aexample-user%3A123456",
            )
            .unwrap();

        assert_eq!(source.as_str(), "https://soundcloud.com/artist/track");
    }

    #[test]
    fn rejects_invalid_soundcloud_share_urls() {
        let policy = soundcloud_policy();

        for input in [
            "https://on.soundcloud.com/",
            "https://on.soundcloud.com/abc/def",
            "https://on.soundcloud.com/abc%20def",
            "https://on.soundcloud.com/abc?secret_token=private",
        ] {
            assert_eq!(policy.validate(input), Err(SourceError::InvalidUrl));
        }
    }

    #[test]
    fn rejects_share_without_canonical_soundcloud_host() {
        let policy = SourcePolicy::new(vec!["on.soundcloud.com".into()]);

        assert_eq!(
            policy.validate("https://on.soundcloud.com/AbCd1234"),
            Err(SourceError::UnsupportedProvider)
        );
    }

    #[test]
    fn accepts_soundcloud_track() {
        let source =
            soundcloud_policy().validate("https://soundcloud.com/artist/example-track").unwrap();

        assert_eq!(source.as_str(), "https://soundcloud.com/artist/example-track");
    }

    #[test]
    fn normalizes_soundcloud_sharing_url() {
        let source = soundcloud_policy()
            .validate(
                "https://www.soundcloud.com/artist/example-track/?si=test&utm_source=clipboard",
            )
            .unwrap();

        assert_eq!(source.as_str(), "https://soundcloud.com/artist/example-track");
    }

    #[test]
    fn rejects_non_track_soundcloud_urls() {
        let policy = soundcloud_policy();

        for input in [
            "https://soundcloud.com/artist",
            "https://soundcloud.com/artist/sets",
            "https://soundcloud.com/artist/sets/playlist",
            "https://soundcloud.com/artist/tracks",
            "https://soundcloud.com/artist/likes",
            "https://soundcloud.com/artist/track/s-private",
            "https://soundcloud.com/artist/track?secret_token=test",
            "https://soundcloud.com/search/tracks",
            "https://soundcloud.com/artist//track",
        ] {
            assert_eq!(policy.validate(input), Err(SourceError::InvalidUrl));
        }
    }

    #[test]
    fn rejects_unapproved_canonical_soundcloud_host() {
        let policy = SourcePolicy::new(vec!["www.soundcloud.com".into()]);

        assert_eq!(
            policy.validate("https://www.soundcloud.com/artist/example-track"),
            Err(SourceError::UnsupportedProvider)
        );
    }

    #[test]
    fn normalizes_equivalent_soundcloud_urls() {
        let policy = soundcloud_policy();

        let canonical = policy.validate("https://soundcloud.com/artist/track").unwrap();

        let shared = policy
            .validate("https://www.soundcloud.com/artist/track?utm_source=clipboard")
            .unwrap();

        assert_eq!(canonical, shared);
    }
}
