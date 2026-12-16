use std::io;

use data_encoding::BASE32_NOPAD;
use sha3::{Digest, Sha3_256};
use url::Url;

const ONION_VERSION: u8 = 3;
const CHECKSUM_PREFIX: &[u8] = b".onion checksum";

fn invalid_address() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Invalid v3 onion address")
}

fn checksum(key: &[u8]) -> [u8; 2] {
    let mut hasher = Sha3_256::new();

    hasher.update(CHECKSUM_PREFIX);
    hasher.update(key);
    hasher.update([ONION_VERSION]);

    let digest = hasher.finalize();

    [digest[0], digest[1]]
}

pub fn normalize_endpoint(endpoint: &Url) -> io::Result<Url> {
    if endpoint.scheme() != "tor" ||
        !endpoint.username().is_empty() ||
        endpoint.password().is_some() ||
        endpoint.query().is_some() ||
        endpoint.fragment().is_some() ||
        !matches!(endpoint.path(), "" | "/")
    {
        return Err(invalid_address())
    }

    let host = endpoint.host_str().ok_or_else(invalid_address)?;
    let port = endpoint.port().filter(|port| *port != 0).ok_or_else(invalid_address)?;

    let host = host.to_ascii_lowercase();
    let identity = host.strip_suffix(".onion").unwrap_or(&host);

    if !matches!(identity.len(), 52 | 56) {
        return Err(invalid_address())
    }

    let decoded = BASE32_NOPAD
        .decode(identity.to_ascii_uppercase().as_bytes())
        .map_err(|_| invalid_address())?;

    let bytes = match decoded.len() {
        32 => {
            let mut bytes = decoded;

            bytes.extend_from_slice(&checksum(&bytes));
            bytes.push(ONION_VERSION);

            bytes
        }

        35 => {
            if decoded[34] != ONION_VERSION || decoded[32..34] != checksum(&decoded[..32]) {
                return Err(invalid_address())
            }

            decoded
        }

        _ => return Err(invalid_address()),
    };

    let hostname = BASE32_NOPAD.encode(&bytes).to_ascii_lowercase();

    Url::parse(&format!("tor://{hostname}.onion:{port}")).map_err(|_| invalid_address())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW_ID: &str = "vcwrq6zbfuhy2sdtcitmx3kr6vocadids5nxxrjmkxi56qfryx2a";

    const ONION_ID: &str = "vcwrq6zbfuhy2sdtcitmx3kr6vocadids5nxxrjmkxi56qfryx2gpnad";

    #[test]
    fn normalizes_darkfi_identity() {
        let endpoint = Url::parse(&format!("tor://{RAW_ID}:19080")).unwrap();

        let normalized = normalize_endpoint(&endpoint).unwrap();

        assert_eq!(normalized, Url::parse(&format!("tor://{ONION_ID}.onion:19080")).unwrap());
    }

    #[test]
    fn preserves_valid_onion_endpoint() {
        let endpoint = Url::parse(&format!("tor://{ONION_ID}.onion:19080")).unwrap();

        assert_eq!(normalize_endpoint(&endpoint).unwrap(), endpoint);
    }

    #[test]
    fn rejects_invalid_checksum() {
        let mut bytes = BASE32_NOPAD.decode(ONION_ID.to_ascii_uppercase().as_bytes()).unwrap();

        bytes[32] ^= 1;

        let hostname = BASE32_NOPAD.encode(&bytes).to_ascii_lowercase();

        let endpoint = Url::parse(&format!("tor://{hostname}.onion:19080")).unwrap();

        assert!(normalize_endpoint(&endpoint).is_err());
    }

    #[test]
    fn rejects_clearnet_endpoint() {
        let endpoint = Url::parse("tor://example.org:19080").unwrap();

        assert!(normalize_endpoint(&endpoint).is_err());
    }

    #[test]
    fn rejects_missing_port() {
        let endpoint = Url::parse(&format!("tor://{RAW_ID}")).unwrap();

        assert!(normalize_endpoint(&endpoint).is_err());
    }

    #[test]
    fn rejects_tcp_endpoint() {
        let endpoint = Url::parse("tcp://127.0.0.1:19080").unwrap();

        assert!(normalize_endpoint(&endpoint).is_err());
    }
}
