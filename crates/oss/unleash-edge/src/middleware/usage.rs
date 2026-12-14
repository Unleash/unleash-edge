use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::{HeaderMap, StatusCode};
use unleash_edge_types::headers::UNLEASH_INTERVAL;

const DEFAULT_FEATURES_INTERVAL_MS: u64 = 15_000;
const FEATURES_BUCKET_SIZE_MS: u64 = 5_000;
const DEFAULT_METRICS_INTERVAL_MS: u64 = 60_000;
const METRICS_BUCKET_SIZE_MS: u64 = 60_000;
const LONGEST_BUCKET_START_MS: u64 = 3_600_000;

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct IntervalBucket(u64);

impl IntervalBucket {
    fn for_features(interval_ms: Option<u64>) -> Self {
        match interval_ms {
            None | Some(0..=DEFAULT_FEATURES_INTERVAL_MS) => IntervalBucket(0),
            Some(interval) if interval > LONGEST_BUCKET_START_MS => {
                IntervalBucket(LONGEST_BUCKET_START_MS)
            }
            Some(interval) => IntervalBucket(
                DEFAULT_FEATURES_INTERVAL_MS
                    + (interval - DEFAULT_FEATURES_INTERVAL_MS) / FEATURES_BUCKET_SIZE_MS
                        * FEATURES_BUCKET_SIZE_MS,
            ),
        }
    }

    fn for_metrics(interval_ms: Option<u64>) -> Self {
        match interval_ms {
            None | Some(0..=DEFAULT_METRICS_INTERVAL_MS) => IntervalBucket(0),
            Some(interval) if interval > LONGEST_BUCKET_START_MS => {
                IntervalBucket(LONGEST_BUCKET_START_MS)
            }
            Some(interval) => {
                IntervalBucket(interval / METRICS_BUCKET_SIZE_MS * METRICS_BUCKET_SIZE_MS)
            }
        }
    }

    #[cfg_attr(not(test), expect(dead_code))]
    fn start_ms(&self) -> u64 {
        self.0
    }
}

#[derive(Debug, PartialEq)]
pub enum RequestBilling {
    Billable(BillableRequest),
    NonBillable,
}

#[derive(Debug, PartialEq)]
pub enum BillableRequest {
    Features(IntervalBucket),
    Metrics(IntervalBucket),
    Frontend,
    StreamingConnection,
}

impl RequestBilling {
    pub fn classify(path: &str, interval_ms: Option<u64>, status: StatusCode) -> Self {
        match BillableRequest::for_path(path, interval_ms) {
            Some(request) if request.bills_with(status) => RequestBilling::Billable(request),
            _ => RequestBilling::NonBillable,
        }
    }
}

impl BillableRequest {
    fn for_path(path: &str, interval_ms: Option<u64>) -> Option<Self> {
        let path = path
            .strip_prefix("/api")
            .filter(|rest| rest.starts_with('/'))
            .unwrap_or(path);
        let mut segments = path.split('/').skip(1);

        match (segments.next(), segments.next(), segments.next()) {
            (Some("client"), Some("features"), _) | (Some("client"), Some("delta"), None) => Some(
                BillableRequest::Features(IntervalBucket::for_features(interval_ms)),
            ),
            (Some("client"), Some("metrics"), None) => Some(BillableRequest::Metrics(
                IntervalBucket::for_metrics(interval_ms),
            )),
            (Some("client"), Some("streaming"), None) => Some(BillableRequest::StreamingConnection),
            (Some("frontend" | "proxy"), _, _) => Some(BillableRequest::Frontend),
            _ => None,
        }
    }

    fn bills_with(&self, status: StatusCode) -> bool {
        match self {
            BillableRequest::Features(_) | BillableRequest::Frontend => {
                status.is_success() || status == StatusCode::NOT_MODIFIED
            }
            BillableRequest::Metrics(_) | BillableRequest::StreamingConnection => {
                status.is_success()
            }
        }
    }
}

fn polling_interval_from_headers(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(UNLEASH_INTERVAL)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
}

pub async fn count_billable_requests(req: Request, next: Next) -> Response {
    let uri = req.uri().clone();
    let interval_ms = polling_interval_from_headers(req.headers());

    let response = next.run(req).await;

    let _billing = RequestBilling::classify(uri.path(), interval_ms, response.status());
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::Router;
    use axum::http::StatusCode;
    use axum::middleware::from_fn;
    use axum::routing::get;
    use axum_test::TestServer;
    use http::HeaderValue;
    use test_case::test_case;
    use unleash_edge_types::metrics::instance_data::EdgeInstanceData;

    #[test_case(None, None ; "missing")]
    #[test_case(Some("15000"), Some(15_000) ; "a number")]
    #[test_case(Some("0"), Some(0) ; "zero")]
    #[test_case(Some("abc"), None ; "not a number")]
    #[test_case(Some("-1"), None ; "negative")]
    #[test_case(Some("18446744073709551616"), None ; "too large for u64")]
    #[test_case(Some(" 15000 "), None ; "surrounding spaces")]
    #[test_case(Some("15000.5"), None ; "not a whole number")]
    fn reads_the_polling_interval(header: Option<&'static str>, expected: Option<u64>) {
        let mut headers = HeaderMap::new();
        if let Some(value) = header {
            headers.insert(UNLEASH_INTERVAL, HeaderValue::from_static(value));
        }

        assert_eq!(polling_interval_from_headers(&headers), expected);
    }

    #[test_case(None, 0)]
    #[test_case(Some(0), 0)]
    #[test_case(Some(14_999), 0)]
    #[test_case(Some(15_000), 0)]
    #[test_case(Some(15_001), 15_000)]
    #[test_case(Some(19_999), 15_000)]
    #[test_case(Some(20_000), 20_000)]
    #[test_case(Some(3_600_000), 3_600_000)]
    #[test_case(Some(3_600_001), 3_600_000)]
    #[test_case(Some(7_200_000), 3_600_000)]
    fn features_bucket_starts(interval_ms: Option<u64>, expected_start_ms: u64) {
        assert_eq!(
            IntervalBucket::for_features(interval_ms).start_ms(),
            expected_start_ms
        );
    }

    #[test_case(None, 0)]
    #[test_case(Some(0), 0)]
    #[test_case(Some(59_999), 0)]
    #[test_case(Some(60_000), 0)]
    #[test_case(Some(60_001), 60_000)]
    #[test_case(Some(119_999), 60_000)]
    #[test_case(Some(120_000), 120_000)]
    #[test_case(Some(3_600_000), 3_600_000)]
    #[test_case(Some(3_600_001), 3_600_000)]
    #[test_case(Some(7_200_000), 3_600_000)]
    fn metrics_bucket_starts(interval_ms: Option<u64>, expected_start_ms: u64) {
        assert_eq!(
            IntervalBucket::for_metrics(interval_ms).start_ms(),
            expected_start_ms
        );
    }

    #[test]
    fn bucket_starts_match_the_existing_consumption_buckets() {
        let intervals = std::iter::once(None).chain((0..=7_300_000).step_by(997).map(Some));

        for interval_ms in intervals {
            assert_eq!(
                IntervalBucket::for_features(interval_ms).start_ms(),
                EdgeInstanceData::get_interval_bucket("/api/client/features", interval_ms).start,
                "features bucket for {interval_ms:?}"
            );
            assert_eq!(
                IntervalBucket::for_metrics(interval_ms).start_ms(),
                EdgeInstanceData::get_interval_bucket("/api/client/metrics", interval_ms).start,
                "metrics bucket for {interval_ms:?}"
            );
        }
    }

    #[test_case("/api/client/features", StatusCode::OK)]
    #[test_case("/client/features", StatusCode::OK)]
    #[test_case("/api/client/features", StatusCode::NOT_MODIFIED)]
    #[test_case("/client/features", StatusCode::NOT_MODIFIED)]
    #[test_case("/api/client/features/my-feature", StatusCode::OK)]
    #[test_case("/client/features/my-feature", StatusCode::OK)]
    #[test_case("/api/client/delta", StatusCode::OK)]
    #[test_case("/client/delta", StatusCode::OK)]
    #[test_case("/api/client/delta", StatusCode::NOT_MODIFIED)]
    #[test_case("/client/delta", StatusCode::NOT_MODIFIED)]
    fn features_requests_are_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, None, status),
            RequestBilling::Billable(BillableRequest::Features(IntervalBucket::for_features(
                None
            )))
        );
    }

    #[test_case("/api/client/metrics", StatusCode::OK)]
    #[test_case("/client/metrics", StatusCode::OK)]
    #[test_case("/api/client/metrics", StatusCode::ACCEPTED)]
    #[test_case("/client/metrics", StatusCode::ACCEPTED)]
    fn metrics_requests_are_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, None, status),
            RequestBilling::Billable(BillableRequest::Metrics(IntervalBucket::for_metrics(None)))
        );
    }

    #[test_case("/api/frontend", StatusCode::OK)]
    #[test_case("/frontend", StatusCode::OK)]
    #[test_case("/api/frontend/all", StatusCode::NOT_MODIFIED)]
    #[test_case("/frontend/all", StatusCode::NOT_MODIFIED)]
    #[test_case("/api/frontend/features/my-feature", StatusCode::OK)]
    #[test_case("/frontend/features/my-feature", StatusCode::OK)]
    #[test_case("/api/frontend/client/metrics", StatusCode::OK)]
    #[test_case("/frontend/client/metrics", StatusCode::OK)]
    #[test_case("/api/frontend/client/register", StatusCode::OK)]
    #[test_case("/frontend/client/register", StatusCode::OK)]
    #[test_case("/api/proxy", StatusCode::OK)]
    #[test_case("/proxy", StatusCode::OK)]
    #[test_case("/api/proxy/all/client/metrics", StatusCode::NOT_MODIFIED)]
    #[test_case("/proxy/all/client/metrics", StatusCode::NOT_MODIFIED)]
    fn frontend_requests_are_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, None, status),
            RequestBilling::Billable(BillableRequest::Frontend)
        );
    }

    #[test_case("/api/client/streaming", StatusCode::OK)]
    #[test_case("/client/streaming", StatusCode::OK)]
    fn streaming_connections_are_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, None, status),
            RequestBilling::Billable(BillableRequest::StreamingConnection)
        );
    }

    #[test_case("/api/client/features", Some(70_000), 70_000)]
    #[test_case("/client/features", Some(70_000), 70_000)]
    #[test_case("/api/client/delta", Some(3_600_001), 3_600_000)]
    #[test_case("/client/delta", Some(3_600_001), 3_600_000)]
    fn features_requests_carry_a_features_bucket(
        path: &str,
        interval_ms: Option<u64>,
        expected_start_ms: u64,
    ) {
        let RequestBilling::Billable(BillableRequest::Features(bucket)) =
            RequestBilling::classify(path, interval_ms, StatusCode::OK)
        else {
            panic!("expected a billable features request for {path}");
        };
        assert_eq!(bucket.start_ms(), expected_start_ms);
    }

    #[test_case("/api/client/metrics", Some(70_000), 60_000)]
    #[test_case("/client/metrics", Some(70_000), 60_000)]
    #[test_case("/api/client/metrics", Some(3_600_001), 3_600_000)]
    #[test_case("/client/metrics", Some(3_600_001), 3_600_000)]
    fn metrics_requests_carry_a_metrics_bucket(
        path: &str,
        interval_ms: Option<u64>,
        expected_start_ms: u64,
    ) {
        let RequestBilling::Billable(BillableRequest::Metrics(bucket)) =
            RequestBilling::classify(path, interval_ms, StatusCode::OK)
        else {
            panic!("expected a billable metrics request for {path}");
        };
        assert_eq!(bucket.start_ms(), expected_start_ms);
    }

    #[test_case("/api/client/metrics/bulk", StatusCode::ACCEPTED)]
    #[test_case("/client/metrics/bulk", StatusCode::ACCEPTED)]
    #[test_case("/api/client/metrics/edge", StatusCode::ACCEPTED)]
    #[test_case("/client/metrics/edge", StatusCode::ACCEPTED)]
    #[test_case("/api/client/usage", StatusCode::OK)]
    #[test_case("/client/usage", StatusCode::OK)]
    #[test_case("/api/client/register", StatusCode::OK)]
    #[test_case("/client/register", StatusCode::OK)]
    #[test_case("/api/unknown/path", StatusCode::OK)]
    #[test_case("/unknown/path", StatusCode::OK)]
    #[test_case("/api/frontendish", StatusCode::OK)]
    #[test_case("/frontendish", StatusCode::OK)]
    #[test_case("/api/client/featuresish", StatusCode::OK)]
    #[test_case("/client/featuresish", StatusCode::OK)]
    fn requests_to_unmetered_paths_are_not_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, None, status),
            RequestBilling::NonBillable
        );
    }

    #[test_case("/api/client/features", StatusCode::UNAUTHORIZED)]
    #[test_case("/client/features", StatusCode::UNAUTHORIZED)]
    #[test_case("/api/client/features/unknown", StatusCode::NOT_FOUND)]
    #[test_case("/client/features/unknown", StatusCode::NOT_FOUND)]
    #[test_case("/api/client/delta", StatusCode::INTERNAL_SERVER_ERROR)]
    #[test_case("/client/delta", StatusCode::INTERNAL_SERVER_ERROR)]
    #[test_case("/api/client/metrics", StatusCode::NOT_MODIFIED)]
    #[test_case("/client/metrics", StatusCode::NOT_MODIFIED)]
    #[test_case("/api/client/metrics", StatusCode::BAD_REQUEST)]
    #[test_case("/client/metrics", StatusCode::BAD_REQUEST)]
    #[test_case("/api/frontend", StatusCode::FORBIDDEN)]
    #[test_case("/frontend", StatusCode::FORBIDDEN)]
    #[test_case("/api/proxy/all", StatusCode::SERVICE_UNAVAILABLE)]
    #[test_case("/proxy/all", StatusCode::SERVICE_UNAVAILABLE)]
    #[test_case("/api/client/streaming", StatusCode::NOT_MODIFIED)]
    #[test_case("/client/streaming", StatusCode::NOT_MODIFIED)]
    #[test_case("/api/client/streaming", StatusCode::FORBIDDEN)]
    #[test_case("/client/streaming", StatusCode::FORBIDDEN)]
    fn requests_with_a_failing_status_are_not_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, None, status),
            RequestBilling::NonBillable
        );
    }

    #[tokio::test]
    async fn passes_the_response_through_unchanged() {
        let router = Router::new()
            .route(
                "/api/client/features",
                get(|| async { (StatusCode::ACCEPTED, "handler body") }),
            )
            .layer(from_fn(count_billable_requests));

        let server = TestServer::builder().http_transport().build(router);

        let response = server.get("/api/client/features").await;

        assert_eq!(response.status_code(), StatusCode::ACCEPTED);
        assert_eq!(response.text(), "handler body");
    }
}
