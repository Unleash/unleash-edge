use std::sync::{Arc, LazyLock};

use axum::Json;
use axum::extract::{FromRef, State};
use axum::routing::{Router, post};
use prometheus::{IntCounter, register_int_counter};
use tracing::{instrument, warn};
use unleash_edge_appstate::AppState;
use unleash_edge_appstate::edge_token_extractor::{AuthState, AuthToken};
use unleash_edge_metrics::client_metrics::{register_bulk_metrics, register_client_metrics};
use unleash_edge_types::errors::EdgeError;
use unleash_edge_types::metrics::MetricsCache;
use unleash_edge_types::metrics::instance_data::{
    EdgeInstanceData, MAX_DISTINCT_INSTANCES, merge_report, report_counts,
};
use unleash_edge_types::{AcceptedJson, BatchMetricsRequestBody, EdgeAcceptedJsonResult};
use unleash_types::client_metrics::{ClientMetrics, ConnectVia};

#[utoipa::path(
    post,
    path = "/metrics",
    context_path = "/api/client",
    summary = "Register client usage metrics",
    description = "Accepts usage metrics from a backend SDK. The metrics record how many times each flag evaluated to enabled and disabled in a time window, and how many times each variant was returned. Edge forwards the metrics to the upstream Unleash instance.",
    responses(
        (status = 202, description = "The metrics were accepted"),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint"),
    ),
    request_body = ClientMetrics,
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, metrics))]
pub async fn post_metrics(
    State(app_state): State<MetricsState>,
    AuthToken(edge_token): AuthToken,
    Json(metrics): Json<ClientMetrics>,
) -> EdgeAcceptedJsonResult<()> {
    register_client_metrics(edge_token, metrics, app_state.metrics_cache.clone());
    Ok(AcceptedJson { body: () })
}

#[utoipa::path(
post,
path = "/bulk",
context_path = "/api/client/metrics",
summary = "Send metrics in bulk",
description = "Accepts application registrations and usage metrics from multiple clients in a single request. Edge keeps the metrics that match the token's environment and forwards them to the upstream Unleash instance.",
responses(
(status = 202, description = "The metrics were accepted"),
(status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
),
request_body = BatchMetricsRequestBody,
security(
("Authorization" = [])
)
)]
#[instrument(skip(app_state, edge_token, bulk_metrics))]
pub async fn post_bulk_metrics(
    State(app_state): State<MetricsState>,
    AuthToken(edge_token): AuthToken,
    Json(bulk_metrics): Json<BatchMetricsRequestBody>,
) -> EdgeAcceptedJsonResult<()> {
    register_bulk_metrics(
        &app_state.metrics_cache,
        &app_state.connect_via,
        &edge_token,
        bulk_metrics,
    );
    Ok(AcceptedJson { body: () })
}

static REFUSED_INSTANCE_REPORTS: LazyLock<IntCounter> = LazyLock::new(|| {
    register_int_counter!(
        "edge_instance_data_refused_reports_total",
        "Total number of downstream instance reports turned away because our buffer was full"
    )
    .expect("failed to register edge_instance_data_refused_reports_total")
});

#[instrument(skip(app_state, _edge_token, instance_data))]
pub async fn post_edge_instance_data(
    State(app_state): State<MetricsState>,
    AuthToken(_edge_token): AuthToken,
    Json(instance_data): Json<EdgeInstanceData>,
) -> EdgeAcceptedJsonResult<()> {
    let mut connected_instances = app_state.connected_instances.write().await;

    // Reject if at cap. Count includes incoming report to prevent cap violations.
    // Sender will retry on 503 until next successful post clears the buffer
    let (_, distinct) = report_counts(connected_instances.iter().chain([&instance_data]));
    if distinct > MAX_DISTINCT_INSTANCES && !connected_instances.is_empty() {
        REFUSED_INSTANCE_REPORTS.inc();
        warn!(
            "Already at the cap of {MAX_DISTINCT_INSTANCES} instances, so turning away the \
             report from {}. Check whether our upstream is accepting instance data.",
            instance_data.identifier
        );
        return Err(EdgeError::NotReady);
    }
    merge_report(&mut connected_instances, instance_data);
    Ok(AcceptedJson { body: () })
}

#[derive(Clone)]
pub struct MetricsState {
    pub metrics_cache: Arc<MetricsCache>,
    pub connect_via: ConnectVia,
    pub connected_instances: Arc<tokio::sync::RwLock<Vec<EdgeInstanceData>>>,
}

impl FromRef<AppState> for MetricsState {
    fn from_ref(app: &AppState) -> Self {
        Self {
            metrics_cache: Arc::clone(&app.metrics_cache),
            connect_via: app.connect_via.clone(),
            connected_instances: Arc::clone(&app.connected_instances),
        }
    }
}

pub(crate) fn metrics_router_for<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    MetricsState: FromRef<S>,
    AuthState: FromRef<S>,
{
    Router::new()
        .route("/metrics", post(post_metrics))
        .route("/metrics/bulk", post(post_bulk_metrics))
        .route("/metrics/edge", post(post_edge_instance_data))
}

pub fn router() -> Router<AppState> {
    metrics_router_for::<AppState>()
}

#[cfg(test)]
mod tests {
    use axum::extract::FromRef;
    use axum::http::StatusCode;
    use axum_test::TestServer;
    use chrono::{DateTime, TimeZone, Utc};
    use maplit::hashmap;
    use std::collections::{BTreeMap, HashMap};
    use std::str::FromStr;
    use std::sync::Arc;
    use ulid::Ulid;
    use unleash_edge_appstate::edge_token_extractor::AuthState;
    use unleash_edge_cli::AuthHeaders;
    use unleash_edge_types::metrics::instance_data::{
        EdgeInstanceData, MAX_DISTINCT_INSTANCES, report_counts,
    };
    use unleash_edge_types::metrics::{ImpactMetricsKey, MetricsCache};
    use unleash_edge_types::tokens::EdgeToken;
    use unleash_edge_types::{BatchMetricsRequestBody, MetricsKey, TokenCache};
    use unleash_types::client_metrics::SdkType::Backend;
    use unleash_types::client_metrics::{
        ClientApplication, ClientMetrics, ClientMetricsEnv, ConnectVia, ImpactMetric, MetricBucket,
        MetricsMetadata, NumericMetricSample, ToggleStats,
    };

    use crate::metrics::{MetricsState, metrics_router_for};
    #[derive(Clone)]
    struct TestState {
        auth: AuthState,
        metrics: MetricsState,
    }

    impl FromRef<TestState> for AuthState {
        fn from_ref(s: &TestState) -> Self {
            s.auth.clone()
        }
    }

    impl FromRef<TestState> for MetricsState {
        fn from_ref(s: &TestState) -> Self {
            s.metrics.clone()
        }
    }

    async fn build_metrics_server(metrics_cache: Arc<MetricsCache>) -> TestServer {
        build_server(metrics_cache, Arc::new(tokio::sync::RwLock::new(vec![])))
    }

    fn build_server(
        metrics_cache: Arc<MetricsCache>,
        connected_instances: Arc<tokio::sync::RwLock<Vec<EdgeInstanceData>>>,
    ) -> TestServer {
        let test_state = TestState {
            auth: AuthState {
                auth_headers: AuthHeaders::default(),
                token_cache: Arc::new(TokenCache::default()),
            },
            metrics: MetricsState {
                metrics_cache,
                connect_via: ConnectVia {
                    app_name: "test".into(),
                    instance_id: Ulid::generate().to_string(),
                },
                connected_instances,
            },
        };

        let router = metrics_router_for::<TestState>().with_state(test_state);
        TestServer::builder().http_transport().build(router)
    }

    #[tokio::test]
    pub async fn correctly_aggregates_data() {
        let metrics_cache = Arc::new(MetricsCache::default());
        let token_cache: Arc<TokenCache> = Arc::new(TokenCache::default());
        let token =
            EdgeToken::from_str("*:development.abc123def").expect("Failed to build edge token");
        token_cache.insert(token.token.clone(), token.clone());

        let server = build_metrics_server(metrics_cache.clone()).await;
        make_metrics_post_request(server, &token.token).await;
        let cache = metrics_cache.clone();
        assert!(!cache.metrics.is_empty());
        let found_metric = cache
            .metrics
            .get(&MetricsKey {
                app_name: "some-app".into(),
                feature_name: "some-feature".into(),
                timestamp: DateTime::parse_from_rfc3339("1867-11-07T12:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                environment: "development".into(),
            })
            .unwrap();

        let expected = ClientMetricsEnv {
            app_name: "some-app".into(),
            feature_name: "some-feature".into(),
            environment: "development".into(),
            timestamp: DateTime::parse_from_rfc3339("1867-11-07T12:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
            yes: 1,
            no: 0,
            variants: HashMap::new(),
            metadata: MetricsMetadata {
                platform_name: None,
                platform_version: None,
                sdk_version: None,
                sdk_type: None,
                yggdrasil_version: None,
                sdk_flavor: None,
                sdk_flavor_version: None,
            },
        };

        assert_eq!(found_metric.yes, expected.yes);
        assert_eq!(found_metric.yes, 1);
        assert_eq!(found_metric.no, 0);
        assert_eq!(found_metric.no, expected.no);

        let impact_key = ImpactMetricsKey {
            app_name: "some-app".into(),
            environment: "development".into(),
        };
        let impact_metrics = cache.impact_metrics.get(&impact_key).unwrap();
        assert_eq!(impact_metrics.value().len(), 1);

        let impact_metric = &impact_metrics.value()[0];

        let expected_impact_metric = ImpactMetric::Counter {
            name: "test_counter".into(),
            help: "Test counter metric".into(),
            samples: vec![NumericMetricSample {
                value: 1.0,
                labels: Some(BTreeMap::from([
                    ("label1".into(), "value1".into()),
                    ("label2".into(), "value2".into()),
                    ("origin".into(), "edge".into()),
                ])),
            }],
        };

        assert_eq!(impact_metric.impact_metric, expected_impact_metric);
    }

    #[tokio::test]
    pub async fn bulk_metrics_endpoint_correctly_accepts_data() {
        let metrics_cache = Arc::new(MetricsCache::default());
        let token_cache: Arc<TokenCache> = Arc::new(TokenCache::default());
        let token =
            EdgeToken::from_str("*:development.abc123def").expect("Failed to build edge token");
        token_cache.insert(token.token.clone(), token.clone());
        let server = build_metrics_server(metrics_cache.clone()).await;
        make_bulk_metrics_post_request(server, &token.token).await;
    }

    #[tokio::test]
    pub async fn metrics_endpoint_accepts_payload_without_bucket() {
        let metrics_cache = Arc::new(MetricsCache::default());
        let token =
            EdgeToken::from_str("*:development.abc123def").expect("Failed to build edge token");

        let server = build_metrics_server(metrics_cache.clone()).await;
        make_metrics_post_request_without_bucket(server, &token.token).await;

        assert!(metrics_cache.metrics.is_empty());
    }

    #[tokio::test]
    pub async fn bulk_metrics_endpoint_correctly_refuses_metrics_without_auth_header() {
        let metrics_cache = Arc::new(MetricsCache::default());
        let server = build_metrics_server(metrics_cache.clone()).await;
        let request = server
            .post("/metrics/bulk")
            .json(
                &serde_json::to_value(BatchMetricsRequestBody {
                    applications: vec![],
                    metrics: vec![],
                    impact_metrics: None,
                    seen_tokens: None,
                })
                .expect("Failed to parse Batch metrics request body"),
            )
            .await;
        assert_eq!(request.status_code(), StatusCode::FORBIDDEN);
    }

    async fn make_metrics_post_request(server: TestServer, authorization: &str) {
        let client_metric = ClientMetrics {
            app_name: "some-app".into(),
            instance_id: Some("some-instance".into()),
            connection_id: Some("some-connection".into()),
            bucket: Some(MetricBucket {
                start: Utc.with_ymd_and_hms(1867, 11, 7, 12, 0, 0).unwrap(),
                stop: Utc.with_ymd_and_hms(1934, 11, 7, 12, 0, 0).unwrap(),
                toggles: hashmap! {
                    "some-feature".to_string() => ToggleStats {
                        yes: 1,
                        no: 0,
                        variants: hashmap! {}
                    }
                },
            }),
            environment: Some("development".into()),
            impact_metrics: Some(vec![ImpactMetric::Counter {
                name: "test_counter".into(),
                help: "Test counter metric".into(),
                samples: vec![NumericMetricSample {
                    value: 1.0,
                    labels: Some(BTreeMap::from([
                        ("label1".into(), "value1".into()),
                        ("label2".into(), "value2".into()),
                    ])),
                }],
            }]),
            metadata: MetricsMetadata {
                platform_name: Some("test".into()),
                platform_version: Some("1.0".into()),
                sdk_version: Some("1.0".into()),
                sdk_type: Some(Backend),
                yggdrasil_version: None,
                sdk_flavor: None,
                sdk_flavor_version: None,
            },
        };
        let r = server
            .post("/metrics")
            .add_header("Authorization", authorization)
            .json(&serde_json::to_value(client_metric).expect("Invalid json"))
            .await;
        assert_eq!(r.status_code(), StatusCode::ACCEPTED);
    }

    async fn make_metrics_post_request_without_bucket(server: TestServer, authorization: &str) {
        let payload = serde_json::json!({
            "appName": "some-app",
            "instanceId": "some-instance",
            "connectionId": "some-connection",
            "environment": "development",
            "metadata": {
                "platformName": "test",
                "platformVersion": "1.0",
                "sdkVersion": "1.0",
                "sdkType": "backend"
            }
        });

        let r = server
            .post("/metrics")
            .add_header("Authorization", authorization)
            .json(&payload)
            .await;
        assert_eq!(r.status_code(), StatusCode::ACCEPTED);
    }

    async fn make_bulk_metrics_post_request(server: TestServer, authorization: &str) {
        let r = server
            .post("/metrics/bulk")
            .add_header("Authorization", authorization)
            .json(
                &serde_json::to_value(BatchMetricsRequestBody {
                    applications: vec![ClientApplication {
                        app_name: "test_app".to_string(),
                        connect_via: None,
                        environment: None,
                        projects: Some(vec![]),
                        instance_id: None,
                        connection_id: None,
                        interval: 10,
                        started: Default::default(),
                        strategies: vec![],
                        metadata: MetricsMetadata {
                            platform_name: None,
                            platform_version: None,
                            sdk_version: None,
                            sdk_type: None,
                            yggdrasil_version: None,
                            sdk_flavor: None,
                            sdk_flavor_version: None,
                        },
                    }],
                    metrics: vec![ClientMetricsEnv {
                        feature_name: "".to_string(),
                        app_name: "".to_string(),
                        environment: "".to_string(),
                        timestamp: Default::default(),
                        yes: 0,
                        no: 0,
                        variants: Default::default(),
                        metadata: MetricsMetadata {
                            platform_name: None,
                            platform_version: None,
                            sdk_version: None,
                            sdk_type: None,
                            yggdrasil_version: None,
                            sdk_flavor: None,
                            sdk_flavor_version: None,
                        },
                    }],
                    impact_metrics: Some(vec![ImpactMetric::Counter {
                        name: "bulk_test_counter".into(),
                        help: "Bulk test counter metric".into(),
                        samples: vec![NumericMetricSample {
                            value: 5.0,
                            labels: Some(BTreeMap::from([
                                ("bulk_label1".into(), "bulk_value1".into()),
                                ("bulk_label2".into(), "bulk_value2".into()),
                            ])),
                        }],
                    }]),
                    seen_tokens: None,
                })
                .expect("Failed to convert to Json"),
            )
            .await;
        assert_eq!(r.status_code(), StatusCode::ACCEPTED);
    }

    fn downstream_report(
        identifier: &Ulid,
        connected_edges: Vec<EdgeInstanceData>,
    ) -> EdgeInstanceData {
        let mut report = EdgeInstanceData::new("downstream", identifier, None);
        report.connected_edges = connected_edges;
        report
    }

    async fn post_instance_data(server: &TestServer, report: &EdgeInstanceData) -> StatusCode {
        server
            .post("/metrics/edge")
            .add_header("Authorization", "*:development.abc123def")
            .json(&serde_json::to_value(report).expect("Invalid json"))
            .await
            .status_code()
    }

    #[tokio::test]
    pub async fn repeat_reports_from_one_instance_fold_into_a_single_entry() {
        let buffer = Arc::new(tokio::sync::RwLock::new(vec![]));
        let server = build_server(Arc::new(MetricsCache::default()), buffer.clone());
        let instance = Ulid::generate();
        let nested = Ulid::generate();

        for _ in 0..3 {
            let report = downstream_report(&instance, vec![downstream_report(&nested, vec![])]);
            assert_eq!(
                post_instance_data(&server, &report).await,
                StatusCode::ACCEPTED
            );
        }

        let held = buffer.read().await;
        assert_eq!(held.len(), 1, "three reports, one instance, one entry");
        assert_eq!(
            held[0].connected_edges.len(),
            1,
            "the fold reaches nested reports too"
        );
    }

    #[tokio::test]
    pub async fn a_full_buffer_turns_away_reports_that_would_grow_it() {
        let full: Vec<EdgeInstanceData> = (0..MAX_DISTINCT_INSTANCES)
            .map(|_| downstream_report(&Ulid::generate(), vec![]))
            .collect();
        let already_held = full[0].identifier.clone();
        let buffer = Arc::new(tokio::sync::RwLock::new(full));
        let server = build_server(Arc::new(MetricsCache::default()), buffer.clone());

        let unseen = downstream_report(&Ulid::generate(), vec![]);
        assert_eq!(
            post_instance_data(&server, &unseen).await,
            StatusCode::SERVICE_UNAVAILABLE,
            "a status that leaves the report with the Edge that produced it"
        );

        let mut smuggling = downstream_report(
            &Ulid::generate(),
            vec![downstream_report(&Ulid::generate(), vec![])],
        );
        smuggling.identifier = already_held.clone();
        assert_eq!(
            post_instance_data(&server, &smuggling).await,
            StatusCode::SERVICE_UNAVAILABLE,
            "an instance we hold cannot bring new ones in underneath it"
        );

        let mut repeat = downstream_report(&Ulid::generate(), vec![]);
        repeat.identifier = already_held;
        assert_eq!(
            post_instance_data(&server, &repeat).await,
            StatusCode::ACCEPTED,
            "a full buffer never costs us a window from an instance we hold"
        );
        assert_eq!(
            report_counts(buffer.read().await.iter()),
            (MAX_DISTINCT_INSTANCES, MAX_DISTINCT_INSTANCES)
        );
    }

    #[tokio::test]
    pub async fn an_empty_buffer_takes_a_report_from_a_relay_that_is_full_itself() {
        let buffer = Arc::new(tokio::sync::RwLock::new(vec![]));
        let server = build_server(Arc::new(MetricsCache::default()), buffer.clone());
        let full_relay = downstream_report(
            &Ulid::generate(),
            (0..MAX_DISTINCT_INSTANCES)
                .map(|_| downstream_report(&Ulid::generate(), vec![]))
                .collect(),
        );

        let status = post_instance_data(&server, &full_relay).await;

        assert_eq!(
            status,
            StatusCode::ACCEPTED,
            "turning it away here would hold it at the relay forever, with nothing to make room"
        );
        assert_eq!(buffer.read().await.len(), 1);
    }
}
