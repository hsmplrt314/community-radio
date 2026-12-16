use std::collections::HashSet;

use crate::{
    commands::{Command, CommandError},
    session::IncomingMessage,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    Ignore,
    Execute(Command),
    Invalid(CommandError),
    HomeChannelOnly,
}

pub struct Router {
    home_channel: String,
    interaction_channels: HashSet<String>,
}

impl Router {
    pub fn new(home_channel: String, interaction_channels: Vec<String>) -> Self {
        Self { home_channel, interaction_channels: interaction_channels.into_iter().collect() }
    }

    pub fn route(&self, message: &IncomingMessage) -> Route {
        let is_home = message.channel == self.home_channel;

        if !is_home && !self.interaction_channels.contains(&message.channel) {
            return Route::Ignore
        }

        let command = match Command::parse(&message.body) {
            Ok(Some(command)) => command,
            Ok(None) | Err(CommandError::UnknownCommand) => return Route::Ignore,
            Err(err) => return Route::Invalid(err),
        };

        match command {
            Command::Request { .. } | Command::Queue if !is_home => Route::HomeChannelOnly,
            _ => Route::Execute(command),
        }
    }

    pub fn home_channel(&self) -> &str {
        &self.home_channel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router() -> Router {
        Router::new("#drk-radio".into(), vec!["#random".into(), "#general".into()])
    }

    fn message(channel: &str, body: &str) -> IncomingMessage {
        IncomingMessage { nickname: "alice".into(), channel: channel.into(), body: body.into() }
    }

    #[test]
    fn ignores_ordinary_conversation() {
        assert_eq!(router().route(&message("#drk-radio", "hello everyone")), Route::Ignore);
    }

    #[test]
    fn ignores_unknown_commands() {
        for channel in ["#drk-radio", "#random", "#general"] {
            assert_eq!(router().route(&message(channel, "!unknown")), Route::Ignore);
        }
    }

    #[test]
    fn ignores_unconfigured_channels() {
        assert_eq!(router().route(&message("#other", "!vote 42")), Route::Ignore);
    }

    #[test]
    fn allows_requests_in_home_channel() {
        assert_eq!(
            router().route(&message("#drk-radio", "!request https://example.org/track")),
            Route::Execute(Command::Request { url: "https://example.org/track".into() })
        );
    }

    #[test]
    fn restricts_requests_to_home_channel() {
        assert_eq!(
            router().route(&message("#random", "!request https://example.org/track")),
            Route::HomeChannelOnly
        );
    }

    #[test]
    fn allows_queue_in_home_channel() {
        assert_eq!(
            router().route(&message("#drk-radio", "!queue")),
            Route::Execute(Command::Queue)
        );
    }

    #[test]
    fn restricts_queue_to_home_channel() {
        assert_eq!(router().route(&message("#random", "!queue")), Route::HomeChannelOnly);
    }

    #[test]
    fn allows_voting_across_channels() {
        for channel in ["#drk-radio", "#random", "#general"] {
            assert_eq!(
                router().route(&message(channel, "!vote 42")),
                Route::Execute(Command::Vote { track_id: 42 })
            );
        }
    }

    #[test]
    fn allows_skip_across_channels() {
        for channel in ["#drk-radio", "#random", "#general"] {
            assert_eq!(router().route(&message(channel, "!skip")), Route::Execute(Command::Skip));
        }
    }

    #[test]
    fn allows_now_across_channels() {
        for channel in ["#drk-radio", "#random", "#general"] {
            assert_eq!(router().route(&message(channel, "!now")), Route::Execute(Command::Now));
        }
    }

    #[test]
    fn allows_help_across_channels() {
        for channel in ["#drk-radio", "#random", "#general"] {
            assert_eq!(router().route(&message(channel, "!help")), Route::Execute(Command::Help));
        }
    }

    #[test]
    fn reports_invalid_commands() {
        assert_eq!(
            router().route(&message("#random", "!vote abc")),
            Route::Invalid(CommandError::InvalidVote)
        );
    }

    #[test]
    fn ignores_invalid_commands_in_unconfigured_channels() {
        assert_eq!(router().route(&message("#other", "!vote abc")), Route::Ignore);
    }

    #[test]
    fn exposes_home_channel() {
        assert_eq!(router().home_channel(), "#drk-radio");
    }
}
