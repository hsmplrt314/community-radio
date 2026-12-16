use std::path::Path;

use crate::{
    process::{ProcessError, ProcessOutput, ProcessRunner},
    resolver::{ResolveError, Resolver, Result, TrackMetadata},
    sandbox::Sandbox,
    source::SourceUrl,
    ytdlp::YtDlp,
};

const YTDLP_BIN: &str = "/usr/bin/yt-dlp";

pub struct Extractor {
    adapter: YtDlp,
    sandbox: Sandbox,
}

impl Default for Extractor {
    fn default() -> Self {
        Self::new(YtDlp::default(), Sandbox::new(ProcessRunner::default()))
    }
}

impl Extractor {
    pub fn new(adapter: YtDlp, sandbox: Sandbox) -> Self {
        Self { adapter, sandbox }
    }

    fn resolve_with<F>(&self, source: &SourceUrl, execute: F) -> Result<TrackMetadata>
    where
        F: FnOnce(&Path, &[&str]) -> std::result::Result<ProcessOutput, ProcessError>,
    {
        let args = self.adapter.metadata_args(source);

        let output = execute(Path::new(YTDLP_BIN), &args).map_err(|err| match err {
            ProcessError::Timeout => ResolveError::Timeout,
            _ => ResolveError::BackendFailure,
        })?;

        if !output.status.success() {
            return Err(ResolveError::BackendFailure)
        }

        self.adapter.parse_metadata(&output.stdout)
    }
}

impl Resolver for Extractor {
    fn resolve(&self, source: &SourceUrl) -> Result<TrackMetadata> {
        self.resolve_with(source, |executable, args| self.sandbox.run(executable, args))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    use crate::{resolver::MetadataPolicy, source::SourcePolicy};

    const METADATA: &[u8] = br#"{
        "extractor_key": "Youtube",
        "id": "example-track",
        "title": "Example Track",
        "artist": "Example Artist",
        "duration": 240,
        "is_live": false,
        "live_status": "not_live"
    }"#;

    fn source() -> SourceUrl {
        SourcePolicy::new(vec!["example.org".into()]).validate("https://example.org/track").unwrap()
    }

    fn output(code: i32, stdout: &[u8]) -> ProcessOutput {
        ProcessOutput {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
        }
    }

    #[test]
    fn resolves_metadata_from_process_output() {
        let extractor = Extractor::default();

        let track = extractor.resolve_with(&source(), |_, _| Ok(output(0, METADATA))).unwrap();

        assert_eq!(track.provider(), "youtube");
        assert_eq!(track.source_id(), "example-track");
        assert_eq!(track.title(), "Example Track");
        assert_eq!(track.artist(), Some("Example Artist"));
        assert_eq!(track.duration(), 240);
    }

    #[test]
    fn invokes_expected_executable() {
        let extractor = Extractor::default();

        extractor
            .resolve_with(&source(), |executable, _| {
                assert_eq!(executable, Path::new(YTDLP_BIN));

                Ok(output(0, METADATA))
            })
            .unwrap();
    }

    #[test]
    fn passes_controlled_arguments() {
        let extractor = Extractor::default();

        extractor
            .resolve_with(&source(), |_, args| {
                assert!(args.contains(&"--ignore-config"));
                assert!(args.contains(&"--no-playlist"));
                assert!(args.contains(&"--skip-download"));
                assert!(args.contains(&"--dump-single-json"));
                assert!(args.contains(&"--no-cookies"));

                assert_eq!(&args[args.len() - 2..], &["--", "https://example.org/track"]);

                Ok(output(0, METADATA))
            })
            .unwrap();
    }

    #[test]
    fn propagates_execution_timeout() {
        let result =
            Extractor::default().resolve_with(&source(), |_, _| Err(ProcessError::Timeout));

        assert_eq!(result, Err(ResolveError::Timeout));
    }

    #[test]
    fn rejects_oversized_process_output() {
        let result = Extractor::default()
            .resolve_with(&source(), |_, _| Err(ProcessError::OutputLimitExceeded));

        assert_eq!(result, Err(ResolveError::BackendFailure));
    }

    #[test]
    fn rejects_failed_process() {
        let result = Extractor::default().resolve_with(&source(), |_, _| Ok(output(1, METADATA)));

        assert_eq!(result, Err(ResolveError::BackendFailure));
    }

    #[test]
    fn rejects_invalid_process_metadata() {
        let result =
            Extractor::default().resolve_with(&source(), |_, _| Ok(output(0, b"invalid json")));

        assert_eq!(result, Err(ResolveError::InvalidMetadata("json")));
    }

    #[test]
    fn rejects_empty_process_output() {
        let result = Extractor::default().resolve_with(&source(), |_, _| Ok(output(0, b"")));

        assert_eq!(result, Err(ResolveError::InvalidMetadata("json")));
    }

    #[test]
    fn enforces_metadata_policy() {
        let extractor = Extractor::new(
            YtDlp::new(MetadataPolicy::new(120)),
            Sandbox::new(ProcessRunner::default()),
        );

        let result = extractor.resolve_with(&source(), |_, _| Ok(output(0, METADATA)));

        assert_eq!(result, Err(ResolveError::DurationExceeded));
    }

    #[test]
    fn implements_resolver_interface() {
        fn assert_resolver<T: Resolver>() {}

        assert_resolver::<Extractor>();
    }
}
