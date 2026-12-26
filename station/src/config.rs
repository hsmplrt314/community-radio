use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::error::{Error, Result};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub irc: IrcConfig,
    pub storage: StorageConfig,
    pub broadcast: BroadcastConfig,
    pub native: Option<NativeConfig>,
    pub requests: RequestConfig,
    pub announcements: AnnouncementConfig,
    pub idents: Option<community_radio::idents::IdentConfig>,
    pub media: MediaConfig,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IrcConfig {
    pub server: String,
    pub nickname: String,
    pub username: String,
    pub channel: String,
    pub interaction_channels: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageConfig {
    pub database: PathBuf,
    pub cache_dir: PathBuf,
    pub library_limit: usize,
    pub cache_capacity_gib: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BroadcastConfig {
    pub bind: std::net::SocketAddr,
    pub listen_url: Option<String>,
    pub station_name: Option<String>,
    pub max_listeners: usize,
    pub max_connections: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeConfig {
    pub bind: std::net::SocketAddr,
    #[cfg(feature = "p2p")]
    pub listen_url: Option<String>,
    pub max_listeners: usize,
    pub max_connections: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestConfig {
    pub queue_capacity: u32,
    pub max_outstanding_per_user: u32,
    pub prefetch_limit: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnouncementConfig {
    pub enabled: bool,
    pub channel: String,
    pub interval_seconds: u64,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaConfig {
    pub certificate_bundle: PathBuf,
    pub allowed_hosts: Vec<String>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)?;
        Self::parse(&contents)
    }

    fn parse(contents: &str) -> Result<Self> {
        let config: Self = toml::from_str(contents)?;
        config.validate()?;

        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        validate_irc_token("irc.server", &self.irc.server)?;
        validate_irc_token("irc.nickname", &self.irc.nickname)?;
        validate_irc_token("irc.username", &self.irc.username)?;

        if self.irc.nickname.len() > 32 ||
            !self
                .irc
                .nickname
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(Error::InvalidConfig("Invalid IRC nickname".into()))
        }

        validate_channel(&self.irc.channel)?;

        let mut channels = std::collections::HashSet::new();

        channels.insert(self.irc.channel.to_ascii_lowercase());

        for channel in &self.irc.interaction_channels {
            validate_channel(channel)?;

            if !channels.insert(channel.to_ascii_lowercase()) {
                return Err(Error::InvalidConfig(format!("Duplicate IRC channel: {channel}")))
            }
        }

        if self.storage.database.as_os_str().is_empty() {
            return Err(Error::InvalidConfig("storage.database must not be empty".into()))
        }

        if self.storage.cache_dir.as_os_str().is_empty() {
            return Err(Error::InvalidConfig("storage.cache_dir must not be empty".into()))
        }

        if !self.broadcast.bind.ip().is_loopback() || self.broadcast.bind.port() == 0 {
            return Err(Error::InvalidConfig(
                "Broadcast must use a nonzero loopback endpoint".into(),
            ))
        }

        if self.storage.library_limit == 0 ||
            self.storage.cache_capacity_gib == 0 ||
            self.storage.cache_capacity_gib > u64::MAX / (1024 * 1024 * 1024)
        {
            return Err(Error::InvalidConfig("Invalid library or cache capacity".into()))
        }

        if self.broadcast.max_listeners == 0 ||
            self.broadcast.max_connections <= self.broadcast.max_listeners
        {
            return Err(Error::InvalidConfig(
                "HTTP connection capacity must exceed listener capacity".into(),
            ))
        }

        if let Some(native) = &self.native {
            if !native.bind.ip().is_loopback() || native.bind.port() == 0 {
                return Err(Error::InvalidConfig(
                    "Native broadcasting requires a nonzero loopback endpoint".into(),
                ))
            }

            if native.max_listeners == 0 || native.max_connections <= native.max_listeners {
                return Err(Error::InvalidConfig(
                    "Native connection capacity must exceed listener capacity".into(),
                ))
            }

            if native.bind.port() == self.broadcast.bind.port() {
                return Err(Error::InvalidConfig(
                    "HTTP and native broadcasting require separate ports".into(),
                ))
            }

            #[cfg(feature = "p2p")]
            if let Some(address) = &native.listen_url {
                let url = url::Url::parse(address)
                    .map_err(|_| Error::InvalidConfig("Invalid native listening URL".into()))?;

                if url.scheme() != "tor" ||
                    address.chars().any(|c| c.is_control() || c.is_whitespace())
                {
                    return Err(Error::InvalidConfig("Invalid native listening URL".into()))
                }

                community_radio::p2p::onion::normalize_endpoint(&url)
                    .map_err(|_| Error::InvalidConfig("Invalid native listening URL".into()))?;
            }

            #[cfg(not(feature = "p2p"))]
            return Err(Error::InvalidConfig("Native broadcasting requires the p2p feature".into()))
        }

        if self.requests.queue_capacity == 0 ||
            self.requests.max_outstanding_per_user == 0 ||
            self.requests.prefetch_limit == 0 ||
            self.requests.max_outstanding_per_user > self.requests.queue_capacity ||
            self.requests.prefetch_limit > self.requests.queue_capacity
        {
            return Err(Error::InvalidConfig("Invalid request capacity limits".into()))
        }

        if !(60..=86400).contains(&self.announcements.interval_seconds) {
            return Err(Error::InvalidConfig(
                "Announcement interval must be between 60 and 86400 seconds".into(),
            ))
        }

        if self.announcements.enabled {
            validate_channel(&self.announcements.channel)?;

            if !channels.contains(&self.announcements.channel.to_ascii_lowercase()) {
                return Err(Error::InvalidConfig(
                    "Announcement channel must be a joined channel".into(),
                ))
            }

            if self.announcements.message.trim().is_empty() ||
                self.announcements.message.chars().any(|c| c.is_control() && c != '\n')
            {
                return Err(Error::InvalidConfig("Invalid announcement message".into()))
            }

            for line in self.announcements.message.lines() {
                if line.trim().is_empty() {
                    continue
                }

                let expanded = line.replace("{now_playing}", &"x".repeat(300));

                if community_radio::irc::encode_privmsg(&self.announcements.channel, &expanded)
                    .is_err()
                {
                    return Err(Error::InvalidConfig(
                        "Announcement line exceeds IRC message limits".into(),
                    ))
                }
            }
        }

        if let Some(name) = &self.broadcast.station_name {
            if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                return Err(Error::InvalidConfig("Invalid broadcast station name".into()))
            }
        }

        if let Some(idents) = &self.idents {
            idents.validate().map_err(|err| Error::InvalidConfig(err.to_string()))?;
        }

        if !self.media.certificate_bundle.is_absolute() {
            return Err(Error::InvalidConfig("Certificate bundle must use an absolute path".into()))
        }

        if self.media.allowed_hosts.is_empty() ||
            self.media.allowed_hosts.iter().any(|host| {
                host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control())
            })
        {
            return Err(Error::InvalidConfig("Invalid media host allowlist".into()))
        }

        Ok(())
    }
}

fn validate_channel(channel: &str) -> Result<()> {
    validate_irc_token("IRC channel", channel)?;

    if !channel.starts_with('#') || channel.len() < 2 || channel.len() > 64 || channel.contains(',')
    {
        return Err(Error::InvalidConfig(format!("Invalid IRC channel: {channel}")))
    }

    if channel.eq_ignore_ascii_case("#dev") {
        return Err(Error::InvalidConfig("Radio must not join #dev".into()))
    }

    Ok(())
}

fn validate_irc_token(name: &str, value: &str) -> Result<()> {
    if value.is_empty() ||
        value.chars().any(|c| c.is_whitespace() || c.is_control()) ||
        value.starts_with(':')
    {
        return Err(Error::InvalidConfig(format!("{name} contains an invalid IRC token")))
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_CONFIG: &str = include_str!("../community_radio_config.toml");

    #[test]
    fn default_config_is_valid() {
        let config = Config::parse(DEFAULT_CONFIG).unwrap();

        assert_eq!(config.irc.nickname, "melobot");
        assert_eq!(config.irc.username, "community-radio");
        assert_eq!(config.irc.channel, "#music");
    }

    #[test]
    fn accepts_custom_station_limits() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.storage.library_limit = 10000;
        config.storage.cache_capacity_gib = 150;
        config.broadcast.max_listeners = 200;
        config.broadcast.max_connections = 256;
        config.requests.max_outstanding_per_user = 3;

        assert!(config.validate().is_ok());
    }

    #[test]
    fn rejects_zero_library_capacity() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.storage.library_limit = 0;

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_insufficient_http_capacity() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.broadcast.max_connections = config.broadcast.max_listeners;

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_excessive_request_limits() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.requests.max_outstanding_per_user = config.requests.queue_capacity + 1;

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_duplicate_interaction_channels() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#random".into(), "#RANDOM".into()];

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_development_channel() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#dev".into()];

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_unjoined_announcement_channel() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels.clear();
        config.announcements.enabled = true;

        assert!(config.validate().is_err());
    }

    #[test]
    fn accepts_configured_announcement_channel() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#random".into()];
        config.announcements.enabled = true;

        assert!(config.validate().is_ok());
    }

    #[test]
    fn accepts_multiline_announcement() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#random".into()];
        config.announcements.enabled = true;
        config.announcements.interval_seconds = 1800;
        config.announcements.message = "DRK Radio | Community-operated radio.\n\
             {now_playing}\n\
             Use !listen to tune in or join #drk-radio to request music."
            .into();

        assert!(config.validate().is_ok());
    }

    #[test]
    fn rejects_oversized_announcement_line() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#random".into()];
        config.announcements.enabled = true;
        config.announcements.message = "x".repeat(1024);

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_oversized_expanded_announcement() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#random".into()];
        config.announcements.enabled = true;
        config.announcements.message = "{now_playing} {now_playing}".into();

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_announcement_control_characters() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.irc.interaction_channels = vec!["#random".into()];
        config.announcements.enabled = true;
        config.announcements.message = "DRK Radio\r\nInvalid announcement".into();

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_excessive_announcement_interval() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.announcements.interval_seconds = u64::MAX;

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_public_broadcast_binding() {
        let mut config = Config::parse(DEFAULT_CONFIG).unwrap();

        config.broadcast.bind = "0.0.0.0:8000".parse().unwrap();

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_empty_username() {
        let contents = DEFAULT_CONFIG.replace("username = \"community-radio\"", "username = \"\"");

        assert!(Config::parse(&contents).is_err());
    }

    #[test]
    fn rejects_invalid_channel() {
        let contents = DEFAULT_CONFIG.replace("channel = \"#music\"", "channel = \"music\"");

        assert!(Config::parse(&contents).is_err());
    }

    #[test]
    fn rejects_multiple_channels() {
        let contents =
            DEFAULT_CONFIG.replace("channel = \"#music\"", "channel = \"#music,#general\"");

        assert!(Config::parse(&contents).is_err());
    }

    #[test]
    fn rejects_unknown_fields() {
        let contents = format!("{DEFAULT_CONFIG}\nunknown_field = true\n");

        assert!(Config::parse(&contents).is_err());
    }

    #[test]
    fn rejects_control_characters() {
        assert!(validate_irc_token("irc.nickname", "radio\r\nbot").is_err());
    }

    #[test]
    fn native_broadcasting_disabled_by_default() {
        let config = Config::parse(DEFAULT_CONFIG).unwrap();

        assert!(config.native.is_none());
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn accepts_native_broadcast_configuration() {
        let contents = format!(
            "{DEFAULT_CONFIG}\n[native]\n\
            bind = \"127.0.0.1:19080\"\n\
            max_listeners = 8\n\
            max_connections = 16\n"
        );

        assert!(Config::parse(&contents).is_ok());
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn rejects_conflicting_native_port() {
        let contents = format!(
            "{DEFAULT_CONFIG}\n[native]\n\
            bind = \"127.0.0.1:8000\"\n\
            max_listeners = 8\n\
            max_connections = 16\n"
        );

        assert!(Config::parse(&contents).is_err());
    }

    #[cfg(not(feature = "p2p"))]
    #[test]
    fn rejects_native_configuration_without_p2p() {
        let contents = format!(
            "{DEFAULT_CONFIG}\n[native]\n\
            bind = \"127.0.0.1:19080\"\n\
            max_listeners = 8\n\
            max_connections = 16\n"
        );

        assert!(Config::parse(&contents).is_err());
    }

    #[test]
    fn audio_idents_disabled_by_default() {
        let config = Config::parse(DEFAULT_CONFIG).unwrap();

        assert!(config.idents.is_none());
    }

    #[test]
    fn accepts_station_audio_idents() {
        let contents = format!(
            "{DEFAULT_CONFIG}\n[idents]\n\
            interval_seconds = 3600\n\
            files = [\"/radio/idents/ident-01.ogg\"]\n"
        );

        let config = Config::parse(&contents).unwrap();

        assert_eq!(config.idents.unwrap().interval_seconds, 3600);
    }

    #[test]
    fn defaults_audio_ident_interval_to_one_hour() {
        let contents = format!(
            "{DEFAULT_CONFIG}\n[idents]\n\
            files = [\"/radio/idents/ident-01.ogg\"]\n"
        );

        let config = Config::parse(&contents).unwrap();

        assert_eq!(config.idents.unwrap().interval_seconds, 3600);
    }

    #[test]
    fn rejects_empty_audio_ident_list() {
        let contents = format!(
            "{DEFAULT_CONFIG}\n[idents]\n\
            interval_seconds = 3600\n\
            files = []\n"
        );

        assert!(Config::parse(&contents).is_err());
    }
}
