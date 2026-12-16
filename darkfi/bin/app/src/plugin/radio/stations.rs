use std::{
    fs::{self, File},
    io::{self, Read, Write},
};

use super::{load_endpoint, radio_directory, validate_endpoint, DEFAULT_ENDPOINT};

const VERSION: u8 = 1;
const MAX_STATIONS: usize = 128;
const MAX_ENDPOINT_BYTES: usize = 256;
const MAX_NAME_BYTES: usize = 256;
const MAX_FILE_BYTES: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedStation {
    pub endpoint: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct StationDirectory {
    stations: Vec<SavedStation>,
    selected: usize,
}

fn invalid_data() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid radio station directory")
}

fn io_error(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(err.to_string())
}

fn read_string(reader: &mut impl Read, limit: usize) -> io::Result<String> {
    let mut length = [0; 2];

    reader.read_exact(&mut length)?;

    let length = u16::from_le_bytes(length) as usize;

    if length > limit {
        return Err(invalid_data())
    }

    let mut bytes = vec![0; length];

    reader.read_exact(&mut bytes)?;

    String::from_utf8(bytes).map_err(|_| invalid_data())
}

fn write_string(writer: &mut impl Write, text: &str) -> io::Result<()> {
    let length = u16::try_from(text.len()).map_err(|_| invalid_data())?;

    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(text.as_bytes())
}

fn normalize_name(name: &str) -> io::Result<String> {
    let name = name.trim();

    if name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err(invalid_data())
    }

    Ok(name.to_owned())
}

fn normalize_address(endpoint: &str) -> io::Result<String> {
    if endpoint.len() > MAX_ENDPOINT_BYTES {
        return Err(invalid_data())
    }

    let endpoint = validate_endpoint(endpoint).map_err(io_error)?.to_string();

    if endpoint.len() > MAX_ENDPOINT_BYTES {
        return Err(invalid_data())
    }

    Ok(endpoint)
}

impl StationDirectory {
    pub fn load() -> io::Result<Self> {
        let directory = radio_directory().map_err(io_error)?;
        let path = directory.join("stations.dat");

        match File::open(path) {
            Ok(file) => {
                let mut bytes = Vec::new();

                file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;

                if bytes.len() > MAX_FILE_BYTES {
                    return Err(invalid_data())
                }

                Self::decode(&bytes)
            }

            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let mut directory = Self { stations: Vec::new(), selected: 0 };

                directory.add(DEFAULT_ENDPOINT, "DRK RADIO")?;

                let previous = load_endpoint();

                let index = directory.add(&previous, "")?;

                directory.select(index)?;
                directory.save()?;

                Ok(directory)
            }

            Err(err) => Err(err),
        }
    }

    pub fn stations(&self) -> &[SavedStation] {
        &self.stations
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected(&self) -> Option<&SavedStation> {
        self.stations.get(self.selected)
    }

    pub fn add(&mut self, endpoint: &str, name: &str) -> io::Result<usize> {
        let endpoint = normalize_address(endpoint)?;
        let name = normalize_name(name)?;

        if let Some(index) = self.stations.iter().position(|station| station.endpoint == endpoint) {
            return Ok(index)
        }

        if self.stations.len() >= MAX_STATIONS {
            return Err(invalid_data())
        }

        self.stations.push(SavedStation { endpoint, name });

        Ok(self.stations.len() - 1)
    }

    pub fn select(&mut self, index: usize) -> io::Result<()> {
        if index >= self.stations.len() {
            return Err(invalid_data())
        }

        self.selected = index;

        Ok(())
    }

    pub fn rename(&mut self, index: usize, name: &str) -> io::Result<()> {
        let name = normalize_name(name)?;

        let station = self.stations.get_mut(index).ok_or_else(invalid_data)?;

        station.name = name;

        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> io::Result<()> {
        if index >= self.stations.len() {
            return Err(invalid_data())
        }

        self.stations.remove(index);

        if self.selected > index {
            self.selected -= 1;
        } else if self.selected >= self.stations.len() {
            self.selected = self.stations.len().saturating_sub(1);
        }

        Ok(())
    }

    pub fn replace_endpoint(&mut self, index: usize, endpoint: &str) -> io::Result<()> {
        let endpoint = normalize_address(endpoint)?;

        if self
            .stations
            .iter()
            .enumerate()
            .any(|(i, station)| i != index && station.endpoint == endpoint)
        {
            return Err(invalid_data())
        }

        let station = self.stations.get_mut(index).ok_or_else(invalid_data)?;

        if station.endpoint != endpoint {
            station.endpoint = endpoint;
            station.name.clear();
        }

        Ok(())
    }

    pub fn update_station(
        &mut self,
        original: Option<&str>,
        endpoint: &str,
        name: &str,
    ) -> io::Result<()> {
        let name = normalize_name(name)?;

        let index = match original {
            Some(original) => {
                let original = normalize_address(original)?;

                let index = self
                    .stations
                    .iter()
                    .position(|station| station.endpoint == original)
                    .ok_or_else(invalid_data)?;

                self.replace_endpoint(index, endpoint)?;
                self.rename(index, &name)?;

                index
            }

            None => self.add(endpoint, &name)?,
        };

        self.select(index)
    }

    pub fn select_default(&mut self) -> io::Result<()> {
        let index = self.add(DEFAULT_ENDPOINT, "DRK RADIO")?;

        self.select(index)
    }

    pub fn remember_name(&mut self, endpoint: &str, name: &str) -> io::Result<bool> {
        let endpoint = normalize_address(endpoint)?;
        let name = normalize_name(name)?;

        if name.is_empty() {
            return Ok(false)
        }

        let Some(station) = self.stations.iter_mut().find(|station| station.endpoint == endpoint)
        else {
            return Ok(false)
        };

        if !station.name.is_empty() {
            return Ok(false)
        }

        station.name = name;

        Ok(true)
    }

    pub fn apply_order(&mut self, order: &[usize]) -> io::Result<()> {
        let selected = self.selected().map(|station| station.endpoint.clone());

        let mut stations = Vec::with_capacity(order.len());
        let mut seen = std::collections::HashSet::new();

        for &index in order {
            if !seen.insert(index) {
                return Err(invalid_data())
            }

            let station = self.stations.get(index).ok_or_else(invalid_data)?;

            stations.push(station.clone());
        }

        self.stations = stations;

        self.selected = selected
            .and_then(|endpoint| {
                self.stations.iter().position(|station| station.endpoint == endpoint)
            })
            .unwrap_or(0);

        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        let directory = radio_directory().map_err(io_error)?;

        let destination = directory.join("stations.dat");
        let temporary = directory.join("stations.dat.tmp");

        let bytes = self.encode()?;

        let mut file = File::create(&temporary)?;

        file.write_all(&bytes)?;
        file.sync_all()?;

        fs::rename(temporary, destination)?;

        Ok(())
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        if self.stations.len() > MAX_STATIONS ||
            (!self.stations.is_empty() && self.selected >= self.stations.len()) ||
            (self.stations.is_empty() && self.selected != 0)
        {
            return Err(invalid_data())
        }

        let mut bytes = Vec::new();

        bytes.push(VERSION);

        bytes.extend_from_slice(&(self.stations.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&(self.selected as u16).to_le_bytes());

        for station in &self.stations {
            write_string(&mut bytes, &station.endpoint)?;
            write_string(&mut bytes, &station.name)?;
        }

        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        let mut reader = bytes;

        let mut version = [0; 1];

        reader.read_exact(&mut version)?;

        if version[0] != VERSION {
            return Err(invalid_data())
        }

        let mut count = [0; 2];
        let mut selected = [0; 2];

        reader.read_exact(&mut count)?;
        reader.read_exact(&mut selected)?;

        let count = u16::from_le_bytes(count) as usize;
        let selected = u16::from_le_bytes(selected) as usize;

        if count > MAX_STATIONS || (count > 0 && selected >= count) || (count == 0 && selected != 0)
        {
            return Err(invalid_data())
        }

        let mut directory = Self { stations: Vec::with_capacity(count), selected };

        for index in 0..count {
            let endpoint = read_string(&mut reader, MAX_ENDPOINT_BYTES)?;
            let name = read_string(&mut reader, MAX_NAME_BYTES)?;

            if directory.add(&endpoint, &name)? != index {
                return Err(invalid_data())
            }
        }

        if !reader.is_empty() {
            return Err(invalid_data())
        }

        Ok(directory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> StationDirectory {
        StationDirectory { stations: Vec::new(), selected: 0 }
    }

    #[test]
    fn preserves_saved_station() {
        let mut original = directory();

        original.add(DEFAULT_ENDPOINT, "DRK RADIO").unwrap();

        let decoded = StationDirectory::decode(&original.encode().unwrap()).unwrap();

        assert_eq!(decoded.stations(), original.stations());
        assert_eq!(decoded.selected_index(), original.selected_index());
    }

    #[test]
    fn prevents_duplicate_endpoints() {
        let mut directory = directory();

        assert_eq!(directory.add(DEFAULT_ENDPOINT, "Radio").unwrap(), 0);
        assert_eq!(directory.add(DEFAULT_ENDPOINT, "Duplicate").unwrap(), 0);
        assert_eq!(directory.stations().len(), 1);
    }

    #[test]
    fn rejects_invalid_endpoint() {
        let mut directory = directory();

        assert!(directory.add("https://example.com", "Invalid").is_err());
    }

    #[test]
    fn supports_renaming() {
        let mut directory = directory();

        directory.add(DEFAULT_ENDPOINT, "Radio").unwrap();
        directory.rename(0, "Dark Radio").unwrap();

        assert_eq!(directory.selected().unwrap().name, "Dark Radio");
    }

    #[test]
    fn supports_empty_directory() {
        let mut directory = directory();

        directory.add(DEFAULT_ENDPOINT, "Radio").unwrap();
        directory.remove(0).unwrap();

        let decoded = StationDirectory::decode(&directory.encode().unwrap()).unwrap();

        assert!(decoded.selected().is_none());
    }

    #[test]
    fn rejects_unknown_version() {
        assert!(StationDirectory::decode(&[255, 0, 0, 0, 0]).is_err());
    }

    #[test]
    fn rejects_excessive_station_count() {
        assert!(StationDirectory::decode(&[1, 255, 255, 0, 0]).is_err());
    }

    #[test]
    fn rejects_trailing_data() {
        let mut bytes = directory().encode().unwrap();

        bytes.push(255);

        assert!(StationDirectory::decode(&bytes).is_err());
    }

    #[test]
    fn preserves_custom_name_against_metadata() {
        let mut directory = directory();

        directory.add(DEFAULT_ENDPOINT, "My Radio").unwrap();

        assert!(!directory.remember_name(DEFAULT_ENDPOINT, "Remote Radio").unwrap());

        assert_eq!(directory.selected().unwrap().name, "My Radio");
    }

    #[test]
    fn learns_missing_station_name() {
        let mut directory = directory();

        directory.add(DEFAULT_ENDPOINT, "").unwrap();

        assert!(directory.remember_name(DEFAULT_ENDPOINT, "DRK RADIO").unwrap());

        assert_eq!(directory.selected().unwrap().name, "DRK RADIO");
    }

    #[test]
    fn updates_existing_station() {
        let mut directory = directory();

        directory.add(DEFAULT_ENDPOINT, "Original").unwrap();

        let endpoint = DEFAULT_ENDPOINT.replace(":19080", ":19081");

        directory.update_station(Some(DEFAULT_ENDPOINT), &endpoint, "Updated").unwrap();

        assert_eq!(directory.stations().len(), 1);
        assert_eq!(directory.selected().unwrap().endpoint, endpoint);
        assert_eq!(directory.selected().unwrap().name, "Updated");
    }

    #[test]
    fn rejects_duplicate_endpoint_edit() {
        let mut directory = directory();

        let endpoint = DEFAULT_ENDPOINT.replace(":19080", ":19081");

        directory.add(DEFAULT_ENDPOINT, "First").unwrap();
        directory.add(&endpoint, "Second").unwrap();

        assert!(directory.update_station(Some(&endpoint), DEFAULT_ENDPOINT, "Duplicate").is_err());

        assert_eq!(directory.stations().len(), 2);
        assert_eq!(directory.stations()[1].endpoint, endpoint);
        assert_eq!(directory.stations()[1].name, "Second");
    }

    #[test]
    fn restores_default_station() {
        let mut directory = directory();

        let endpoint = DEFAULT_ENDPOINT.replace(":19080", ":19081");

        directory.add(&endpoint, "Other Radio").unwrap();

        directory.select_default().unwrap();
        directory.select_default().unwrap();

        assert_eq!(directory.stations().len(), 2);
        assert_eq!(directory.selected().unwrap().endpoint, DEFAULT_ENDPOINT);
    }
}
