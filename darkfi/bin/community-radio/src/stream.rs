use thiserror::Error;

use crate::ogg::Page;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StreamError {
    #[error("Invalid stream header")]
    InvalidHeader,

    #[error("Invalid audio granule position")]
    InvalidPosition,

    #[error("Unexpected logical stream")]
    InvalidSerial,
}

pub type Result<T> = std::result::Result<T, StreamError>;

pub struct ListenerStream {
    serial: u32,
    source_serial: u32,
    sequence: u32,
    origin: Option<u64>,
    previous_position: u64,
}

impl ListenerStream {
    pub fn new(serial: u32, source_serial: u32) -> Self {
        Self { serial, source_serial, sequence: 0, origin: None, previous_position: 0 }
    }

    pub fn header(&mut self, page: &Page) -> Result<Page> {
        if page.serial() != self.source_serial ||
            page.granule_position() != Some(0) ||
            self.origin.is_some() ||
            page.end()
        {
            return Err(StreamError::InvalidHeader)
        }

        Ok(self.rewrite(page, Some(0)))
    }

    pub fn audio(&mut self, page: &Page, previous_granule: u64) -> Result<Option<Page>> {
        if page.serial() != self.source_serial {
            return Err(StreamError::InvalidSerial)
        }

        if self.origin.is_none() {
            if page.continued() || page.granule_position().is_none() {
                return Ok(None)
            }

            self.origin = Some(previous_granule);
        }

        let origin = self.origin.unwrap();

        let position = match page.granule_position() {
            Some(position) => {
                let position = position.checked_sub(origin).ok_or(StreamError::InvalidPosition)?;

                if position < self.previous_position {
                    return Err(StreamError::InvalidPosition)
                }

                self.previous_position = position;

                Some(position)
            }

            None => None,
        };

        Ok(Some(self.rewrite(page, position)))
    }

    fn rewrite(&mut self, page: &Page, position: Option<u64>) -> Page {
        let rewritten = page.rewrite(self.serial, self.sequence, position);

        self.sequence = self.sequence.wrapping_add(1);

        rewritten
    }
}
