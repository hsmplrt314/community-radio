use std::{collections::HashSet, fs, io, path::Path};

use crate::{cache::AudioCache, database::Database, prepare::PREPARATION_RESERVE};

pub const LIBRARY_LIMIT: usize = 1000;

#[derive(Default)]
pub struct Library {
    played: HashSet<i64>,
    previous: Option<i64>,
}

impl Library {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reconcile(
        database: &Database,
        cache: &AudioCache,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // Recover temporary files left by interrupted preparation.
        for id in database.resolved_request_ids()? {
            for path in [cache.source_path(id)?, cache.partial_path(id)?] {
                match fs::symlink_metadata(&path) {
                    Ok(metadata) if metadata.is_file() => {
                        fs::remove_file(&path)?;

                        tracing::info!(request_id = id, "Removed interrupted preparation file");
                    }

                    Ok(_) => return Err("Invalid temporary preparation file".into()),

                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}

                    Err(err) => return Err(err.into()),
                }
            }
        }

        // Check canonical recordings independently of request status.

        for (id, cache_id) in database.cached_recording_references()? {
            if !cache.contains(cache_id)? {
                database.invalidate_recording_cache(id)?;
            }
        }

        let candidates = database.cached_recording_candidates()?;

        // Adopt existing recordings during migration.
        for &id in &candidates {
            if !database.recording_cache_initialized(id)? &&
                database.recording_cache_id(id)?.is_none() &&
                cache.contains(id)?
            {
                if !database.set_recording_cache(id, id)? {
                    return Err("Unable to associate cached recording".into())
                }

                tracing::info!(request_id = id, "Existing recording associated");
            }
        }

        // Recover requests without available audio.
        for &id in &candidates {
            if database.recording_cache_id(id)?.is_none() {
                database.invalidate_recording_cache(id)?;
            }
        }

        // Consolidate byte-identical legacy copies.
        for &id in &candidates {
            let Some(cache_id) = database.recording_cache_id(id)? else { continue };

            if id == cache_id || !cache.contains(id)? || !cache.contains(cache_id)? {
                continue
            }

            let canonical = cache.track_path(cache_id)?;
            let duplicate = cache.track_path(id)?;

            if fs::metadata(&canonical)?.len() != fs::metadata(&duplicate)?.len() {
                continue
            }

            if fs::read(&canonical)? == fs::read(&duplicate)? {
                cache.remove(id)?;

                tracing::info!(
                    request_id = id,
                    cache_id,
                    "Identical cached recording consolidated"
                );
            } else {
                tracing::info!(request_id = id, cache_id, "Non-identical recording copy preserved");
            }
        }

        Ok(())
    }

    pub fn available(
        database: &Database,
        cache_path: &Path,
    ) -> Result<Vec<i64>, Box<dyn std::error::Error>> {
        let mut tracks = Vec::new();

        for recording in database.library_recordings()? {
            let path = cache_path.join(format!("{}.ogg", recording.cache_id));

            match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {
                    tracks.push(recording.request_id);
                }

                Ok(_) => {}

                Err(err) if err.kind() == io::ErrorKind::NotFound => {}

                Err(err) => return Err(err.into()),
            }
        }

        Ok(tracks)
    }

    pub fn select(&mut self, candidates: &[i64]) -> Option<i64> {
        if candidates.is_empty() {
            return None
        }

        let mut available: Vec<i64> =
            candidates.iter().copied().filter(|id| !self.played.contains(id)).collect();

        if available.is_empty() {
            self.played.clear();
            available.extend_from_slice(candidates);
        }

        if available.len() > 1 {
            available.retain(|id| Some(*id) != self.previous);
        }

        available.get(fastrand::usize(..available.len())).copied()
    }

    fn voted_recordings(
        database: &Database,
        candidates: &[i64],
    ) -> Result<Vec<i64>, Box<dyn std::error::Error>> {
        let current_recording = match database.current_track()? {
            Some(track) => database.recording_id(track.request_id)?,
            None => None,
        };

        let mut voted = Vec::new();

        for &id in candidates {
            if database.recording_id(id)? == current_recording {
                continue
            }

            let votes = database.recording_vote_count(id)?;

            if votes > 0 {
                voted.push((id, votes));
            }
        }

        voted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        Ok(voted.into_iter().map(|(id, _)| id).collect())
    }

    fn shuffle_upcoming(
        database: &Database,
        candidates: &[i64],
        limit: usize,
    ) -> Result<Vec<i64>, Box<dyn std::error::Error>> {
        let candidates: HashSet<i64> = candidates.iter().copied().collect();

        let current_recording = match database.current_track()? {
            Some(track) => database.recording_id(track.request_id)?,
            None => None,
        };

        let tracks: Vec<_> = database
            .library_recordings()?
            .into_iter()
            .filter(|track| {
                candidates.contains(&track.request_id) &&
                    Some(track.recording_id) != current_recording
            })
            .collect();

        if tracks.is_empty() || limit == 0 {
            return Ok(Vec::new())
        }

        let cycle = database.current_shuffle_cycle()?;

        let shuffle_key = |recording_id: i64, selection_cycle: i64| {
            let mut rng = fastrand::Rng::with_seed(
                (recording_id as u64)
                    .wrapping_mul(0x9e3779b97f4a7c15)
                    .wrapping_add(selection_cycle as u64),
            );

            (rng.u64(..), recording_id)
        };

        let mut available: Vec<_> =
            tracks.iter().filter(|track| track.shuffle_cycle < cycle).copied().collect();

        available.sort_by_key(|track| shuffle_key(track.recording_id, cycle));

        let mut upcoming: Vec<i64> =
            available.iter().take(limit).map(|track| track.request_id).collect();

        if upcoming.len() >= limit {
            return Ok(upcoming)
        }

        let previous = available.last().map(|track| track.recording_id).or_else(|| {
            tracks.iter().max_by_key(|track| track.last_played).map(|track| track.recording_id)
        });

        let mut next = tracks.clone();

        next.sort_by_key(|track| shuffle_key(track.recording_id, cycle + 1));

        if next.len() > 1 && Some(next[0].recording_id) == previous {
            next.swap(0, 1);
        }

        let mut selected: HashSet<i64> = upcoming.iter().copied().collect();

        for track in next {
            if selected.insert(track.request_id) {
                upcoming.push(track.request_id);
            }

            if upcoming.len() >= limit {
                break
            }
        }

        Ok(upcoming)
    }

    pub fn upcoming(
        database: &Database,
        candidates: &[i64],
        limit: usize,
    ) -> Result<Vec<i64>, Box<dyn std::error::Error>> {
        let mut upcoming = Self::voted_recordings(database, candidates)?;

        if upcoming.len() >= limit {
            upcoming.truncate(limit);

            return Ok(upcoming)
        }

        let selected: HashSet<i64> = upcoming.iter().copied().collect();

        let automatic = Self::shuffle_upcoming(database, candidates, candidates.len())?;

        upcoming.extend(
            automatic.into_iter().filter(|id| !selected.contains(id)).take(limit - upcoming.len()),
        );

        Ok(upcoming)
    }

    pub fn select_persistent(
        database: &Database,
        candidates: &[i64],
    ) -> Result<Option<i64>, Box<dyn std::error::Error>> {
        let voted = Self::voted_recordings(database, candidates)?;

        if let Some(&id) = voted.first() {
            return Ok(Some(id))
        }

        let upcoming = Self::shuffle_upcoming(database, candidates, 1)?;

        let Some(&id) = upcoming.first() else { return Ok(None) };

        if database.recording_shuffle_cycle(id)? >= database.current_shuffle_cycle()? {
            database.advance_shuffle_cycle()?;
        }

        Ok(Some(id))
    }

    pub fn record(&mut self, id: i64) {
        self.played.insert(id);
        self.previous = Some(id);
    }

    pub fn prune(
        database: &Database,
        cache: &AudioCache,
        cache_path: &Path,
    ) -> Result<(), Box<dyn std::error::Error>> {
        Self::prune_with_limit(database, cache, cache_path, LIBRARY_LIMIT)
    }

    pub fn prune_with_limit(
        database: &Database,
        cache: &AudioCache,
        cache_path: &Path,
        library_limit: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut tracks = Self::available(database, cache_path)?;
        let mut remaining = tracks.len();

        while remaining > library_limit || cache.available_bytes()? < PREPARATION_RESERVE {
            let Some(id) = tracks.pop() else { break };

            let Some(cache_id) = database.recording_cache_id(id)? else { continue };

            if database.evict_recording(id, cache_id, cache)? {
                remaining -= 1;

                tracing::info!(request_id = id, cache_id, "Library recording evicted");
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_none_for_empty_library() {
        assert_eq!(Library::new().select(&[]), None);
    }

    #[test]
    fn selects_single_recording() {
        let mut library = Library::new();

        assert_eq!(library.select(&[1]), Some(1));

        library.record(1);

        assert_eq!(library.select(&[1]), Some(1));
    }

    #[test]
    fn avoids_repeating_recordings_in_cycle() {
        let mut library = Library::new();
        let candidates = [1, 2, 3, 4, 5];
        let mut selected = HashSet::new();

        for _ in 0..candidates.len() {
            let id = library.select(&candidates).unwrap();

            assert!(selected.insert(id));

            library.record(id);
        }

        assert_eq!(selected.len(), candidates.len());
    }

    #[test]
    fn starts_new_cycle_after_all_tracks() {
        let mut library = Library::new();

        library.record(1);
        library.record(2);

        assert_eq!(library.select(&[1, 2]), Some(1));
    }
}
