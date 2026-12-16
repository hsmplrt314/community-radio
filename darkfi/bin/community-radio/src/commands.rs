use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Request { url: String },
    Queue,
    Listen,
    ListenBrowser,
    ListenMpv,
    ListenFfplay,
    ListenVlc,
    ListenNative,
    ListenHelp,
    Now,
    Vote { track_id: u64 },
    Skip,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CommandError {
    #[error("Usage: !request <url>")]
    InvalidRequest,

    #[error("Usage: !vote <track-id>")]
    InvalidVote,

    #[error("Usage: !listen [browser|mpv|ffplay|vlc|native|help]")]
    InvalidListen,

    #[error("This command does not accept arguments")]
    UnexpectedArguments,

    #[error("Unknown radio command")]
    UnknownCommand,
}

pub type Result<T> = std::result::Result<T, CommandError>;

impl Command {
    pub fn parse(body: &str) -> Result<Option<Self>> {
        let Some(input) = body.trim().strip_prefix('!') else { return Ok(None) };

        let mut tokens = input.split_ascii_whitespace();

        let Some(name) = tokens.next() else { return Ok(None) };

        let command = match name.to_ascii_lowercase().as_str() {
            "help" => {
                reject_arguments(&mut tokens)?;
                Self::Help
            }

            "request" => {
                let url = tokens.next().ok_or(CommandError::InvalidRequest)?;

                if tokens.next().is_some() {
                    return Err(CommandError::InvalidRequest)
                }

                Self::Request { url: url.to_owned() }
            }

            "queue" => {
                reject_arguments(&mut tokens)?;
                Self::Queue
            }

            "listen" => {
                let player = tokens.next();

                if tokens.next().is_some() {
                    return Err(CommandError::InvalidListen)
                }

                match player.map(str::to_ascii_lowercase).as_deref() {
                    None => Self::Listen,
                    Some("browser") => Self::ListenBrowser,
                    Some("mpv") => Self::ListenMpv,
                    Some("ffplay") => Self::ListenFfplay,
                    Some("vlc") => Self::ListenVlc,
                    Some("native") => Self::ListenNative,
                    Some("help") => Self::ListenHelp,
                    _ => return Err(CommandError::InvalidListen),
                }
            }

            "now" => {
                reject_arguments(&mut tokens)?;
                Self::Now
            }

            "vote" => {
                let value = tokens.next().ok_or(CommandError::InvalidVote)?;

                if tokens.next().is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(CommandError::InvalidVote)
                }

                let track_id = value.parse::<u64>().map_err(|_| CommandError::InvalidVote)?;

                if track_id == 0 {
                    return Err(CommandError::InvalidVote)
                }

                Self::Vote { track_id }
            }

            "skip" => {
                reject_arguments(&mut tokens)?;
                Self::Skip
            }

            _ => return Err(CommandError::UnknownCommand),
        };

        Ok(Some(command))
    }
}

fn reject_arguments<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<()> {
    if tokens.next().is_some() {
        return Err(CommandError::UnexpectedArguments)
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_ordinary_messages() {
        for body in ["", " ", "hello radio", "listen to this!", "hello !help", "!"] {
            assert_eq!(Command::parse(body).unwrap(), None);
        }
    }

    #[test]
    fn parses_help() {
        assert_eq!(Command::parse("!help").unwrap(), Some(Command::Help));
    }

    #[test]
    fn parses_request() {
        assert_eq!(
            Command::parse("!request https://example.org/track").unwrap(),
            Some(Command::Request { url: "https://example.org/track".into() })
        );
    }

    #[test]
    fn parses_queue() {
        assert_eq!(Command::parse("!queue").unwrap(), Some(Command::Queue));
    }

    #[test]
    fn parses_now() {
        assert_eq!(Command::parse("!now").unwrap(), Some(Command::Now));
    }

    #[test]
    fn parses_vote() {
        assert_eq!(Command::parse("!vote 42").unwrap(), Some(Command::Vote { track_id: 42 }));
    }

    #[test]
    fn parses_skip() {
        assert_eq!(Command::parse("!skip").unwrap(), Some(Command::Skip));
    }

    #[test]
    fn accepts_case_insensitive_commands() {
        assert_eq!(Command::parse("!HELP").unwrap(), Some(Command::Help));
        assert_eq!(Command::parse("!SkIp").unwrap(), Some(Command::Skip));
    }

    #[test]
    fn preserves_url_case() {
        assert_eq!(
            Command::parse("!REQUEST https://example.org/Track?ID=ABC").unwrap(),
            Some(Command::Request { url: "https://example.org/Track?ID=ABC".into() })
        );
    }

    #[test]
    fn accepts_surrounding_whitespace() {
        assert_eq!(Command::parse("  !help  ").unwrap(), Some(Command::Help));

        assert_eq!(Command::parse("!vote   42").unwrap(), Some(Command::Vote { track_id: 42 }));
    }

    #[test]
    fn rejects_missing_request_url() {
        assert_eq!(Command::parse("!request"), Err(CommandError::InvalidRequest));
    }

    #[test]
    fn rejects_multiple_request_arguments() {
        assert_eq!(
            Command::parse("!request https://example.org/track extra"),
            Err(CommandError::InvalidRequest)
        );
    }

    #[test]
    fn rejects_invalid_track_ids() {
        for body in [
            "!vote",
            "!vote 0",
            "!vote -1",
            "!vote +1",
            "!vote abc",
            "!vote 1.5",
            "!vote 1 2",
            "!vote 18446744073709551616",
        ] {
            assert_eq!(Command::parse(body), Err(CommandError::InvalidVote));
        }
    }

    #[test]
    fn rejects_unexpected_arguments() {
        for body in ["!help extra", "!queue extra", "!now extra", "!skip extra"] {
            assert_eq!(Command::parse(body), Err(CommandError::UnexpectedArguments));
        }
    }

    #[test]
    fn rejects_unknown_commands() {
        assert_eq!(Command::parse("!unknown"), Err(CommandError::UnknownCommand));
    }

    #[test]
    fn parses_listen() {
        assert_eq!(Command::parse("!listen").unwrap(), Some(Command::Listen));
    }

    #[test]
    fn parses_listen_players() {
        for (body, expected) in [
            ("!listen browser", Command::ListenBrowser),
            ("!listen mpv", Command::ListenMpv),
            ("!listen ffplay", Command::ListenFfplay),
            ("!listen vlc", Command::ListenVlc),
            ("!listen native", Command::ListenNative),
            ("!LISTEN NATIVE", Command::ListenNative),
            ("!listen help", Command::ListenHelp),
            ("!LISTEN MPV", Command::ListenMpv),
        ] {
            assert_eq!(Command::parse(body).unwrap(), Some(expected));
        }
    }

    #[test]
    fn rejects_listen_arguments() {
        for body in
            ["!listen extra", "!listen mpv extra", "!listen browser ffplay", "!listen --help"]
        {
            assert_eq!(Command::parse(body), Err(CommandError::InvalidListen));
        }
    }
}
