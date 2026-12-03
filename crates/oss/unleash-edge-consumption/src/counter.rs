const DEFAULT_FEATURES_INTERVAL_MS: u64 = 15_000;
const FEATURES_BUCKET_SIZE_MS: u64 = 5_000;
const DEFAULT_METRICS_INTERVAL_MS: u64 = 60_000;
const METRICS_BUCKET_SIZE_MS: u64 = 60_000;
const MAX_BUCKET_START_MS: u64 = 3_600_000;

/// Backend SDK requests carry the bucket of the polling interval they send in
/// the `Unleash-Interval` header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Counter {
    Features(IntervalBucket),
    Metrics(IntervalBucket),
    Frontend,
    StreamingConnections,
    StreamingEvents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IntervalBucket(u64);

impl Counter {
    pub fn features(interval_ms: Option<u64>) -> Self {
        let bucket = match interval_ms {
            None => 0,
            Some(i) if i <= DEFAULT_FEATURES_INTERVAL_MS => 0,
            Some(i) if i > MAX_BUCKET_START_MS => MAX_BUCKET_START_MS,
            Some(i) => {
                DEFAULT_FEATURES_INTERVAL_MS
                    + (i - DEFAULT_FEATURES_INTERVAL_MS) / FEATURES_BUCKET_SIZE_MS
                        * FEATURES_BUCKET_SIZE_MS
            }
        };
        Self::Features(IntervalBucket(bucket))
    }

    pub fn metrics(interval_ms: Option<u64>) -> Self {
        let bucket = match interval_ms {
            None => 0,
            Some(i) if i <= DEFAULT_METRICS_INTERVAL_MS => 0,
            Some(i) if i > MAX_BUCKET_START_MS => MAX_BUCKET_START_MS,
            Some(i) => i / METRICS_BUCKET_SIZE_MS * METRICS_BUCKET_SIZE_MS,
        };
        Self::Metrics(IntervalBucket(bucket))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_case::test_case;

    #[test_case(None, 0)]
    #[test_case(Some(0), 0)]
    #[test_case(Some(15_000), 0)]
    #[test_case(Some(15_001), 15_000)]
    #[test_case(Some(19_999), 15_000)]
    #[test_case(Some(20_000), 20_000)]
    #[test_case(Some(60_000), 60_000)]
    #[test_case(Some(3_600_000), 3_600_000)]
    #[test_case(Some(3_600_001), 3_600_000)]
    #[test_case(Some(u64::MAX), 3_600_000)]
    fn features_bucket(interval_ms: Option<u64>, bucket: u64) {
        assert_eq!(
            Counter::features(interval_ms),
            Counter::Features(IntervalBucket(bucket))
        );
    }

    #[test_case(None, 0)]
    #[test_case(Some(15_000), 0)]
    #[test_case(Some(60_000), 0)]
    #[test_case(Some(60_001), 60_000)]
    #[test_case(Some(119_999), 60_000)]
    #[test_case(Some(120_000), 120_000)]
    #[test_case(Some(3_600_000), 3_600_000)]
    #[test_case(Some(3_600_001), 3_600_000)]
    #[test_case(Some(u64::MAX), 3_600_000)]
    fn metrics_bucket(interval_ms: Option<u64>, bucket: u64) {
        assert_eq!(
            Counter::metrics(interval_ms),
            Counter::Metrics(IntervalBucket(bucket))
        );
    }
}
