//! Bounded, time-limited cache of tokens that upstream has rejected.
//!
//! Remembering rejected tokens keeps a misconfigured SDK from triggering an
//! upstream validation call on every request. The tokens themselves are chosen
//! by unauthenticated clients, so this cache must never grow without bound:
//! entries expire after `ttl`, and once `max_entries` is reached the least
//! recently used entry is evicted to make room for the new one. A token that
//! keeps being presented (e.g. by a misconfigured SDK) therefore stays cached,
//! while a flood of one-off junk tokens only churns through the cold end.

use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lru::LruCache;

pub const DEFAULT_MAX_INVALID_TOKENS: usize = 10_000;
pub const DEFAULT_INVALID_TOKEN_TTL: Duration = Duration::from_secs(60 * 60);

#[derive(Debug)]
pub struct InvalidTokenCache {
    entries: Mutex<LruCache<String, Instant>>,
    ttl: Duration,
}

impl Default for InvalidTokenCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_INVALID_TOKENS, DEFAULT_INVALID_TOKEN_TTL)
    }
}

impl InvalidTokenCache {
    /// `max_entries` is clamped to at least 1.
    pub fn new(max_entries: usize, ttl: Duration) -> Self {
        let capacity = NonZeroUsize::new(max_entries).unwrap_or(NonZeroUsize::MIN);
        Self {
            entries: Mutex::new(LruCache::new(capacity)),
            ttl,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LruCache<String, Instant>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns true if the token is cached and not expired. A hit marks the
    /// entry as most recently used; an expired entry is removed.
    pub fn contains(&self, token: &str) -> bool {
        self.contains_at(token, Instant::now())
    }

    /// Inserts (or refreshes) a token, evicting the least recently used entry
    /// if the cache is full.
    pub fn insert(&self, token: String) {
        self.insert_at(token, Instant::now());
    }

    fn contains_at(&self, token: &str, now: Instant) -> bool {
        let mut entries = self.lock();
        match entries.get(token) {
            Some(inserted_at) if now.saturating_duration_since(*inserted_at) < self.ttl => true,
            Some(_) => {
                entries.pop(token);
                false
            }
            None => false,
        }
    }

    fn insert_at(&self, token: String, now: Instant) {
        self.lock().put(token, now);
    }

    pub fn remove(&self, token: &str) {
        self.lock().pop(token);
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_grows_beyond_max_entries() {
        let cache = InvalidTokenCache::new(100, Duration::from_secs(3600));
        for i in 0..10_000 {
            cache.insert(format!("*:development.{i}"));
        }
        assert_eq!(cache.len(), 100);
        assert!(!cache.contains("*:development.0"));
        assert!(cache.contains("*:development.9999"));
    }

    #[test]
    fn evicts_least_recently_used() {
        let cache = InvalidTokenCache::new(3, Duration::from_secs(3600));
        cache.insert("a:b.1".into());
        cache.insert("a:b.2".into());
        cache.insert("a:b.3".into());
        // Touch the oldest entry so it becomes most recently used.
        assert!(cache.contains("a:b.1"));
        cache.insert("a:b.4".into());
        assert!(cache.contains("a:b.1"));
        assert!(!cache.contains("a:b.2"));
        assert!(cache.contains("a:b.3"));
        assert!(cache.contains("a:b.4"));
    }

    #[test]
    fn frequently_seen_token_survives_a_flood() {
        let cache = InvalidTokenCache::new(100, Duration::from_secs(3600));
        cache.insert("a:b.misconfigured".into());
        for i in 0..10_000 {
            cache.insert(format!("a:b.junk{i}"));
            if i % 50 == 0 {
                assert!(cache.contains("a:b.misconfigured"));
            }
        }
        assert!(cache.contains("a:b.misconfigured"));
        assert_eq!(cache.len(), 100);
    }

    const TTL: Duration = Duration::from_secs(60);

    #[test]
    fn entries_expire_after_ttl() {
        let cache = InvalidTokenCache::new(100, TTL);
        let start = Instant::now();
        cache.insert_at("a:b.1".into(), start);

        assert!(cache.contains_at("a:b.1", start + TTL - Duration::from_secs(1)));
        assert!(!cache.contains_at("a:b.1", start + TTL));
        assert!(cache.is_empty());
    }

    #[test]
    fn reinserting_refreshes_ttl() {
        let cache = InvalidTokenCache::new(100, TTL);
        let start = Instant::now();
        cache.insert_at("a:b.1".into(), start);
        cache.insert_at("a:b.1".into(), start + TTL / 2);

        assert!(cache.contains_at("a:b.1", start + TTL));
    }

    #[test]
    fn remove_drops_entry() {
        let cache = InvalidTokenCache::default();
        cache.insert("a:b.1".into());
        cache.remove("a:b.1");
        assert!(!cache.contains("a:b.1"));
    }
}
