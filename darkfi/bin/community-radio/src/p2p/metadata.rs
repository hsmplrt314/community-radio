use std::io::{self, Read, Write};

use darkfi_serial::{
    async_trait, AsyncDecodable, AsyncEncodable, AsyncRead, AsyncWrite, Decodable, Encodable,
    FutAsyncReadExt, FutAsyncWriteExt,
};

pub const MAX_METADATA_TEXT_BYTES: usize = 256;
pub const DEFAULT_STATION_NAME: &str = "Community Radio";

pub const MODE_STANDBY: u8 = 0;
pub const MODE_COMMUNITY: u8 = 1;
pub const MODE_AUTODJ: u8 = 2;
pub const MODE_IDENT: u8 = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataText(String);

fn invalid_text() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid radio metadata text")
}

fn validate_length(length: usize) -> io::Result<()> {
    if length > MAX_METADATA_TEXT_BYTES {
        return Err(invalid_text())
    }

    Ok(())
}

fn validate_text(text: &str) -> io::Result<()> {
    validate_length(text.len())?;

    if text.chars().any(char::is_control) {
        return Err(invalid_text())
    }

    Ok(())
}

impl MetadataText {
    pub fn new(text: &str) -> io::Result<Self> {
        validate_text(text)?;

        Ok(Self(text.to_owned()))
    }

    pub fn sanitized(text: &str) -> Self {
        let mut output = String::new();

        for ch in text.chars() {
            if ch.is_control() {
                continue
            }

            if output.len() + ch.len_utf8() > MAX_METADATA_TEXT_BYTES {
                break
            }

            output.push(ch);
        }

        Self(output.trim().to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Encodable for MetadataText {
    fn encode<W: Write>(&self, writer: &mut W) -> io::Result<usize> {
        validate_text(&self.0)?;

        let length = self.0.len() as u16;

        length.encode(writer)?;
        writer.write_all(self.0.as_bytes())?;

        Ok(2 + self.0.len())
    }
}

impl Decodable for MetadataText {
    fn decode<R: Read>(reader: &mut R) -> io::Result<Self> {
        let length = u16::decode(reader)? as usize;

        validate_length(length)?;

        let mut bytes = vec![0; length];

        reader.read_exact(&mut bytes)?;

        let text = String::from_utf8(bytes).map_err(|_| invalid_text())?;

        Self::new(&text)
    }
}

#[async_trait]
impl AsyncEncodable for MetadataText {
    async fn encode_async<W: AsyncWrite + Unpin + Send>(
        &self,
        writer: &mut W,
    ) -> io::Result<usize> {
        validate_text(&self.0)?;

        let length = self.0.len() as u16;

        length.encode_async(writer).await?;
        writer.write_all(self.0.as_bytes()).await?;

        Ok(2 + self.0.len())
    }
}

#[async_trait]
impl AsyncDecodable for MetadataText {
    async fn decode_async<R: AsyncRead + Unpin + Send>(reader: &mut R) -> io::Result<Self> {
        let length = u16::decode_async(reader).await? as usize;

        validate_length(length)?;

        let mut bytes = vec![0; length];

        reader.read_exact(&mut bytes).await?;

        let text = String::from_utf8(bytes).map_err(|_| invalid_text())?;

        Self::new(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use darkfi_serial::{deserialize, deserialize_async, serialize, serialize_async};

    #[test]
    fn metadata_text_roundtrip() {
        let text = MetadataText::new("Dark Radio").unwrap();

        assert_eq!(deserialize::<MetadataText>(&serialize(&text)).unwrap(), text,);
    }

    #[test]
    fn asynchronous_metadata_roundtrip() {
        smol::block_on(async {
            let text = MetadataText::new("Dark Radio").unwrap();

            let encoded = serialize_async(&text).await;

            assert_eq!(encoded, serialize(&text));

            assert_eq!(deserialize_async::<MetadataText>(&encoded).await.unwrap(), text,);
        });
    }

    #[test]
    fn rejects_oversized_text() {
        let text = "a".repeat(MAX_METADATA_TEXT_BYTES + 1);

        assert!(MetadataText::new(&text).is_err());
    }

    #[test]
    fn rejects_oversized_wire_length() {
        assert!(deserialize::<MetadataText>(&u16::MAX.to_le_bytes()).is_err());
    }

    #[test]
    fn rejects_invalid_utf8() {
        assert!(deserialize::<MetadataText>(&[1, 0, 255]).is_err());
    }

    #[test]
    fn rejects_control_characters() {
        assert!(MetadataText::new("Radio\nStation").is_err());
        assert!(MetadataText::new("Radio\0Station").is_err());
    }

    #[test]
    fn sanitizes_metadata() {
        let text = MetadataText::sanitized("Dark\nRadio\0");

        assert_eq!(text.as_str(), "DarkRadio");
    }

    #[test]
    fn preserves_utf8_boundaries() {
        let text = MetadataText::sanitized(&"音".repeat(100));

        assert!(text.as_str().len() <= MAX_METADATA_TEXT_BYTES);
        assert_eq!(text.as_str().chars().count(), 85);
    }
}
