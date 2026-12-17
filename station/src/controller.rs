use tracing::error;

use crate::{
    catalog::SharedCatalog,
    commands::Command,
    database::{Admission, SkipOutcome, VoteOutcome, SKIP_THRESHOLD},
    request::{RequestError, RequestService},
    router::{Route, Router},
    session::IncomingMessage,
    source::SourceError,
};

const QUEUE_DISPLAY_LIMIT: u32 = 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Response {
    pub channel: String,
    pub body: String,
}

pub struct Controller {
    listen_url: Option<String>,
    native_listen_url: Option<String>,
    router: Router,
    requests: RequestService,
    catalog: SharedCatalog,
}

impl Controller {
    pub fn new(router: Router, requests: RequestService) -> Self {
        Self {
            router,
            requests,
            listen_url: None,
            native_listen_url: None,
            catalog: SharedCatalog::default(),
        }
    }

    pub fn with_catalog(mut self, catalog: SharedCatalog) -> Self {
        self.catalog = catalog;
        self
    }

    pub fn with_listen_url(mut self, address: &str) -> Result<Self, &'static str> {
        let url = url::Url::parse(address).map_err(|_| "Invalid listening URL")?;

        if !matches!(url.scheme(), "http" | "https") ||
            url.host_str().is_none() ||
            !url.username().is_empty() ||
            url.password().is_some() ||
            url.query().is_some() ||
            url.fragment().is_some() ||
            address.len() > 200 ||
            address.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("Invalid listening URL")
        }

        self.listen_url = Some(url.to_string());

        Ok(self)
    }

    #[cfg(feature = "p2p")]
    pub fn with_native_listen_url(mut self, address: &str) -> Result<Self, &'static str> {
        let url = url::Url::parse(address).map_err(|_| "Invalid native listening URL")?;

        if url.scheme() != "tor" || address.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("Invalid native listening URL")
        }

        let url = crate::p2p::onion::normalize_endpoint(&url)
            .map_err(|_| "Invalid native listening URL")?;

        self.native_listen_url = Some(url.to_string());

        Ok(self)
    }

    pub fn handle(&mut self, message: &IncomingMessage) -> Option<Response> {
        let body = match self.router.route(message) {
            Route::Ignore => return None,
            Route::Invalid(err) => err.to_string(),
            Route::HomeChannelOnly => {
                format!("Use this command in {}.", self.router.home_channel())
            }
            Route::Execute(command) => self.execute(command, &message.nickname),
        };

        Some(Response { channel: message.channel.clone(), body })
    }

    fn supported_sources(&self) -> String {
        let providers = self.requests.supported_providers();

        if providers.is_empty() {
            return "No supported music providers configured.".into()
        }

        format!("Supported music sources: {}.", providers.join(", "))
    }

    fn execute(&mut self, command: Command, nickname: &str) -> String {
        match command {
            Command::Help => format!(
                "Radio commands: !listen, !now, !vote <track-id>, !skip.\n\
                 In {}: !request <url>, !queue.\n\
                 {}\n\
                 Use !listen help for listening instructions.",
                self.router.home_channel(),
                self.supported_sources()
            ),
            Command::Listen => self.listen("default"),
            Command::ListenBrowser => self.listen("browser"),
            Command::ListenMpv => self.listen("mpv"),
            Command::ListenFfplay => self.listen("ffplay"),
            Command::ListenVlc => self.listen("vlc"),
            Command::ListenNative => self.listen("native"),
            Command::ListenHelp => self.listen("help"),
            Command::Request { url } => self.submit_request(&url, nickname),
            Command::Queue => self.queue(),
            Command::Now => self.now(),
            Command::Skip => self.skip(nickname),
            Command::Vote { track_id } => self.vote(track_id, nickname),
        }
    }

    fn listen(&self, player: &str) -> String {
        if player == "native" {
            return match &self.native_listen_url {
                Some(address) => format!(
                    "Native DarkFi Radio:\n\
                    {address}\n\
                    Open Radio in DarkFi, paste the endpoint and press PLAY."
                ),

                None => "Native listening is not available yet.".into(),
            }
        }
        if player == "help" {
            return format!(
                "Listening options:\n\
                 !listen browser - Tor Browser\n\
                 !listen mpv - MPV through curl and Tor\n\
                 !listen ffplay - FFplay with torsocks\n\
                 !listen vlc - Experimental\n\
                 !listen native - Native DarkFi Radio\n\
                 Terminal players require a running Tor SOCKS proxy \
                 on 127.0.0.1:9050.\n\
                 {}\n\
                 Use !request <url> in {} with a public track URL. \
                 Playlists and private tracks are not supported.\n\
                 For your privacy, remove tracking parameters from URLs \
                 before posting them in IRC.",
                self.supported_sources(),
                self.router.home_channel()
            )
        }

        let Some(address) = &self.listen_url else {
            if player == "default" && self.native_listen_url.is_some() {
                return self.listen("native")
            }

            return "Remote listening is not available yet.".into()
        };

        let stream = format!("{}/radio.ogg", address.trim_end_matches('/'));

        let stream = format!("'{}'", stream.replace('\'', "'\\''"));

        match player {
            "default" => {
                let mut response = format!(
                    "DRK Radio | Community-operated radio\n\
                    Tor Browser: {address}\n\
                    Terminal: !listen mpv | !listen ffplay\n\
                    More information: !listen help"
                );

                if let Some(native) = &self.native_listen_url {
                    response.push_str(&format!("\nNative DarkFi: {native}"));
                }

                response
            }

            "browser" => format!("Open in Tor Browser: {address}"),

            "mpv" => format!(
                "curl -fsS --socks5-hostname 127.0.0.1:9050 \
                 {stream} | mpv --no-video --no-ytdl -"
            ),

            "ffplay" => format!("torsocks ffplay -nodisp {stream}"),

            "vlc" => "VLC support is experimental. \
                 Use !listen mpv or !listen ffplay for now."
                .into(),

            _ => "Usage: !listen [browser|mpv|ffplay|vlc|native|help]".into(),
        }
    }

    fn submit_request(&mut self, url: &str, nickname: &str) -> String {
        match self.requests.submit(url, nickname) {
            Ok(Admission::Accepted(id)) => {
                format!("Request #{id} accepted. Pending source resolution.")
            }
            Ok(Admission::Duplicate(id)) => {
                format!("Track already requested as #{id}.")
            }
            Ok(Admission::QueueFull) => "Request queue is full.".into(),
            Ok(Admission::UserLimitReached) => format!(
                "You already have {} queued requests. Please wait until one starts playing.",
                self.requests.max_outstanding()
            ),
            Err(RequestError::Source(SourceError::UnsupportedProvider)) => {
                format!(
                    "Unsupported music source. {} \
                     Use a direct public track URL.",
                    self.supported_sources()
                )
            }
            Err(RequestError::Source(SourceError::InvalidUrl)) => {
                format!(
                    "Invalid track URL. {} \
                     Use a direct public track URL, not a playlist or profile.",
                    self.supported_sources()
                )
            }
            Err(RequestError::Source(err)) => err.to_string(),
            Err(err) => {
                error!("Request submission failed: {err}");
                "Unable to store request.".into()
            }
        }
    }

    fn queue(&self) -> String {
        let requests = match self.requests.ranked_queue(QUEUE_DISPLAY_LIMIT + 1) {
            Ok(requests) => requests,
            Err(err) => {
                error!("Queue retrieval failed: {err}");
                return "Unable to retrieve queue.".into()
            }
        };

        if requests.is_empty() {
            let catalog = self.catalog.lock().unwrap();

            if catalog.upcoming.is_empty() {
                return "No pending requests.".into()
            }

            let mut lines = vec!["No pending community requests. Auto DJ preview:".to_owned()];

            for (index, track) in catalog.upcoming.iter().take(5).enumerate() {
                let mut end = track.title.len().min(200);

                while !track.title.is_char_boundary(end) {
                    end -= 1;
                }

                let suffix = if end < track.title.len() { "..." } else { "" };

                lines.push(format!(
                    "{}. #{} {}{} | {}:{:02} | {} votes",
                    index + 1,
                    track.id,
                    &track.title[..end],
                    suffix,
                    track.duration / 60,
                    track.duration % 60,
                    track.votes,
                ));
            }

            lines.push("Use !vote <track-id> to prioritize a recording.".into());

            return lines.join("\n")
        }

        let truncated = requests.len() > QUEUE_DISPLAY_LIMIT as usize;

        let mut lines = vec![if truncated {
            format!("Upcoming tracks (next {QUEUE_DISPLAY_LIMIT}):")
        } else {
            format!("Upcoming tracks ({}):", requests.len())
        }];

        for (index, entry) in requests.iter().take(QUEUE_DISPLAY_LIMIT as usize).enumerate() {
            let request = &entry.request;

            let state = match request.status.as_str() {
                "pending" => "Pending",
                "resolving" => "Resolving",
                "resolved" => "Preparing",
                "ready" => "Ready",
                _ => "Unknown",
            };

            let metadata = match self.requests.resolved_request(request.id) {
                Ok(metadata) => metadata,
                Err(err) => {
                    error!("Queue metadata retrieval failed: {err}");
                    None
                }
            };

            let position = index + 1;

            let line = if let Some(track) = metadata {
                let title = track.metadata.title();
                let duration = track.metadata.duration();

                let mut end = title.len().min(200);

                while !title.is_char_boundary(end) {
                    end -= 1;
                }

                let suffix = if end < title.len() { "..." } else { "" };

                format!(
                    "{position}. #{} | {}{} | {}:{:02} | {state} | +{}",
                    request.id,
                    &title[..end],
                    suffix,
                    duration / 60,
                    duration % 60,
                    entry.votes,
                )
            } else {
                format!(
                    "{position}. #{} | Awaiting metadata | {state} | +{}",
                    request.id, entry.votes,
                )
            };

            lines.push(line);
        }

        lines.join("\n")
    }
}

impl Controller {
    fn vote(&mut self, id: u64, nickname: &str) -> String {
        match self.requests.vote(id, nickname) {
            Ok(VoteOutcome::Accepted(count)) => {
                format!("Vote recorded for #{id}. Votes: {count}.")
            }

            Ok(VoteOutcome::Duplicate(count)) => {
                format!("Already voted for #{id}. Votes: {count}.")
            }

            Ok(VoteOutcome::NotFound) => {
                format!("Track #{id} not found.")
            }

            Ok(VoteOutcome::NotEligible) => {
                format!("Track #{id} is no longer eligible for voting.")
            }

            Ok(VoteOutcome::InvalidVoter) => "Invalid voter.".into(),

            Err(err) => {
                error!("Vote submission failed: {err}");
                "Unable to record vote.".into()
            }
        }
    }
}

impl Controller {
    pub fn now(&self) -> String {
        match self.requests.current_track() {
            Ok(Some(track)) => {
                let duration = track.metadata.duration();
                let minutes = duration / 60;
                let seconds = duration % 60;

                let prefix = format!("Playing now: #{} ", track.request_id);
                let suffix = format!(" [{minutes}:{seconds:02}]");

                let limit = 300usize.saturating_sub(prefix.len() + suffix.len());

                let title = track.metadata.title();
                let mut end = title.len().min(limit);

                while !title.is_char_boundary(end) {
                    end -= 1;
                }

                format!("{prefix}{}{suffix}", &title[..end])
            }

            Ok(None) => "Nothing is playing.".into(),

            Err(err) => {
                error!("Current track retrieval failed: {err}");
                "Unable to retrieve current track.".into()
            }
        }
    }

    fn skip(&mut self, nickname: &str) -> String {
        match self.requests.skip_vote(nickname) {
            Ok(SkipOutcome::Accepted(count)) => {
                format!("Skip vote recorded. Votes: {count}/{SKIP_THRESHOLD}.")
            }

            Ok(SkipOutcome::Duplicate(count)) => {
                format!("Already voted to skip. Votes: {count}/{SKIP_THRESHOLD}.")
            }

            Ok(SkipOutcome::Requested) => "Skip threshold reached. Skip requested.".into(),

            Ok(SkipOutcome::AlreadyRequested) => "Skip already requested.".into(),

            Ok(SkipOutcome::NothingPlaying) => "Nothing is playing.".into(),

            Ok(SkipOutcome::InvalidVoter) => "Invalid voter.".into(),

            Err(err) => {
                error!("Skip vote submission failed: {err}");
                "Unable to record skip vote.".into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{database::Database, source::SourcePolicy};

    fn controller_with_capacity(capacity: u32) -> Controller {
        Controller::new(
            Router::new("#drk-radio".into(), vec!["#random".into()]),
            RequestService::new(
                Database::open_in_memory().unwrap(),
                SourcePolicy::new(vec!["example.org".into()]),
                capacity,
            ),
        )
    }

    fn controller() -> Controller {
        controller_with_capacity(100)
    }

    fn message(channel: &str, body: &str) -> IncomingMessage {
        IncomingMessage { nickname: "alice".into(), channel: channel.into(), body: body.into() }
    }

    #[test]
    fn ignores_ordinary_conversation() {
        assert_eq!(controller().handle(&message("#drk-radio", "hello")), None);
    }

    #[test]
    fn ignores_unknown_commands() {
        assert_eq!(controller().handle(&message("#drk-radio", "!unknown")), None);
    }

    #[test]
    fn ignores_unconfigured_channels() {
        assert_eq!(controller().handle(&message("#other", "!now")), None);
    }

    #[test]
    fn replies_to_source_channel() {
        assert_eq!(
            controller().handle(&message("#random", "!now")),
            Some(Response { channel: "#random".into(), body: "Nothing is playing.".into() })
        );
    }

    #[test]
    fn reports_invalid_command() {
        assert_eq!(
            controller().handle(&message("#drk-radio", "!request")),
            Some(Response { channel: "#drk-radio".into(), body: "Usage: !request <url>".into() })
        );
    }

    #[test]
    fn redirects_restricted_command() {
        assert_eq!(
            controller().handle(&message("#random", "!queue")),
            Some(Response {
                channel: "#random".into(),
                body: "Use this command in #drk-radio.".into(),
            })
        );
    }

    #[test]
    fn accepts_and_persists_request() {
        let mut controller = controller();

        let response = controller
            .handle(&message("#drk-radio", "!request https://example.org/track"))
            .unwrap();

        assert_eq!(response.body, "Request #1 accepted. Pending source resolution.");

        let requests = controller.requests.pending_requests(10).unwrap();

        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].id, 1);
        assert_eq!(requests[0].requested_by, "alice");
        assert_eq!(requests[0].status, "pending");
    }

    #[test]
    fn reports_empty_queue() {
        let response = controller().handle(&message("#drk-radio", "!queue")).unwrap();

        assert_eq!(response.body, "No pending requests.");
    }

    #[test]
    fn reports_autodj_when_community_queue_is_empty() {
        let catalog = SharedCatalog::default();

        catalog.lock().unwrap().upcoming.push(crate::catalog::CatalogTrack {
            id: 42,
            title: "Example recording".into(),
            artist: None,
            duration: 180,
            votes: 2,
        });

        let mut controller = controller().with_catalog(catalog);

        let response = controller.handle(&message("#drk-radio", "!queue")).unwrap();

        assert!(response.body.contains("Auto DJ preview"));
        assert!(response.body.contains("Example recording"));
        assert!(response.body.contains("3:00"));
        assert!(response.body.contains("#42"));
        assert!(response.body.contains("2 votes"));
    }

    #[test]
    fn reports_missing_vote_target() {
        let response = controller().handle(&message("#random", "!vote 42")).unwrap();

        assert_eq!(response.body, "Track #42 not found.");
    }

    #[test]
    fn reports_no_track_to_skip() {
        let response = controller().handle(&message("#random", "!skip")).unwrap();

        assert_eq!(response.body, "Nothing is playing.");
    }

    #[test]
    fn help_contains_home_channel() {
        let response = controller().handle(&message("#random", "!help")).unwrap();

        assert!(response.body.contains("#drk-radio"));
        assert!(response.body.contains("!request"));
        assert!(response.body.contains("!vote"));
    }

    #[test]
    fn reports_duplicate_request() {
        let mut controller = controller();
        let request = message("#drk-radio", "!request https://example.org/track");

        controller.handle(&request).unwrap();

        let response = controller.handle(&request).unwrap();

        assert_eq!(response.body, "Track already requested as #1.");
        assert_eq!(controller.requests.pending_requests(10).unwrap().len(), 1);
    }

    #[test]
    fn reports_full_queue() {
        let mut controller = controller_with_capacity(1);

        controller.handle(&message("#drk-radio", "!request https://example.org/first")).unwrap();

        let response = controller
            .handle(&message("#drk-radio", "!request https://example.org/second"))
            .unwrap();

        assert_eq!(response.body, "Request queue is full.");
    }

    #[test]
    fn rejects_invalid_source() {
        let mut controller = controller();

        let response =
            controller.handle(&message("#drk-radio", "!request http://example.org/track")).unwrap();

        assert_eq!(response.body, "Only HTTPS source URLs are supported");
        assert!(controller.requests.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn rejects_unsupported_provider() {
        let mut controller = controller();

        let response = controller
            .handle(&message("#drk-radio", "!request https://unsupported.org/track"))
            .unwrap();

        assert!(response.body.contains("Unsupported music source."));
        assert!(response.body.contains("No supported music providers configured."));
        assert!(controller.requests.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn lists_pending_requests() {
        let mut controller = controller();

        for url in ["https://example.org/first", "https://example.org/second"] {
            controller.handle(&message("#drk-radio", &format!("!request {url}"))).unwrap();
        }

        let response = controller.handle(&message("#drk-radio", "!queue")).unwrap();

        assert_eq!(
            response.body,
            "Upcoming tracks (2):\n\
             1. #1 | Awaiting metadata | Pending | +0\n\
             2. #2 | Awaiting metadata | Pending | +0"
        );
    }

    #[test]
    fn limits_queue_response() {
        let mut controller = controller();

        for id in 1..=11 {
            let mut request =
                message("#drk-radio", &format!("!request https://example.org/track/{id}"));

            request.nickname = format!("user{}", (id - 1) / 5);

            controller.handle(&request).unwrap();
        }

        let response = controller.handle(&message("#drk-radio", "!queue")).unwrap();

        let mut expected = vec!["Upcoming tracks (next 10):".to_owned()];

        for id in 1..=10 {
            expected.push(format!("{id}. #{id} | Awaiting metadata | Pending | +0"));
        }

        assert_eq!(response.body, expected.join("\n"));
    }

    #[test]
    fn does_not_insert_request_from_interaction_channel() {
        let mut controller = controller();

        let response =
            controller.handle(&message("#random", "!request https://example.org/track")).unwrap();

        assert_eq!(response.body, "Use this command in #drk-radio.");
        assert!(controller.requests.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn does_not_confirm_failed_insertion() {
        let mut controller = controller();
        let mut request = message("#drk-radio", "!request https://example.org/track");

        request.nickname.clear();

        let response = controller.handle(&request).unwrap();

        assert_eq!(response.body, "Unable to store request.");
        assert!(controller.requests.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn accepts_vote_from_interaction_channel() {
        let mut controller = controller();

        controller.handle(&message("#drk-radio", "!request https://example.org/track")).unwrap();

        let response = controller.handle(&message("#random", "!vote 1")).unwrap();

        assert_eq!(response.channel, "#random");
        assert_eq!(response.body, "Vote recorded for #1. Votes: 1.");
    }

    #[test]
    fn rejects_duplicate_vote_across_channels() {
        let mut controller = controller();

        controller.handle(&message("#drk-radio", "!request https://example.org/track")).unwrap();

        controller.handle(&message("#random", "!vote 1")).unwrap();

        let response = controller.handle(&message("#drk-radio", "!vote 1")).unwrap();

        assert_eq!(response.body, "Already voted for #1. Votes: 1.");
    }

    #[test]
    fn displays_queue_in_vote_order() {
        let mut controller = controller();

        for url in ["https://example.org/first", "https://example.org/second"] {
            controller.handle(&message("#drk-radio", &format!("!request {url}"))).unwrap();
        }

        controller.handle(&message("#random", "!vote 2")).unwrap();

        let response = controller.handle(&message("#drk-radio", "!queue")).unwrap();

        assert_eq!(
            response.body,
            "Upcoming tracks (2):\n\
             1. #2 | Awaiting metadata | Pending | +1\n\
             2. #1 | Awaiting metadata | Pending | +0"
        );
    }

    #[test]
    fn rejects_vote_from_unconfigured_channel() {
        let mut controller = controller();

        controller.handle(&message("#drk-radio", "!request https://example.org/track")).unwrap();

        assert_eq!(controller.handle(&message("#other", "!vote 1")), None);

        let response = controller.handle(&message("#drk-radio", "!queue")).unwrap();

        assert_eq!(
            response.body,
            "Upcoming tracks (1):\n\
             1. #1 | Awaiting metadata | Pending | +0"
        );
    }

    #[test]
    fn handles_vote_id_outside_sqlite_range() {
        let response =
            controller().handle(&message("#random", "!vote 18446744073709551615")).unwrap();

        assert_eq!(response.body, "Track #18446744073709551615 not found.");
    }

    #[test]
    fn reports_unconfigured_listening_address() {
        let response = controller().handle(&message("#drk-radio", "!listen")).unwrap();

        assert_eq!(response.body, "Remote listening is not available yet.");
    }

    #[test]
    fn reports_configured_listening_address() {
        let mut controller = controller().with_listen_url("http://127.0.0.1:8000/").unwrap();

        let response = controller.handle(&message("#drk-radio", "!listen")).unwrap();

        assert!(response.body.contains("http://127.0.0.1:8000/"));
        assert!(response.body.contains("!listen mpv"));
        assert!(response.body.contains("!listen ffplay"));
        assert!(response.body.contains("!listen help"));
    }

    #[test]
    fn reports_mpv_listening_command() {
        let mut controller = controller().with_listen_url("http://example.org/").unwrap();

        let response = controller.handle(&message("#drk-radio", "!listen mpv")).unwrap();

        assert_eq!(
            response.body,
            "curl -fsS --socks5-hostname 127.0.0.1:9050 \
             'http://example.org/radio.ogg' | mpv --no-video --no-ytdl -"
        );
    }

    #[test]
    fn reports_ffplay_listening_command() {
        let mut controller = controller().with_listen_url("http://example.org/").unwrap();

        let response = controller.handle(&message("#drk-radio", "!listen ffplay")).unwrap();

        assert_eq!(
            response.body,
            "torsocks ffplay -nodisp \
             'http://example.org/radio.ogg'"
        );
    }

    #[test]
    fn reports_browser_listening_address() {
        let mut controller = controller().with_listen_url("http://example.org/").unwrap();

        let response = controller.handle(&message("#drk-radio", "!listen browser")).unwrap();

        assert_eq!(response.body, "Open in Tor Browser: http://example.org/");
    }

    #[test]
    fn reports_unconfigured_native_listening_address() {
        let response = controller().handle(&message("#drk-radio", "!listen native")).unwrap();

        assert_eq!(response.body, "Native listening is not available yet.");
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn reports_configured_native_listening_address() {
        let address = "tor://vcwrq6zbfuhy2sdtcitmx3kr6vocadids5nxxrjmkxi56qfryx2gpnad.onion:19080";

        let mut controller = controller().with_native_listen_url(address).unwrap();

        for command in ["!listen", "!listen native"] {
            let response = controller.handle(&message("#drk-radio", command)).unwrap();

            assert!(response.body.contains(address));
        }
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn advertises_http_and_native_listening_addresses() {
        let native = "tor://vcwrq6zbfuhy2sdtcitmx3kr6vocadids5nxxrjmkxi56qfryx2gpnad.onion:19080";

        let mut controller = controller()
            .with_listen_url("http://example.org/")
            .unwrap()
            .with_native_listen_url(native)
            .unwrap();

        let response = controller.handle(&message("#drk-radio", "!listen")).unwrap();

        assert!(response.body.contains("http://example.org/"));
        assert!(response.body.contains(native));
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn rejects_invalid_native_listening_addresses() {
        for address in ["http://example.org/", "tcp://127.0.0.1:19080", "tor://example.org:19080"] {
            assert!(controller().with_native_listen_url(address).is_err());
        }
    }

    #[test]
    fn reports_listening_help() {
        let response = controller().handle(&message("#drk-radio", "!listen help")).unwrap();

        assert!(response.body.contains("!listen mpv"));
        assert!(response.body.contains("!listen ffplay"));
        assert!(response.body.contains("127.0.0.1:9050"));
    }

    #[test]
    fn advertises_only_configured_providers() {
        let mut controller = Controller::new(
            Router::new("#drk-radio".into(), vec![]),
            RequestService::new(
                Database::open_in_memory().unwrap(),
                SourcePolicy::new(vec!["soundcloud.com".into()]),
                100,
            ),
        );

        for command in ["!help", "!listen help"] {
            let response = controller.handle(&message("#drk-radio", command)).unwrap();

            assert!(response.body.contains("SoundCloud"));
            assert!(!response.body.contains("YouTube"));
        }
    }

    #[test]
    fn advertises_multiple_configured_providers() {
        let mut controller = Controller::new(
            Router::new("#drk-radio".into(), vec![]),
            RequestService::new(
                Database::open_in_memory().unwrap(),
                SourcePolicy::new(vec!["www.youtube.com".into(), "soundcloud.com".into()]),
                100,
            ),
        );

        let response = controller.handle(&message("#drk-radio", "!help")).unwrap();

        assert!(response.body.contains("Supported music sources: YouTube, SoundCloud."));
    }

    #[test]
    fn unsupported_source_reports_configured_providers() {
        let mut controller = Controller::new(
            Router::new("#drk-radio".into(), vec![]),
            RequestService::new(
                Database::open_in_memory().unwrap(),
                SourcePolicy::new(vec!["soundcloud.com".into()]),
                100,
            ),
        );

        let response = controller
            .handle(&message("#drk-radio", "!request https://unsupported.org/track"))
            .unwrap();

        assert!(response.body.contains("Unsupported music source."));
        assert!(response.body.contains("SoundCloud"));
        assert!(!response.body.contains("YouTube"));

        assert!(controller.requests.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn rejects_invalid_listening_addresses() {
        for address in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://user:password@example.org/",
            "http://example.org/\r\n",
        ] {
            assert!(controller().with_listen_url(address).is_err());
        }
    }
}
