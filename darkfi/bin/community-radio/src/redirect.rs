use std::{
    path::Path,
    time::{Duration, Instant},
};

use thiserror::Error;
use url::Url;

use crate::{
    process::ProcessRunner,
    sandbox::Sandbox,
    source::{SourcePolicy, SourceUrl},
};

const CURL_BIN: &str = "/usr/bin/curl";
const MAX_REDIRECTS: usize = 3;
const REDIRECT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT: usize = 4096;

#[derive(Debug, Error)]
pub enum RedirectError {
    #[error("SoundCloud share link resolution failed")]
    BackendFailure,

    #[error("Invalid SoundCloud redirect destination")]
    InvalidDestination,

    #[error("SoundCloud redirect limit exceeded")]
    RedirectLimit,

    #[error("SoundCloud share link resolution timed out")]
    Timeout,
}

pub struct RedirectResolver {
    certificate_bundle: std::path::PathBuf,
}

impl RedirectResolver {
    pub fn new(certificate_bundle: &Path) -> Self {
        Self { certificate_bundle: certificate_bundle.to_path_buf() }
    }

    pub fn resolve(
        &self,
        source: &SourceUrl,
        policy: &SourcePolicy,
    ) -> Result<SourceUrl, RedirectError> {
        let mut current = source.clone();
        let started = Instant::now();

        for _ in 0..MAX_REDIRECTS {
            if !Self::is_share(&current) {
                return Ok(current)
            }

            let remaining = REDIRECT_TIMEOUT
                .checked_sub(started.elapsed())
                .filter(|duration| !duration.is_zero())
                .ok_or(RedirectError::Timeout)?;

            let timeout = format!("{:.3}", remaining.as_secs_f64());

            let sandbox = Sandbox::online(
                ProcessRunner::new(remaining, MAX_OUTPUT, MAX_OUTPUT),
                &self.certificate_bundle,
            );

            let args = [
                "--disable",
                "--silent",
                "--show-error",
                "--head",
                "--proto",
                "=https",
                "--noproxy",
                "*",
                "--max-time",
                &timeout,
                "--cacert",
                "/etc/ssl/cert.pem",
                "--output",
                "/dev/null",
                "--write-out",
                "%{http_code}\n%{redirect_url}",
                "--",
                current.as_str(),
            ];

            let output = sandbox.run(Path::new(CURL_BIN), &args).map_err(|err| match err {
                crate::process::ProcessError::Timeout => RedirectError::Timeout,
                _ => RedirectError::BackendFailure,
            })?;

            if !output.status.success() {
                return Err(RedirectError::BackendFailure)
            }

            current = Self::parse_redirect(&output.stdout, policy)?;
        }

        if Self::is_share(&current) {
            return Err(RedirectError::RedirectLimit)
        }

        Ok(current)
    }

    pub fn is_share(source: &SourceUrl) -> bool {
        Url::parse(source.as_str())
            .ok()
            .and_then(|url| url.host_str().map(|host| host == "on.soundcloud.com"))
            .unwrap_or(false)
    }

    fn parse_redirect(output: &[u8], policy: &SourcePolicy) -> Result<SourceUrl, RedirectError> {
        let output = std::str::from_utf8(output).map_err(|_| RedirectError::InvalidDestination)?;

        let (status, destination) =
            output.split_once('\n').ok_or(RedirectError::InvalidDestination)?;

        if !matches!(status, "301" | "302" | "303" | "307" | "308") {
            return Err(RedirectError::InvalidDestination)
        }

        let url = Url::parse(destination).map_err(|_| RedirectError::InvalidDestination)?;

        if !matches!(
            url.host_str(),
            Some("soundcloud.com" | "www.soundcloud.com" | "on.soundcloud.com")
        ) {
            return Err(RedirectError::InvalidDestination)
        }

        policy.validate(destination).map_err(|_| RedirectError::InvalidDestination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> SourcePolicy {
        SourcePolicy::new(vec![
            "soundcloud.com".into(),
            "www.soundcloud.com".into(),
            "on.soundcloud.com".into(),
            "www.youtube.com".into(),
        ])
    }

    #[test]
    fn recognizes_soundcloud_share() {
        let source = policy().validate("https://on.soundcloud.com/AbCd1234").unwrap();

        assert!(RedirectResolver::is_share(&source));
    }

    #[test]
    fn recognizes_direct_track() {
        let source = policy().validate("https://soundcloud.com/artist/track").unwrap();

        assert!(!RedirectResolver::is_share(&source));
    }

    #[test]
    fn accepts_canonical_redirect() {
        let source = RedirectResolver::parse_redirect(
            b"302\nhttps://soundcloud.com/artist/track",
            &policy(),
        )
        .unwrap();

        assert_eq!(source.as_str(), "https://soundcloud.com/artist/track");
    }

    #[test]
    fn strips_personalized_redirect_parameters() {
        let source = RedirectResolver::parse_redirect(
            b"302\nhttps://soundcloud.com/artist/track?\
              in_system_playlist=example-user&si=tracking",
            &policy(),
        )
        .unwrap();

        assert_eq!(source.as_str(), "https://soundcloud.com/artist/track");
    }

    #[test]
    fn accepts_intermediate_share_redirect() {
        let source = RedirectResolver::parse_redirect(
            b"302\nhttps://on.soundcloud.com/AnotherToken",
            &policy(),
        )
        .unwrap();

        assert!(RedirectResolver::is_share(&source));
    }

    #[test]
    fn rejects_unsafe_redirect_destinations() {
        for destination in [
            "http://soundcloud.com/artist/track",
            "https://127.0.0.1/track",
            "https://localhost/track",
            "https://soundcloud.com.example.org/artist/track",
            "https://www.youtube.com/watch?v=EEd1tVAJFiU",
            "https://user@soundcloud.com/artist/track",
            "https://soundcloud.com:8443/artist/track",
            "file:///etc/passwd",
        ] {
            let output = format!("302\n{destination}");

            assert!(RedirectResolver::parse_redirect(output.as_bytes(), &policy(),).is_err());
        }
    }

    #[test]
    fn rejects_non_track_redirects() {
        for destination in [
            "https://soundcloud.com/discover/sets/personalized-tracks",
            "https://soundcloud.com/artist/sets/playlist",
            "https://soundcloud.com/artist",
            "https://soundcloud.com/artist/track?secret_token=private",
        ] {
            let output = format!("302\n{destination}");

            assert!(RedirectResolver::parse_redirect(output.as_bytes(), &policy(),).is_err());
        }
    }

    #[test]
    fn rejects_invalid_redirect_responses() {
        for output in ["", "200\nhttps://soundcloud.com/artist/track", "404\n", "302\n", "302"] {
            assert!(RedirectResolver::parse_redirect(output.as_bytes(), &policy(),).is_err());
        }
    }
}
