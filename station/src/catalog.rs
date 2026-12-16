use std::sync::{Arc, Mutex};

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogTrack {
    pub id: i64,
    pub title: String,
    pub artist: Option<String>,
    pub duration: u64,
    pub votes: u32,
}

#[derive(Default)]
pub struct Catalog {
    pub upcoming: Vec<CatalogTrack>,
    pub library: Vec<CatalogTrack>,
}

pub type SharedCatalog = Arc<Mutex<Catalog>>;

impl Catalog {
    pub fn page(&self, offset: usize, search: &str) -> serde_json::Value {
        const PAGE_SIZE: usize = 50;

        let search = search.to_lowercase();

        let matching: Vec<_> = self
            .library
            .iter()
            .filter(|track| {
                search.is_empty() ||
                    track.title.to_lowercase().contains(&search) ||
                    track.artist.as_deref().unwrap_or_default().to_lowercase().contains(&search)
            })
            .collect();

        let total = matching.len();

        let tracks: Vec<_> = matching.into_iter().skip(offset).take(PAGE_SIZE).collect();

        serde_json::json!({
            "total": total,
            "offset": offset,
            "tracks": tracks,
            "has_more": offset.saturating_add(PAGE_SIZE) < total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog {
            upcoming: Vec::new(),
            library: (1..=120)
                .map(|id| CatalogTrack {
                    id,
                    title: format!("Track {id}"),
                    artist: Some("Example Artist".into()),
                    duration: 180,
                    votes: 0,
                })
                .collect(),
        }
    }

    #[test]
    fn paginates_library() {
        let catalog = catalog();

        let first = catalog.page(0, "");
        let second = catalog.page(50, "");
        let last = catalog.page(100, "");

        assert_eq!(first["total"].as_u64(), Some(120));
        assert_eq!(first["tracks"].as_array().unwrap().len(), 50);
        assert_eq!(second["tracks"][0]["id"].as_i64(), Some(51));
        assert_eq!(last["tracks"].as_array().unwrap().len(), 20);
        assert_eq!(last["has_more"].as_bool(), Some(false));
    }

    #[test]
    fn searches_library_titles() {
        let page = catalog().page(0, "TRACK 120");

        assert_eq!(page["total"].as_u64(), Some(1));
        assert_eq!(page["tracks"][0]["id"].as_i64(), Some(120));
    }

    #[test]
    fn searches_library_artists() {
        let page = catalog().page(0, "example artist");

        assert_eq!(page["total"].as_u64(), Some(120));
    }

    #[test]
    fn handles_offset_beyond_library() {
        let page = catalog().page(1000, "");

        assert!(page["tracks"].as_array().unwrap().is_empty());
        assert_eq!(page["has_more"].as_bool(), Some(false));
    }

    #[test]
    fn exposes_only_public_recording_metadata() {
        let page = catalog().page(0, "");

        let track = page["tracks"][0].as_object().unwrap();

        assert_eq!(track.len(), 5);
        assert!(track.contains_key("votes"));
        assert!(track.contains_key("id"));
        assert!(track.contains_key("title"));
        assert!(track.contains_key("artist"));
        assert!(track.contains_key("duration"));
    }
}
