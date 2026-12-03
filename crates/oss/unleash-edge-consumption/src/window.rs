use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};

use ahash::RandomState;
use papaya::{Equivalent, HashMap, ResizeMode};

use crate::TokenKey;
use crate::counter::Counter;

/// Never cleared: a new window replaces it when it is sealed.
///
/// papaya's reads take no lock, so once a key exists, counting it is one
/// atomic add and threads only contend when they count the same key.
#[derive(Debug)]
pub struct OpenWindow {
    counts: HashMap<(TokenKey, Counter), AtomicU64, RandomState>,
}

/// Looks a key up without cloning the token key: on a hot key, the `Arc`
/// reference count would be one more contended atomic per request.
#[derive(Hash)]
struct KeyRef<'a>(&'a TokenKey, Counter);

impl Equivalent<(TokenKey, Counter)> for KeyRef<'_> {
    fn equivalent(&self, key: &(TokenKey, Counter)) -> bool {
        *self.0 == key.0 && self.1 == key.1
    }
}

impl Default for OpenWindow {
    fn default() -> Self {
        Self {
            counts: HashMap::builder()
                // aHash, not the default SipHash: about 2x faster per call on
                // 46-byte keys, and needed to beat today's tally under contention.
                .hasher(RandomState::new())
                // papaya's default incremental resize copies the old table a
                // chunk at a time, on each insert. We only insert a key the
                // first time it's counted in a window, so after the first few
                // requests a resize could stall half done, and every lookup
                // would then search both the old and new tables. Blocking pays
                // for the whole copy once, on an insert.
                .resize_mode(ResizeMode::Blocking)
                .build(),
        }
    }
}

impl OpenWindow {
    pub fn count(&self, token_key: &TokenKey, counter: Counter) {
        let counts = self.counts.pin();
        let count = match counts.get(&KeyRef(token_key, counter)) {
            Some(count) => count,
            None => counts.get_or_insert_with((token_key.clone(), counter), AtomicU64::default),
        };
        count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Vec<(TokenKey, Counter, u64)> {
        let mut counts: Vec<_> = self
            .counts
            .pin()
            .iter()
            .map(|((token_key, counter), count)| {
                (token_key.clone(), *counter, count.load(Ordering::Relaxed))
            })
            .collect();
        counts.sort_unstable_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        counts
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::thread;

    use proptest::prelude::*;

    use super::*;

    fn all_counters() -> [Counter; 6] {
        [
            Counter::features(None),
            Counter::features(Some(30_000)),
            Counter::metrics(None),
            Counter::Frontend,
            Counter::StreamingConnections,
            Counter::StreamingEvents,
        ]
    }

    fn token(n: usize) -> TokenKey {
        TokenKey::from_v1_secret(&format!("*:development.secret-{n}"))
    }

    #[test]
    fn empty_window_has_an_empty_snapshot() {
        let window = OpenWindow::default();

        assert!(window.snapshot().is_empty());
    }

    #[test]
    fn key_ref_finds_a_counted_key() {
        let window = OpenWindow::default();
        let (key, counter) = (token(1), Counter::features(Some(20_000)));
        window.count(&key, counter);

        assert!(window.counts.pin().get(&KeyRef(&key, counter)).is_some());
    }

    #[test]
    fn snapshot_is_sorted_by_token_key_then_counter() {
        let window = OpenWindow::default();
        let (a, b) = (token(1).min(token(2)), token(1).max(token(2)));
        window.count(&b, Counter::Frontend);
        window.count(&a, Counter::metrics(None));
        window.count(&a, Counter::features(Some(20_000)));
        window.count(&a, Counter::features(None));
        window.count(&a, Counter::features(None));

        assert_eq!(
            window.snapshot(),
            vec![
                (a.clone(), Counter::features(None), 2),
                (a.clone(), Counter::features(Some(20_000)), 1),
                (a, Counter::metrics(None), 1),
                (b, Counter::Frontend, 1),
            ]
        );
    }

    #[test]
    fn concurrent_increments_are_all_counted() {
        const THREADS: usize = 16;
        const INCREMENTS: usize = 100_000;
        const SPREAD_TOKENS: usize = 500;
        let window = Arc::new(OpenWindow::default());
        let hot = token(usize::MAX);
        let spread: Arc<Vec<TokenKey>> = Arc::new((0..SPREAD_TOKENS).map(token).collect());
        let counters = all_counters();

        let handles: Vec<_> = (0..THREADS)
            .map(|t| {
                let (window, hot, spread) = (window.clone(), hot.clone(), spread.clone());
                thread::spawn(move || {
                    for i in 0..INCREMENTS {
                        if i % 2 == 0 {
                            window.count(&hot, Counter::Frontend);
                        } else {
                            let key = &spread[(i / 2 + t) % SPREAD_TOKENS];
                            window.count(key, counters[i % counters.len()]);
                        }
                    }
                })
            })
            .collect();
        handles.into_iter().for_each(|h| h.join().unwrap());

        let mut expected: BTreeMap<(TokenKey, Counter), u64> = BTreeMap::new();
        for t in 0..THREADS {
            for i in 0..INCREMENTS {
                let key = if i % 2 == 0 {
                    (hot.clone(), Counter::Frontend)
                } else {
                    (
                        spread[(i / 2 + t) % SPREAD_TOKENS].clone(),
                        counters[i % counters.len()],
                    )
                };
                *expected.entry(key).or_default() += 1;
            }
        }
        let snapshot = window.snapshot();
        let total: u64 = snapshot.iter().map(|(_, _, n)| n).sum();
        let actual: BTreeMap<_, _> = snapshot.into_iter().map(|(k, c, n)| ((k, c), n)).collect();

        assert_eq!(total, (THREADS * INCREMENTS) as u64);
        assert_eq!(actual, expected);
    }

    fn any_counter() -> impl Strategy<Value = Counter> {
        prop_oneof![
            any::<Option<u64>>().prop_map(Counter::features),
            any::<Option<u64>>().prop_map(Counter::metrics),
            Just(Counter::Frontend),
            Just(Counter::StreamingConnections),
            Just(Counter::StreamingEvents),
        ]
    }

    proptest! {
        #[test]
        fn snapshot_matches_sequential_model(
            increments in prop::collection::vec((0usize..20, any_counter()), 0..500)
        ) {
            let window = OpenWindow::default();
            let mut model: BTreeMap<(TokenKey, Counter), u64> = BTreeMap::new();
            for (n, counter) in increments {
                window.count(&token(n), counter);
                *model.entry((token(n), counter)).or_default() += 1;
            }

            let expected: Vec<_> = model.into_iter().map(|((k, c), n)| (k, c, n)).collect();
            prop_assert_eq!(window.snapshot(), expected);
        }
    }
}
