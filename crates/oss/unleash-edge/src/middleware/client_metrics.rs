use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use http::HeaderValue;
use prometheus::{IntCounterVec, register_int_counter_vec};
use regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{LazyLock, RwLock};
use unleash_edge_appstate::AppState;

pub const INSTANCE_ID: &str = "instance_id";
pub const APP_NAME: &str = "app_name";
pub const SDK_NAME: &str = "sdk_name";
pub const SDK_VERSION: &str = "sdk_version";
pub const SPEC_VERSION: &str = "spec_version";
pub const ACCEPT_ENCODING: &str = "accept_encoding";
pub const PATH: &str = "path";

/// Label value for a header value that is malformed, unrecognised, or over a cardinality cap.
pub const OTHER: &str = "other";
/// Label value used when a header is not present.
pub const UNKNOWN: &str = "unknown";
/// Label value used for requests that did not match a route template.
pub const UNKNOWN_PATH: &str = "/{unknown}";

/// `unleash-sdk` names sent by the official SDKs (https://docs.getunleash.io/sdks), taken
/// from each SDK's source. Older releases used `unleash-client-*` names, which are still
/// in the field. Any other name is reported as [`OTHER`].
pub const KNOWN_SDK_NAMES: [&str; 28] = [
    "unleash-android-sdk",
    "unleash-brightscript",
    "unleash-client-dotnet",
    "unleash-client-flutter",
    "unleash-client-go",
    "unleash-client-java",
    "unleash-client-js",
    "unleash-client-nextjs",
    "unleash-client-node",
    "unleash-client-php",
    "unleash-client-python",
    "unleash-client-ruby",
    "unleash-client-rust",
    "unleash-client-swift",
    "unleash-cpp-sdk",
    "unleash-dotnet-sdk",
    "unleash-edge",
    "unleash-flutter-sdk",
    "unleash-go-sdk",
    "unleash-ios-sdk",
    "unleash-java-sdk",
    "unleash-js-sdk",
    "unleash-nextjs-sdk",
    "unleash-node-sdk",
    "unleash-php-sdk",
    "unleash-python-sdk",
    "unleash-ruby-sdk",
    "unleash-rust-sdk",
];

const MAX_VERSION_LENGTH: usize = 64;
const MAX_VERSIONS_PER_SDK: usize = 100;
const MAX_SPEC_VERSIONS: usize = 100;
const KNOWN_ENCODINGS: [&str; 6] = ["*", "br", "deflate", "gzip", "identity", "zstd"];

/// A set of label values that stops accepting new members once it is full.
/// Values admitted before the cap is reached keep being reported as themselves;
/// any new value after that is reported as [`OTHER`].
struct BoundedLabels {
    seen: RwLock<HashSet<String>>,
    max: usize,
}

impl BoundedLabels {
    fn new(max: usize) -> Self {
        Self {
            seen: RwLock::new(HashSet::new()),
            max,
        }
    }

    fn admit<'a>(&self, value: &'a str) -> &'a str {
        // Almost every request carries a value seen before, so take the shared lock first.
        if self
            .seen
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(value)
        {
            return value;
        }
        let mut seen = self.seen.write().unwrap_or_else(|e| e.into_inner());
        if seen.contains(value) {
            value
        } else if seen.len() < self.max {
            seen.insert(value.to_owned());
            value
        } else {
            OTHER
        }
    }
}

/// Two to four numeric components, an optional leading `v`, and an optional
/// pre-release or build suffix: `1.2`, `v1.2.3`, `1.2.3.4`, `9.2.0-beta.1`.
static VERSION_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v?\d{1,9}(?:\.\d{1,9}){1,3}(?:[-+][0-9A-Za-z.+-]{1,32})?$").unwrap()
});

fn is_version(version: &str) -> bool {
    version.len() <= MAX_VERSION_LENGTH && VERSION_PATTERN.is_match(version)
}

/// Turns the SDK headers of a request into label values drawn from a bounded set.
///
/// SDK names come from [`KNOWN_SDK_NAMES`]. Versions must look like a version number, and each SDK
/// keeps its own version cap, so a flood of versions for one SDK name cannot push the
/// versions of other SDKs into [`OTHER`].
pub struct ClientMetricLabels {
    sdk_versions: HashMap<&'static str, BoundedLabels>,
    spec_versions: BoundedLabels,
}

impl Default for ClientMetricLabels {
    fn default() -> Self {
        Self {
            sdk_versions: KNOWN_SDK_NAMES
                .iter()
                .map(|name| (*name, BoundedLabels::new(MAX_VERSIONS_PER_SDK)))
                .collect(),
            spec_versions: BoundedLabels::new(MAX_SPEC_VERSIONS),
        }
    }
}

impl ClientMetricLabels {
    /// Returns `(sdk_name, sdk_version)` for an `unleash-sdk` header of the form
    /// `name:version` (or `name@version`, as some documentation spells it).
    pub fn sdk<'h>(&self, header: Option<&'h HeaderValue>) -> (&'static str, &'h str) {
        let Some(header) = header else {
            return (UNKNOWN, UNKNOWN);
        };
        let Ok(value) = header.to_str() else {
            return (OTHER, OTHER);
        };
        let (name, version) = match value.split_once(':').or_else(|| value.rsplit_once('@')) {
            Some((name, version)) => (name, Some(version)),
            None => (value, None),
        };
        let Some((name, versions)) = self.sdk_versions.get_key_value(name) else {
            return (OTHER, OTHER);
        };
        let version = match version {
            None => UNKNOWN,
            Some(version) if is_version(version) => versions.admit(version),
            Some(_) => OTHER,
        };
        (name, version)
    }

    pub fn spec_version<'h>(&self, header: &'h HeaderValue) -> &'h str {
        match header.to_str() {
            Ok(spec) if is_version(spec) => self.spec_versions.admit(spec),
            _ => OTHER,
        }
    }
}

static CLIENT_METRIC_LABELS: LazyLock<ClientMetricLabels> =
    LazyLock::new(ClientMetricLabels::default);

/// Reduce an Accept-Encoding header to a canonical, sorted list of known codings.
fn normalize_accept_encoding(header: Option<&HeaderValue>) -> String {
    let Some(header) = header else {
        return "none".into();
    };
    let Ok(value) = header.to_str() else {
        return OTHER.into();
    };
    let codings: BTreeSet<&'static str> = value
        .split(',')
        .filter_map(|part| {
            let coding = part.split(';').next().unwrap_or("").trim();
            KNOWN_ENCODINGS
                .iter()
                .find(|known| known.eq_ignore_ascii_case(coding))
                .copied()
        })
        .collect();
    if codings.is_empty() {
        OTHER.into()
    } else {
        codings.into_iter().collect::<Vec<_>>().join(",")
    }
}

pub static CLIENT_SPEC_VERSION: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "client_spec_version",
        "The client spec version",
        &[APP_NAME, INSTANCE_ID, SDK_NAME, SDK_VERSION, SPEC_VERSION]
    )
    .unwrap()
});

pub static CLIENT_SDK_VERSION: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "client_sdk_version",
        "The client SDK version",
        &[APP_NAME, INSTANCE_ID, SDK_NAME, SDK_VERSION]
    )
    .unwrap()
});

pub static CONTENT_ENCODING_COUNTER: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "request_content_encoding",
        "The value of the Accept-encoding header",
        &[
            APP_NAME,
            INSTANCE_ID,
            ACCEPT_ENCODING,
            SDK_NAME,
            SDK_VERSION,
            PATH
        ]
    )
    .unwrap()
});

pub async fn extract_request_metrics(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let is_backstage = req.uri().path().contains("internal-backstage");
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| UNKNOWN_PATH.to_owned());
    let app_name = state.connect_via.app_name.as_str();
    let instance_id = state.connect_via.instance_id.as_str();
    let headers = req.headers().clone();
    let res = next.run(req).await;
    if res.status().is_success() && !is_backstage {
        let labels = &*CLIENT_METRIC_LABELS;
        let (sdk_name, version) = labels.sdk(headers.get("unleash-sdk"));
        let accept_encoding = normalize_accept_encoding(headers.get(http::header::ACCEPT_ENCODING));
        CONTENT_ENCODING_COUNTER
            .with_label_values(&[
                app_name,
                instance_id,
                accept_encoding.as_str(),
                sdk_name,
                version,
                path.as_str(),
            ])
            .inc();

        CLIENT_SDK_VERSION
            .with_label_values(&[app_name, instance_id, sdk_name, version])
            .inc();

        if let Some(client_spec) = headers.get("unleash-client-spec") {
            let spec = labels.spec_version(client_spec);
            CLIENT_SPEC_VERSION
                .with_label_values(&[app_name, instance_id, sdk_name, version, spec])
                .inc();
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(value: &str) -> HeaderValue {
        HeaderValue::from_str(value).unwrap()
    }

    #[test]
    fn known_sdks_keep_their_name_and_version() {
        let labels = ClientMetricLabels::default();

        assert_eq!(
            labels.sdk(Some(&header("unleash-node-sdk:6.12.2"))),
            ("unleash-node-sdk", "6.12.2")
        );
        assert_eq!(
            labels.sdk(Some(&header("unleash-client-java:9.2.0-beta.1"))),
            ("unleash-client-java", "9.2.0-beta.1")
        );
        assert_eq!(
            labels.sdk(Some(&header("unleash-java-sdk@10.0.1"))),
            ("unleash-java-sdk", "10.0.1")
        );
    }

    #[test]
    fn unrecognised_sdk_names_are_reported_as_other() {
        let labels = ClientMetricLabels::default();

        assert_eq!(
            labels.sdk(Some(&header("my-own-sdk:1.0.0"))),
            (OTHER, OTHER)
        );
        let long = format!("{}:1.0.0", "a".repeat(7000));
        assert_eq!(labels.sdk(Some(&header(&long))), (OTHER, OTHER));
        assert_eq!(labels.sdk(None), (UNKNOWN, UNKNOWN));
    }

    #[test]
    fn common_version_formats_are_kept() {
        let labels = ClientMetricLabels::default();

        for version in [
            "1.2",
            "v1.2.3",
            "1.2.3",
            "1.2.3.4",
            "9.2.0-beta.1",
            "2.0.0+build.5",
        ] {
            assert_eq!(
                labels.sdk(Some(&header(&format!("unleash-go-sdk:{version}")))),
                ("unleash-go-sdk", version),
                "{version}"
            );
        }
    }

    #[test]
    fn malformed_versions_are_reported_as_other() {
        let labels = ClientMetricLabels::default();

        for version in [
            "1",
            "1.2.3.4.5",
            "__VERSION__",
            "1.2.3; drop",
            &format!("1.0.0-{}", "x".repeat(70)),
        ] {
            assert_eq!(
                labels.sdk(Some(&header(&format!("unleash-go-sdk:{version}")))),
                ("unleash-go-sdk", OTHER),
                "{version}"
            );
        }
        assert_eq!(labels.spec_version(&header("5.1.9")), "5.1.9");
        assert_eq!(labels.spec_version(&header("spec-1")), OTHER);
    }

    #[test]
    fn a_version_flood_for_one_sdk_leaves_other_sdks_untouched() {
        let labels = ClientMetricLabels::default();

        for i in 0..5_000 {
            labels.sdk(Some(&header(&format!("unleash-node-sdk:1.0.{i}"))));
        }

        assert_eq!(
            labels.sdk(Some(&header("unleash-node-sdk:1.0.0"))),
            ("unleash-node-sdk", "1.0.0")
        );
        assert_eq!(
            labels.sdk(Some(&header("unleash-node-sdk:6.0.0"))),
            ("unleash-node-sdk", OTHER)
        );
        assert_eq!(
            labels.sdk(Some(&header("unleash-python-sdk:6.0.0"))),
            ("unleash-python-sdk", "6.0.0")
        );
    }

    #[test]
    fn accept_encoding_is_normalized() {
        assert_eq!(
            normalize_accept_encoding(Some(&header("gzip, deflate, br"))),
            "br,deflate,gzip"
        );
        assert_eq!(
            normalize_accept_encoding(Some(&header("br;q=1.0, GZIP;q=0.5, gzip"))),
            "br,gzip"
        );
        assert_eq!(
            normalize_accept_encoding(Some(&header("x-attacker-1234"))),
            OTHER
        );
        assert_eq!(normalize_accept_encoding(None), "none");
    }

    #[test]
    fn bounded_labels_stop_admitting_new_values_at_cap() {
        let bound = BoundedLabels::new(10);
        for i in 0..10 {
            let v = format!("v{i}");
            assert_eq!(bound.admit(&v), v);
        }

        assert_eq!(bound.admit("v-new"), OTHER);
        assert_eq!(bound.admit("v3"), "v3");
    }

    fn test_app_state(app_name: &str) -> AppState {
        use std::sync::Arc;
        use tokio::sync::RwLock;
        use unleash_edge_appstate::ContextEnricher;
        use unleash_edge_cli::AuthHeaders;
        use unleash_edge_feature_cache::FeatureCache;
        use unleash_edge_types::enterprise::{ApplicationLicenseState, LicenseState};
        use unleash_edge_types::metrics::MetricsCache;
        use unleash_edge_types::metrics::instance_data::EdgeInstanceData;
        use unleash_types::client_metrics::ConnectVia;
        AppState {
            token_validator: Arc::new(None),
            token_cache: Default::default(),
            engine_cache: Default::default(),
            features_cache: Arc::new(FeatureCache::new(Default::default())),
            metrics_cache: Arc::new(MetricsCache::default()),
            hydrator: None,
            delta_cache_manager: None,
            auth_headers: AuthHeaders::default(),
            connect_via: ConnectVia {
                app_name: app_name.into(),
                instance_id: "test".into(),
            },
            edge_instance_data: Arc::new(EdgeInstanceData::new(
                app_name,
                &ulid::Ulid::generate(),
                None,
            )),
            connected_instances: Arc::new(RwLock::new(vec![])),
            deny_list: vec![],
            allow_list: vec![],
            trust_proxy: false,
            proxy_trusted_servers: vec![],
            context_enricher: ContextEnricher::disabled(),
            license_state: ApplicationLicenseState::new(LicenseState::Valid),
        }
    }

    fn series_for_app(counter: &IntCounterVec, app_name: &str) -> Vec<Vec<(String, String)>> {
        use prometheus::core::Collector;
        counter
            .collect()
            .iter()
            .flat_map(|mf| mf.get_metric().to_vec())
            .map(|m| {
                m.get_label()
                    .iter()
                    .map(|l| (l.name().to_owned(), l.value().to_owned()))
                    .collect::<Vec<_>>()
            })
            .filter(|labels| labels.iter().any(|(k, v)| k == APP_NAME && v == app_name))
            .collect()
    }

    #[tokio::test]
    async fn hostile_headers_and_paths_do_not_create_unbounded_series() {
        use axum::Router;
        use axum::middleware::from_fn_with_state;
        use axum::routing::{get, post};
        use axum_test::TestServer;

        let app_name = "client-metrics-cardinality-test";
        let state = test_app_state(app_name);
        let router = Router::new()
            .route("/edge/validate", post(|| async { "ok" }))
            .route("/api/client/features/{name}", get(|| async { "ok" }))
            .layer(from_fn_with_state(state.clone(), extract_request_metrics))
            .with_state(state);
        let server = TestServer::new(router);

        for i in 0..2_000 {
            server
                .get(&format!("/api/client/features/feature-{i}"))
                .add_header("unleash-sdk", format!("sdk-{i}:{i}.0.0"))
                .add_header("accept-encoding", format!("attacker-{i}"))
                .add_header("unleash-client-spec", format!("{i}.0.0"))
                .await
                .assert_status_ok();
            server
                .post("/edge/validate")
                .add_header("unleash-sdk", format!("unleash-ruby-sdk:1.0.{i}"))
                .add_header("accept-encoding", format!("gzip;q={i}"))
                .await
                .assert_status_ok();
        }

        let label_values = |counter: &IntCounterVec, label: &str| -> HashSet<String> {
            series_for_app(counter, app_name)
                .iter()
                .flat_map(|labels| {
                    labels
                        .iter()
                        .filter(|(k, _)| k == label)
                        .map(|(_, v)| v.clone())
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        assert_eq!(
            label_values(&CONTENT_ENCODING_COUNTER, PATH),
            HashSet::from([
                "/api/client/features/{name}".to_string(),
                "/edge/validate".to_string()
            ])
        );
        assert_eq!(
            label_values(&CONTENT_ENCODING_COUNTER, ACCEPT_ENCODING),
            HashSet::from([OTHER.to_string(), "gzip".to_string()])
        );
        assert_eq!(
            label_values(&CLIENT_SDK_VERSION, SDK_NAME),
            HashSet::from([OTHER.to_string(), "unleash-ruby-sdk".to_string()])
        );
        assert!(label_values(&CLIENT_SDK_VERSION, SDK_VERSION).len() <= MAX_VERSIONS_PER_SDK + 1);
        assert!(label_values(&CLIENT_SPEC_VERSION, SPEC_VERSION).len() <= MAX_SPEC_VERSIONS + 1);
    }
}
