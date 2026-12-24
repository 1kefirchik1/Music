//! Небольшой кэш недавно игравших треков. Только в памяти: на диск аудио не
//! пишется, после закрытия программы ничего не остаётся.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct CachedTrack {
    pub data: Arc<Vec<u8>>,
    pub bitrate_kbps: u32,
}

pub struct AudioCache {
    /// Самые давние записи впереди.
    entries: Mutex<VecDeque<(String, CachedTrack)>>,
    max_bytes: usize,
}

impl AudioCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            entries: Mutex::new(VecDeque::new()),
            max_bytes,
        }
    }

    pub fn get(&self, id: &str) -> Option<CachedTrack> {
        let mut entries = self.entries.lock().unwrap();
        let index = entries.iter().position(|(key, _)| key == id)?;
        let entry = entries.remove(index)?;
        let found = entry.1.clone();
        entries.push_back(entry);
        Some(found)
    }

    pub fn put(&self, id: &str, track: CachedTrack) {
        if track.data.len() > self.max_bytes {
            return;
        }
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|(key, _)| key != id);
        entries.push_back((id.to_owned(), track));
        while entries.iter().map(|(_, t)| t.data.len()).sum::<usize>() > self.max_bytes {
            entries.pop_front();
        }
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(size: usize) -> CachedTrack {
        CachedTrack {
            data: Arc::new(vec![0; size]),
            bitrate_kbps: 320,
        }
    }

    #[test]
    fn evicts_least_recently_used() {
        let cache = AudioCache::new(10);
        cache.put("a", track(4));
        cache.put("b", track(4));
        assert!(cache.get("a").is_some());
        cache.put("c", track(4));
        assert!(cache.get("b").is_none());
        assert!(cache.get("a").is_some() && cache.get("c").is_some());
        cache.put("huge", track(11));
        assert!(cache.get("huge").is_none() && cache.get("a").is_some());
    }
}
