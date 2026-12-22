use prometheus::core::{Collector, Desc};
use prometheus::{IntCounterVec, IntGaugeVec, Opts, proto::MetricFamily, register_int_counter_vec};
use std::sync::{Arc, LazyLock, Mutex};
use unleash_edge_feature_filters::referenced_segments;
use unleash_types::client_features::ClientFeatures;
use xxhash_rust::xxh3::Xxh3;

const ENVIRONMENT_LABEL: &str = "environment";
const SOURCE_LABEL: &str = "source";
const KIND_LABEL: &str = "kind";

/// Feature state restored from persistent storage during startup.
pub const HYDRATION_SOURCE: &str = "hydration";
/// Feature state applied from delta polling or upstream SSE events, including hydration events.
pub const DELTA_SOURCE: &str = "delta";
/// Feature state applied from a full polling response.
pub const FULL_SOURCE: &str = "full";
/// Feature state loaded or reloaded from an offline bootstrap file.
pub const OFFLINE_SOURCE: &str = "offline";

/// Expose zero-valued counters before refresh work starts. Repeated calls preserve counts.
pub fn initialize_feature_refresh_metrics(environment: &str) {
    for source in [HYDRATION_SOURCE, DELTA_SOURCE, FULL_SOURCE, OFFLINE_SOURCE] {
        FEATURE_STATE_WARNINGS.with_label_values(&[environment, source]);
    }
    for kind in ["parse", "stream", "fetch"] {
        FEATURE_REFRESH_ERRORS.with_label_values(&[environment, kind]);
    }
}

static FEATURE_STATE_WARNINGS: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "edge_feature_state_warnings_total",
        "Total number of feature state compile warnings that caused toggles to be discarded",
        &[ENVIRONMENT_LABEL, SOURCE_LABEL]
    )
    .expect("failed to register edge_feature_state_warnings_total")
});

static FEATURE_REFRESH_ERRORS: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "edge_feature_refresh_errors_total",
        "Total number of background feature refresh errors",
        &[ENVIRONMENT_LABEL, KIND_LABEL]
    )
    .expect("failed to register edge_feature_refresh_errors_total")
});

#[derive(Clone)]
struct AppliedState {
    lock: Arc<Mutex<()>>,
    revision: IntGaugeVec,
    fingerprint: IntGaugeVec,
}

impl Collector for AppliedState {
    fn desc(&self) -> Vec<&Desc> {
        let mut descriptors = self.revision.desc();
        descriptors.extend(self.fingerprint.desc());
        descriptors
    }

    fn collect(&self) -> Vec<MetricFamily> {
        let _guard = self.lock.lock().unwrap();
        let mut families = self.revision.collect();
        families.extend(self.fingerprint.collect());
        families
    }
}

static APPLIED: LazyLock<AppliedState> = LazyLock::new(|| {
    let gauge = |name, help| IntGaugeVec::new(Opts::new(name, help), &[ENVIRONMENT_LABEL]).unwrap();
    let collector = AppliedState {
        lock: Arc::default(),
        revision: gauge(
            "edge_last_applied_revision_id",
            "Last feature revision ID successfully applied by Edge",
        ),
        fingerprint: gauge(
            "edge_feature_state_fingerprint",
            "First 52 bits of the xxh3 64-bit hash of cached features and referenced segments",
        ),
    };
    prometheus::register(Box::new(collector.clone())).unwrap();
    collector
});

const FINGERPRINT_GAUGE_BITS: u32 = 52;

fn fingerprint_sample(fingerprint: u64) -> i64 {
    (fingerprint >> (u64::BITS - FINGERPRINT_GAUGE_BITS)) as i64
}

fn fingerprint(environment_state: &ClientFeatures) -> u64 {
    let mut hasher = Xxh3::new();
    let mut buffer = Vec::new();
    for feature in &environment_state.features {
        buffer.clear();
        serde_json::to_writer(&mut buffer, feature).unwrap();
        hasher.update(&buffer);
    }
    for segment in referenced_segments(
        &environment_state.features,
        environment_state.segments.as_deref(),
    )
    .into_iter()
    .flatten()
    {
        buffer.clear();
        serde_json::to_writer(&mut buffer, segment).unwrap();
        hasher.update(&buffer);
    }
    hasher.digest()
}

pub fn observe_feature_state_warnings(environment: &str, source: &str, count: usize) {
    if count > 0 {
        FEATURE_STATE_WARNINGS
            .with_label_values(&[environment, source])
            .inc_by(count as u64);
    }
}

pub fn observe_feature_refresh_error(environment: &str, kind: &str) {
    FEATURE_REFRESH_ERRORS
        .with_label_values(&[environment, kind])
        .inc();
}

pub fn observe_applied_state(environment: &str, environment_state: &ClientFeatures) {
    let revision_id = environment_state
        .meta
        .as_ref()
        .and_then(|meta| meta.revision_id);
    observe_refresh(environment, environment_state, revision_id);
}

// The cached response may retain metadata from an earlier full refresh.
// Only the current update can tell us which revision was just applied.
pub(crate) fn observe_refresh(
    environment: &str,
    environment_state: &ClientFeatures,
    revision_id: Option<usize>,
) {
    let fingerprint_value = fingerprint_sample(fingerprint(environment_state));
    let _guard = APPLIED.lock.lock().unwrap();
    APPLIED
        .fingerprint
        .with_label_values(&[environment])
        .set(fingerprint_value);
    if let Some(revision_id) = revision_id {
        APPLIED
            .revision
            .with_label_values(&[environment])
            .set(i64::try_from(revision_id).unwrap_or(i64::MAX));
    } else {
        let _ = APPLIED.revision.remove_label_values(&[environment]);
    }
}

pub fn forget_applied_state(environment: &str) {
    let _guard = APPLIED.lock.lock().unwrap();
    let _ = APPLIED.revision.remove_label_values(&[environment]);
    let _ = APPLIED.fingerprint.remove_label_values(&[environment]);
}

pub fn feature_state_warnings_total(environment: &str, source: &str) -> u64 {
    FEATURE_STATE_WARNINGS
        .with_label_values(&[environment, source])
        .get()
}

#[cfg(test)]
pub(crate) fn scraped_gauge(environment: &str, name: &str) -> Option<f64> {
    // Looking up the label on a gauge directly would create a missing series.
    prometheus::gather()
        .iter()
        .find(|family| family.name() == name)
        .and_then(|family| {
            family.get_metric().iter().find(|metric| {
                metric
                    .get_label()
                    .iter()
                    .any(|label| label.value() == environment)
            })
        })
        .map(|metric| metric.get_gauge().value())
}

#[cfg(test)]
pub(crate) fn applied_metrics(environment: &str) -> (i64, i64) {
    let _guard = APPLIED.lock.lock().unwrap();
    (
        APPLIED.revision.with_label_values(&[environment]).get(),
        APPLIED.fingerprint.with_label_values(&[environment]).get(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use unleash_edge_feature_cache::FeatureCache;
    use unleash_edge_feature_filters::{FeatureFilterSet, filter_client_features};
    use unleash_edge_types::tokens::EdgeToken;
    use unleash_types::client_features::{ClientFeaturesDelta, DeltaEvent};

    fn snapshot() -> ClientFeatures {
        serde_json::from_str(
            r#"{
          "version":2, "meta":{"revisionId":7},
          "features":[
            {"name":"beta","enabled":true,"strategies":[
              {"name":"custom","parameters":{"a":"1","b":"2"},"segments":[9,3],
               "constraints":[{"contextName":"userId","operator":"IN","values":["42"]}]}
            ]},
            {"name":"alpha","enabled":false}
          ],
          "segments":[{"id":9,"constraints":[]},{"id":3,"constraints":[]}]
        }"#,
        )
        .unwrap()
    }

    fn served_state(cache: &FeatureCache, key: &str) -> (Vec<u8>, u64) {
        let cached = cache.get(key).unwrap();
        let response = filter_client_features(&cached, &FeatureFilterSet::default());
        (serde_json::to_vec(&response).unwrap(), fingerprint(&cached))
    }

    #[test]
    fn cache_orders_the_response_before_fingerprinting() {
        let cache = FeatureCache::default();
        cache.insert("first".into(), snapshot());
        let expected = served_state(&cache, "first");
        assert!((0..1_i64 << 52).contains(&fingerprint_sample(expected.1)));
        let mut state = snapshot();
        assert_ne!(fingerprint(&state), expected.1);
        state.features.reverse();
        state.segments.as_mut().unwrap().reverse();
        let params = state.features[1].strategies.as_mut().unwrap()[0]
            .parameters
            .as_mut()
            .unwrap();
        params.clear();
        params.insert("b".into(), "2".into());
        params.insert("a".into(), "1".into());
        cache.insert("second".into(), state.clone());
        assert_eq!(served_state(&cache, "second"), expected);
        state.meta.as_mut().unwrap().revision_id = Some(8);
        assert_eq!(fingerprint(&state), expected.1);
    }

    #[test]
    fn unreferenced_global_segments_do_not_change_response_or_fingerprint() {
        let cache = FeatureCache::default();
        cache.insert("env".into(), snapshot());
        let expected = served_state(&cache, "env");
        let mut segment = snapshot().segments.unwrap().remove(0);
        segment.id = 42;
        for event in [
            DeltaEvent::SegmentUpdated {
                event_id: 8,
                segment,
            },
            DeltaEvent::SegmentRemoved {
                event_id: 9,
                segment_id: 42,
            },
        ] {
            cache.apply_delta(
                "env".into(),
                &ClientFeaturesDelta {
                    events: vec![event],
                },
            );
            assert_eq!(served_state(&cache, "env"), expected);
        }
    }

    #[test]
    fn content_changes_at_fixed_revision() {
        let mut state = snapshot();
        let mut previous = fingerprint(&state);
        let changes: [fn(&mut ClientFeatures); 4] = [
            |s| s.features[0].enabled = false,
            |s| s.features[0].strategies.as_mut().unwrap()[0].name.push('x'),
            |s| {
                s.features[0].strategies.as_mut().unwrap()[0]
                    .constraints
                    .as_mut()
                    .unwrap()[0]
                    .inverted = true
            },
            |s| {
                s.segments.as_mut().unwrap()[0].constraints =
                    s.features[0].strategies.as_ref().unwrap()[0]
                        .constraints
                        .clone()
                        .unwrap()
            },
        ];
        for change in changes {
            change(&mut state);
            assert_ne!(fingerprint(&state), previous);
            previous = fingerprint(&state);
        }
    }

    #[test]
    fn hydration_deltas_and_full_refresh_converge() {
        let token = EdgeToken::try_from("*:convergence.secret".to_string()).unwrap();
        let cache = FeatureCache::default();
        let key = "convergence";
        let read = || served_state(&cache, key);
        let apply = |event| {
            cache.apply_delta(
                key.into(),
                &ClientFeaturesDelta {
                    events: vec![event],
                },
            )
        };
        let state = snapshot();
        cache.modify(key.into(), &token, state.clone());
        let expected = read();
        let segments = state.segments.clone().unwrap();
        apply(DeltaEvent::Hydration {
            event_id: 7,
            features: state.features.clone(),
            segments: segments.clone(),
        });
        assert_eq!(read(), expected);
        apply(DeltaEvent::SegmentRemoved {
            event_id: 8,
            segment_id: 9,
        });
        let removed = read();
        assert_ne!(removed.1, expected.1);
        apply(DeltaEvent::FeatureRemoved {
            event_id: 9,
            feature_name: "beta".into(),
            project: "default".into(),
        });
        assert_ne!(read().1, removed.1);
        apply(DeltaEvent::SegmentUpdated {
            event_id: 10,
            segment: segments[0].clone(),
        });
        apply(DeltaEvent::FeatureUpdated {
            event_id: 11,
            feature: state.features[0].clone(),
        });
        assert_eq!(read(), expected);
        assert_eq!(
            cache.get(key).unwrap().meta.as_ref().unwrap().revision_id,
            Some(7)
        );
        cache.modify(key.into(), &token, ClientFeatures::default());
        assert_eq!(read().1, fingerprint(&ClientFeatures::default()));
        cache.modify(key.into(), &token, state);
        assert_eq!(read(), expected);
    }

    #[test]
    fn fingerprint_golden_value() {
        assert_eq!(fingerprint(&snapshot()), 8690552681331528511);
    }

    #[test]
    fn scrape_omits_unknown_revision_and_evicted_state() {
        let env = "fingerprint-scrape-test";
        let sample = |name| scraped_gauge(env, name);
        let mut state = snapshot();
        observe_applied_state(env, &state);
        assert_eq!(sample("edge_last_applied_revision_id"), Some(7.0));
        state.meta = None;
        observe_applied_state(env, &state);
        assert_eq!(sample("edge_last_applied_revision_id"), None);
        assert_eq!(
            sample("edge_feature_state_fingerprint"),
            Some(fingerprint_sample(fingerprint(&state)) as f64)
        );
        forget_applied_state(env);
        assert_eq!(sample("edge_feature_state_fingerprint"), None);
    }

    #[test]
    fn initialization_exposes_zero_counters_without_resetting_them() {
        let environment = "metrics-initialization-test";
        initialize_feature_refresh_metrics(environment);
        // Gather like /metrics: reading a counter through with_label_values would
        // create the missing series and mask a broken initialization path.
        let gathered = prometheus::gather();
        for (name, expected_series) in [
            ("edge_feature_state_warnings_total", 4),
            ("edge_feature_refresh_errors_total", 3),
        ] {
            let family = gathered.iter().find(|m| m.name() == name).unwrap();
            let series: Vec<_> = family
                .get_metric()
                .iter()
                .filter(|m| {
                    m.get_label()
                        .iter()
                        .any(|l| l.name() == ENVIRONMENT_LABEL && l.value() == environment)
                })
                .collect();
            assert_eq!(series.len(), expected_series);
            assert!(series.iter().all(|m| m.get_counter().value() == 0.0));
        }
        observe_feature_state_warnings(environment, DELTA_SOURCE, 2);
        observe_feature_refresh_error(environment, "stream");
        initialize_feature_refresh_metrics(environment);
        assert_eq!(feature_state_warnings_total(environment, DELTA_SOURCE), 2);
        assert_eq!(
            FEATURE_REFRESH_ERRORS
                .with_label_values(&[environment, "stream"])
                .get(),
            1
        );
    }
}
