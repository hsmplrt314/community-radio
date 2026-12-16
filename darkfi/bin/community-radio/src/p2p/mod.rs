use darkfi::net::{settings::MagicBytes, Settings};

pub mod client;
pub mod decoder;
pub mod encoder;
pub mod message;
pub mod metadata;
#[cfg(feature = "p2p-tor")]
pub mod onion;
pub mod payload;
pub mod protocol;
#[cfg(feature = "station")]
pub mod service;
pub mod station;
mod transport;

use darkfi::net::{
    session::{SESSION_INBOUND, SESSION_MANUAL},
    P2pPtr,
};

pub const APP_NAME: &str = "community-radio";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const NETWORK_MAGIC: [u8; 4] = *b"DRKR";

pub fn local_settings() -> Settings {
    Settings {
        app_name: APP_NAME.into(),
        app_version: APP_VERSION.parse().expect("Invalid application version"),
        magic_bytes: MagicBytes(NETWORK_MAGIC),
        localnet: true,
        active_profiles: vec!["tcp".into()],
        inbound_connections: 8,
        outbound_connections: 0,
        ..Settings::default()
    }
}

#[cfg(feature = "p2p-tor")]
pub fn tor_settings(datastore: String) -> Settings {
    let mut settings = local_settings();

    settings.localnet = false;
    settings.active_profiles = vec!["tor".into()];
    settings.mixed_profiles.clear();
    settings.p2p_datastore = Some(datastore);
    settings.disable_greys = true;

    settings.profiles.insert("tor".into(), darkfi::net::settings::NetworkProfile::tor_default());

    settings
}

pub async fn register_protocol(p2p: &P2pPtr) {
    register_station_protocol(p2p, None).await;
}

pub async fn register_station_protocol(p2p: &P2pPtr, station: Option<station::RadioStation>) {
    p2p.protocol_registry()
        .register(SESSION_INBOUND | SESSION_MANUAL, move |channel, p2p| {
            let station = station.clone();

            async move {
                protocol::ProtocolRadio::init(channel, p2p, station)
                    .await
                    .expect("Radio protocol initialization failed")
            }
        })
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configures_isolated_radio_network() {
        let settings = local_settings();

        assert_eq!(settings.app_name, APP_NAME);
        assert_eq!(settings.app_version.to_string(), APP_VERSION);
        assert_eq!(settings.magic_bytes.0, NETWORK_MAGIC);

        assert!(settings.localnet);
        assert!(settings.node_id.is_empty());
        assert!(settings.seeds.is_empty());
        assert!(settings.peers.is_empty());
        assert!(settings.inbound_addrs.is_empty());
        assert!(settings.external_addrs.is_empty());
        assert_eq!(settings.outbound_connections, 0);
        assert_eq!(settings.active_profiles, vec!["tcp"]);
    }
}
