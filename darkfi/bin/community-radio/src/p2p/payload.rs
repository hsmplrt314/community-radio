use std::io::{self, Read, Write};

use darkfi_serial::{
    async_trait, AsyncDecodable, AsyncEncodable, AsyncRead, AsyncWrite, Decodable, Encodable,
    FutAsyncReadExt, FutAsyncWriteExt,
};

use crate::ogg::{Page, PageReader};

pub const MAX_PAGE_BYTES: usize = 65_307;
const MIN_PAGE_BYTES: usize = 27;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagePayload(Vec<u8>);

fn validate_length(length: usize) -> io::Result<()> {
    if !(MIN_PAGE_BYTES..=MAX_PAGE_BYTES).contains(&length) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid Ogg page payload length"))
    }

    Ok(())
}

impl PagePayload {
    pub fn from_page(page: &Page) -> io::Result<Self> {
        validate_length(page.bytes().len())?;

        Ok(Self(page.bytes().to_vec()))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn to_page(&self) -> io::Result<Page> {
        let mut input = self.0.as_slice();

        let page = PageReader::new(&mut input)
            .next_page()
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Missing Ogg page"))?;

        if !input.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Trailing Ogg payload data"))
        }

        Ok(page)
    }
}

impl Encodable for PagePayload {
    fn encode<W: Write>(&self, writer: &mut W) -> io::Result<usize> {
        validate_length(self.0.len())?;

        let length = self.0.len() as u16;

        length.encode(writer)?;
        writer.write_all(&self.0)?;

        Ok(2 + self.0.len())
    }
}

impl Decodable for PagePayload {
    fn decode<R: Read>(reader: &mut R) -> io::Result<Self> {
        let length = u16::decode(reader)? as usize;

        validate_length(length)?;

        let mut bytes = vec![0; length];

        reader.read_exact(&mut bytes)?;

        let payload = Self(bytes);

        payload.to_page()?;

        Ok(payload)
    }
}

#[async_trait]
impl AsyncEncodable for PagePayload {
    async fn encode_async<W: AsyncWrite + Unpin + Send>(
        &self,
        writer: &mut W,
    ) -> io::Result<usize> {
        validate_length(self.0.len())?;

        let length = self.0.len() as u16;

        length.encode_async(writer).await?;
        writer.write_all(&self.0).await?;

        Ok(2 + self.0.len())
    }
}

#[async_trait]
impl AsyncDecodable for PagePayload {
    async fn decode_async<R: AsyncRead + Unpin + Send>(reader: &mut R) -> io::Result<Self> {
        let length = u16::decode_async(reader).await? as usize;

        validate_length(length)?;

        let mut bytes = vec![0; length];

        reader.read_exact(&mut bytes).await?;

        let payload = Self(bytes);

        payload.to_page()?;

        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use darkfi_serial::{deserialize, deserialize_async, serialize, serialize_async};

    fn valid_page() -> Page {
        let mut bytes = vec![0u8; 27];

        bytes[..4].copy_from_slice(b"OggS");
        bytes[5] = 0x02;

        let mut crc = 0u32;

        for &byte in &bytes {
            crc ^= (byte as u32) << 24;

            for _ in 0..8 {
                crc = if crc & 0x80000000 != 0 { (crc << 1) ^ 0x04c11db7 } else { crc << 1 };
            }
        }

        bytes[22..26].copy_from_slice(&crc.to_le_bytes());

        PageReader::new(bytes.as_slice()).next_page().unwrap().unwrap()
    }

    #[test]
    fn synchronous_roundtrip() {
        let page = valid_page();
        let payload = PagePayload::from_page(&page).unwrap();

        let encoded = serialize(&payload);

        assert_eq!(encoded.len(), page.bytes().len() + 2);

        let decoded: PagePayload = deserialize(&encoded).unwrap();

        assert_eq!(decoded, payload);
        assert_eq!(decoded.to_page().unwrap(), page);
    }

    #[test]
    fn asynchronous_roundtrip() {
        smol::block_on(async {
            let page = valid_page();
            let payload = PagePayload::from_page(&page).unwrap();

            let encoded = serialize_async(&payload).await;

            assert_eq!(encoded, serialize(&payload));

            let decoded: PagePayload = deserialize_async(&encoded).await.unwrap();

            assert_eq!(decoded, payload);
            assert_eq!(decoded.to_page().unwrap(), page);
        });
    }

    #[test]
    fn rejects_oversized_length() {
        let encoded = u16::MAX.to_le_bytes();

        assert!(deserialize::<PagePayload>(&encoded).is_err());

        smol::block_on(async {
            assert!(deserialize_async::<PagePayload>(&encoded).await.is_err());
        });
    }

    #[test]
    fn rejects_undersized_length() {
        assert!(deserialize::<PagePayload>(&[0, 0]).is_err());
        assert!(deserialize::<PagePayload>(&[26, 0]).is_err());
    }

    #[test]
    fn rejects_truncated_payload() {
        let payload = PagePayload::from_page(&valid_page()).unwrap();

        let mut encoded = serialize(&payload);
        encoded.pop();

        assert!(deserialize::<PagePayload>(&encoded).is_err());
    }

    #[test]
    fn rejects_corrupted_page() {
        let payload = PagePayload::from_page(&valid_page()).unwrap();

        let mut encoded = serialize(&payload);
        encoded[2] ^= 1;

        assert!(deserialize::<PagePayload>(&encoded).is_err());
    }

    #[test]
    fn rejects_trailing_page_data() {
        let page = valid_page();

        let mut bytes = page.bytes().to_vec();
        bytes.push(0);

        let mut encoded = (bytes.len() as u16).to_le_bytes().to_vec();

        encoded.extend_from_slice(&bytes);

        assert!(deserialize::<PagePayload>(&encoded).is_err());
    }
}
