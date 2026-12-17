use arc_swap::ArcSwap;
use axum::Extension;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use dashmap::DashMap;
use http::{HeaderMap, StatusCode};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};
use tracing::error;
use unleash_edge_cli::EdgeMode;
use unleash_edge_types::headers::UNLEASH_INTERVAL;
use unleash_edge_types::tokens::{EdgeToken, redacted_token};
use unleash_edge_types::{BackgroundTask, TokenValidationStatus};

const DEFAULT_FEATURES_INTERVAL_MS: u64 = 15_000;
const FEATURES_BUCKET_SIZE_MS: u64 = 5_000;
const DEFAULT_METRICS_INTERVAL_MS: u64 = 60_000;
const METRICS_BUCKET_SIZE_MS: u64 = 60_000;
const LONGEST_BUCKET_START_MS: u64 = 3_600_000;
const WINDOW_LENGTH: Duration = Duration::from_secs(60);
const WRITER_POLL_INTERVAL: Duration = Duration::from_millis(1);

pub(crate) async fn count_billable_requests(
    State(current_window): State<CurrentWindow>,
    token: Option<Extension<EdgeToken>>,
    req: Request,
    next: Next,
) -> Response {
    let uri = req.uri().clone();
    let interval_ms = polling_interval_from_headers(req.headers());

    let response = next.run(req).await;

    let RequestBilling::Billable(request) =
        RequestBilling::classify(uri.path(), interval_ms, response.status())
    else {
        return response;
    };
    if let Some(key) = billed_token_key(token, uri.path()) {
        current_window.count(&key, request);
    }
    response
}

fn polling_interval_from_headers(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(UNLEASH_INTERVAL)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
}

#[derive(Debug, PartialEq)]
enum RequestBilling {
    Billable(BillableRequest),
    NonBillable,
}

impl RequestBilling {
    fn classify(path: &str, interval_ms: Option<u64>, status: StatusCode) -> Self {
        match BillableRequest::for_path(path, interval_ms) {
            Some(request) if request.bills_with(status) => RequestBilling::Billable(request),
            _ => RequestBilling::NonBillable,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
enum BillableRequest {
    Features(IntervalBucket),
    Metrics(IntervalBucket),
    Frontend,
    StreamingConnection,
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

#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
struct IntervalBucket(u64);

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

fn billed_token_key(token: Option<Extension<EdgeToken>>, path: &str) -> Option<TokenKey> {
    match token {
        None => {
            error!(
                "count_billable_requests found no EdgeToken on a billable request to {path}, \
                 so it was not counted. validate_token must run outside \
                 count_billable_requests: check the layer order in lib.rs"
            );
            None
        }
        Some(Extension(token)) if token.status == TokenValidationStatus::Trusted => None,
        Some(Extension(token)) => TokenKey::parse(&token.token),
    }
}

#[derive(PartialEq, Eq, Hash, Clone)]
enum TokenKey {
    V1(String),
    V2(String),
}

impl TokenKey {
    const V1_SECRET_MIN_LENGTH: usize = 13;
    const V2_SELECTOR_LENGTH: usize = 22;
    const V2_SECRET_LENGTH: usize = 43;

    fn parse(token: &str) -> Option<Self> {
        let (projects, rest) = token.split_once(':')?;
        let (environment, secret) = rest.split_once('.')?;
        if projects.is_empty() || environment.is_empty() || environment.contains(':') {
            return None;
        }

        match secret.strip_prefix("v2_") {
            Some(selector_and_secret) => Self::parse_v2(selector_and_secret),
            None => (secret.len() >= Self::V1_SECRET_MIN_LENGTH && is_base64url(secret))
                .then(|| TokenKey::V1(token.to_owned())),
        }
    }

    fn parse_v2(selector_and_secret: &str) -> Option<Self> {
        let (selector, rest) = selector_and_secret.split_at_checked(Self::V2_SELECTOR_LENGTH)?;
        let secret = rest.strip_prefix('_')?;

        (is_base64url(selector) && secret.len() == Self::V2_SECRET_LENGTH && is_base64url(secret))
            .then(|| TokenKey::V2(selector.to_owned()))
    }
}

impl fmt::Display for TokenKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKey::V1(token) => write!(
                f,
                "v1:{}",
                redacted_token(token).unwrap_or_else(|| "[redacted]".into())
            ),
            TokenKey::V2(selector) => write!(f, "v2:{selector}"),
        }
    }
}

impl fmt::Debug for TokenKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

fn is_base64url(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[derive(Clone, Default)]
pub(crate) struct CurrentWindow(Arc<ArcSwap<OpenWindow>>);

impl CurrentWindow {
    fn count(&self, token: &TokenKey, request: BillableRequest) {
        self.0.load_full().count(token, request);
    }

    async fn swap(&self) -> OpenWindow {
        let mut old_window = self.0.swap(Arc::new(OpenWindow::default()));
        loop {
            match Arc::try_unwrap(old_window) {
                Ok(window) => return window,
                Err(still_held) => {
                    old_window = still_held;
                    sleep(WRITER_POLL_INTERVAL).await;
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct OpenWindow {
    counts: DashMap<TokenKey, RequestCounts>,
}

type RequestCounts = DashMap<BillableRequest, AtomicU64>;

impl OpenWindow {
    fn count(&self, token: &TokenKey, request: BillableRequest) {
        match self.counts.get(token) {
            Some(requests) => count_request(&requests, request),
            None => count_request(
                &self.counts.entry(token.clone()).or_default().downgrade(),
                request,
            ),
        }
    }
}

fn count_request(requests: &RequestCounts, request: BillableRequest) {
    match requests.get(&request) {
        Some(counter) => counter.fetch_add(1, Ordering::Relaxed),
        None => requests
            .entry(request)
            .or_default()
            .fetch_add(1, Ordering::Relaxed),
    };
}

pub(crate) fn usage_reports_enabled(mode: &EdgeMode) -> bool {
    matches!(mode, EdgeMode::Edge(edge_args) if edge_args.usage_reports)
}

pub(crate) fn create_usage_sealer_task(current_window: CurrentWindow) -> BackgroundTask {
    Box::pin(async move {
        let mut ticks = interval_at(Instant::now() + WINDOW_LENGTH, WINDOW_LENGTH);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            current_window.swap().await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::Router;
    use axum::http::StatusCode;
    use axum::middleware::{from_fn, from_fn_with_state};
    use axum::routing::get;
    use axum_test::TestServer;
    use clap::Parser;
    use http::HeaderValue;
    use test_case::test_case;
    use tokio::time::timeout;
    use tracing_test::traced_test;
    use unleash_edge_cli::CliArgs;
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

    const V2_SECRET: &str = "abcdefghijklmnopqrstuvwxyz0123456789-_ABCDE";

    #[test_case("*:development.5c806b5320c88cf27e81f3e9b97dab298a77d5879316e3c2d806206b" ; "all projects")]
    #[test_case("default:production.abcdefghijklm" ; "shortest secret")]
    #[test_case("[]:development.abc-def_ghi-jkl" ; "no projects and dashes")]
    fn parses_v1_tokens_as_the_whole_token(token: &str) {
        assert_eq!(TokenKey::parse(token), Some(TokenKey::V1(token.into())));
    }

    #[test_case("Q2hhbmdlTWVQbGVhc2VYWQ" ; "plain selector")]
    #[test_case("selector_abcdefghijklm" ; "selector with an underscore")]
    #[test_case("-_-_-_-_-_-_-_-_-_-_-_" ; "selector of only separators")]
    fn parses_v2_tokens_as_their_selector(selector: &str) {
        let token = format!("*:development.v2_{selector}_{V2_SECRET}");

        assert_eq!(TokenKey::parse(&token), Some(TokenKey::V2(selector.into())));
    }

    #[test_case("*:development.v2_short_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDE" ; "short selector")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_tooshort" ; "short secret")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDEF" ; "long secret")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ" ; "no secret")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYW!_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDE" ; "selector not base64url")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_abcdefghijklmnopqrstuvwxyz0123456789-_ABCD!" ; "secret not base64url")]
    fn rejects_malformed_v2_tokens(token: &str) {
        assert_eq!(TokenKey::parse(token), None);
    }

    #[test]
    fn v2_keys_never_show_the_secret() {
        let token = format!("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_{V2_SECRET}");

        let key = TokenKey::parse(&token).expect("a valid v2 token");

        for shown in [format!("{key}"), format!("{key:?}")] {
            assert_eq!(shown, "v2:Q2hhbmdlTWVQbGVhc2VYWQ");
        }
    }

    #[test]
    fn v1_keys_never_show_the_secret() {
        let secret = "abcdefghijklmnopqrstuvwxyz";
        let token = format!("*:development.{secret}");

        let key = TokenKey::parse(&token).expect("a valid v1 token");

        for shown in [format!("{key}"), format!("{key:?}")] {
            assert!(!shown.contains(secret));
            assert_eq!(shown, "v1:*:development.abcdef****uvwxyz");
        }
    }

    #[test_case("" ; "empty")]
    #[test_case("development.abcdefghijklm" ; "no colon")]
    #[test_case("*:development-abcdefghijklm" ; "no dot")]
    #[test_case(":development.abcdefghijklm" ; "empty projects")]
    #[test_case("*:.abcdefghijklm" ; "empty environment")]
    #[test_case("*:dev:elopment.abcdefghijklm" ; "colon in the environment")]
    #[test_case("*:development.abcdefghijkl" ; "secret of 12 characters")]
    #[test_case("*:development." ; "empty secret")]
    #[test_case("*:development.abcdefghijkl!" ; "secret not base64url")]
    #[test_case("*:development.abcdef.ghijklm" ; "dot in the secret")]
    fn rejects_tokens_of_other_shapes(token: &str) {
        assert_eq!(TokenKey::parse(token), None);
    }

    fn counted(window: &OpenWindow, token: &TokenKey, request: BillableRequest) -> u64 {
        window
            .counts
            .get(token)
            .and_then(|requests| {
                requests
                    .get(&request)
                    .map(|count| count.load(Ordering::Relaxed))
            })
            .unwrap_or(0)
    }

    #[test]
    fn counts_the_same_token_and_request_together() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());

        for _ in 0..3 {
            window.count(&token, BillableRequest::Frontend);
        }

        assert_eq!(counted(&window, &token, BillableRequest::Frontend), 3);
    }

    #[test]
    fn counts_from_many_threads_without_losing_any() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());
        let request = BillableRequest::Features(IntervalBucket::for_features(None));

        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..10_000 {
                        window.count(&token, request);
                    }
                });
            }
        });

        assert_eq!(counted(&window, &token, request), 80_000);
    }

    #[test]
    fn counts_a_known_key_while_another_reader_holds_it() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());
        let request = BillableRequest::Frontend;
        window.count(&token, request);

        let reader = window.counts.get(&token);
        let (done, finished) = std::sync::mpsc::channel();

        std::thread::scope(|scope| {
            scope.spawn(|| {
                window.count(&token, request);
                done.send(()).expect("the test is still waiting");
            });

            let counted_in_time = finished.recv_timeout(std::time::Duration::from_secs(1));
            drop(reader);
            assert!(counted_in_time.is_ok(), "counting waited for a write lock");
        });

        assert_eq!(counted(&window, &token, request), 2);
    }

    #[test]
    fn counts_features_buckets_apart() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());
        let default_bucket = BillableRequest::Features(IntervalBucket::for_features(None));
        let slower_bucket = BillableRequest::Features(IntervalBucket::for_features(Some(20_000)));

        window.count(&token, default_bucket);
        window.count(&token, slower_bucket);

        assert_eq!(counted(&window, &token, default_bucket), 1);
        assert_eq!(counted(&window, &token, slower_bucket), 1);
    }

    #[test]
    fn counts_metrics_buckets_apart() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());
        let default_bucket = BillableRequest::Metrics(IntervalBucket::for_metrics(None));
        let slower_bucket = BillableRequest::Metrics(IntervalBucket::for_metrics(Some(120_000)));

        window.count(&token, default_bucket);
        window.count(&token, slower_bucket);

        assert_eq!(counted(&window, &token, default_bucket), 1);
        assert_eq!(counted(&window, &token, slower_bucket), 1);
    }

    #[test]
    fn counts_intervals_in_the_same_bucket_together() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());

        window.count(
            &token,
            BillableRequest::Features(IntervalBucket::for_features(Some(20_000))),
        );
        window.count(
            &token,
            BillableRequest::Features(IntervalBucket::for_features(Some(24_999))),
        );

        assert_eq!(
            counted(
                &window,
                &token,
                BillableRequest::Features(IntervalBucket::for_features(Some(20_000)))
            ),
            2
        );
    }

    #[tokio::test]
    async fn swap_puts_a_new_window_in_place_of_the_old_one() {
        let current_window = CurrentWindow::default();
        let window_before = current_window.0.load_full();
        let window_before_ptr = Arc::as_ptr(&window_before);
        drop(window_before);

        current_window.swap().await;

        assert!(!std::ptr::eq(
            Arc::as_ptr(&current_window.0.load_full()),
            window_before_ptr
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn swap_waits_until_no_request_holds_the_old_window() {
        let current_window = CurrentWindow::default();
        let held_window = current_window.0.load_full();
        let swap = current_window.swap();
        tokio::pin!(swap);

        assert!(
            timeout(Duration::from_secs(1), &mut swap).await.is_err(),
            "swap returned while a request still held the old window"
        );
        assert!(!Arc::ptr_eq(&current_window.0.load_full(), &held_window));

        drop(held_window);

        assert!(
            timeout(Duration::from_secs(1), &mut swap).await.is_ok(),
            "swap kept waiting after the old window was released"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn sealer_swaps_the_window_once_every_window_length() {
        let current_window = CurrentWindow::default();
        let sealer = tokio::spawn(create_usage_sealer_task(current_window.clone()));
        let start = Instant::now();
        let one_second = Duration::from_secs(1);
        let first_window = Arc::as_ptr(&current_window.0.load_full());

        tokio::time::sleep_until(start + WINDOW_LENGTH - one_second).await;
        assert!(std::ptr::eq(
            Arc::as_ptr(&current_window.0.load_full()),
            first_window
        ));

        tokio::time::sleep_until(start + WINDOW_LENGTH + one_second).await;
        let second_window = Arc::as_ptr(&current_window.0.load_full());
        assert!(!std::ptr::eq(second_window, first_window));

        tokio::time::sleep_until(start + WINDOW_LENGTH * 2 + one_second).await;
        assert!(!std::ptr::eq(
            Arc::as_ptr(&current_window.0.load_full()),
            second_window
        ));

        sealer.abort();
    }

    #[tokio::test]
    async fn passes_responses_through_while_holding_the_given_window() {
        let current_window = CurrentWindow::default();
        let holders_before = Arc::strong_count(&current_window.0);

        let router = Router::new()
            .route(
                "/api/client/features",
                get(|| async { (StatusCode::ACCEPTED, "handler body") }),
            )
            .layer(from_fn_with_state(
                current_window.clone(),
                count_billable_requests,
            ));
        let server = TestServer::builder().http_transport().build(router);

        assert!(Arc::strong_count(&current_window.0) > holders_before);

        let response = server.get("/api/client/features").await;

        assert_eq!(response.status_code(), StatusCode::ACCEPTED);
        assert_eq!(response.text(), "handler body");
    }

    const SELECTOR: &str = "Q2hhbmdlTWVQbGVhc2VYWQ";
    const OTHER_SELECTOR: &str = "selector_abcdefghijklm";

    fn validated_token(selector: &str) -> EdgeToken {
        EdgeToken {
            token: format!("*:development.v2_{selector}_{V2_SECRET}"),
            status: TokenValidationStatus::Validated,
            ..EdgeToken::default()
        }
    }

    fn server_answering(
        current_window: &CurrentWindow,
        token: Option<EdgeToken>,
        status: StatusCode,
    ) -> TestServer {
        let router = Router::new()
            .fallback(move || async move { (status, "handler body") })
            .layer(from_fn_with_state(
                current_window.clone(),
                count_billable_requests,
            ))
            .layer(from_fn(move |mut req: Request, next: Next| {
                let token = token.clone();
                async move {
                    if let Some(token) = token {
                        req.extensions_mut().insert(token);
                    }
                    next.run(req).await
                }
            }));
        TestServer::new(router)
    }

    fn counted_now(
        current_window: &CurrentWindow,
        selector: &str,
        request: BillableRequest,
    ) -> u64 {
        counted(
            &current_window.0.load(),
            &TokenKey::V2(selector.into()),
            request,
        )
    }

    fn total_counted_now(current_window: &CurrentWindow) -> u64 {
        current_window
            .0
            .load()
            .counts
            .iter()
            .flat_map(|requests| {
                requests
                    .iter()
                    .map(|count| count.load(Ordering::Relaxed))
                    .collect::<Vec<_>>()
            })
            .sum()
    }

    fn default_features() -> BillableRequest {
        BillableRequest::Features(IntervalBucket::for_features(None))
    }

    #[tokio::test]
    async fn counts_a_billable_request_under_its_token_key() {
        let current_window = CurrentWindow::default();
        let server = server_answering(
            &current_window,
            Some(validated_token(SELECTOR)),
            StatusCode::OK,
        );

        server.get("/api/client/features").await.assert_status_ok();

        assert_eq!(
            counted_now(&current_window, SELECTOR, default_features()),
            1
        );
        assert_eq!(total_counted_now(&current_window), 1);
    }

    #[tokio::test]
    async fn adds_up_repeated_requests_with_the_same_token() {
        let current_window = CurrentWindow::default();
        let server = server_answering(
            &current_window,
            Some(validated_token(SELECTOR)),
            StatusCode::OK,
        );

        server.get("/api/client/features").await;
        server.get("/api/client/features").await;

        assert_eq!(
            counted_now(&current_window, SELECTOR, default_features()),
            2
        );
    }

    #[tokio::test]
    async fn counts_different_tokens_apart() {
        let current_window = CurrentWindow::default();
        let server = server_answering(
            &current_window,
            Some(validated_token(SELECTOR)),
            StatusCode::OK,
        );
        let other_server = server_answering(
            &current_window,
            Some(validated_token(OTHER_SELECTOR)),
            StatusCode::OK,
        );

        server.get("/api/client/features").await;
        other_server.get("/api/client/features").await;

        assert_eq!(
            counted_now(&current_window, SELECTOR, default_features()),
            1
        );
        assert_eq!(
            counted_now(&current_window, OTHER_SELECTOR, default_features()),
            1
        );
    }

    #[test_case("/api/client/features", StatusCode::UNAUTHORIZED ; "failing status")]
    #[test_case("/api/client/register", StatusCode::OK ; "path that is not billable")]
    #[tokio::test]
    async fn counts_nothing_for_requests_that_are_not_billable(path: &str, status: StatusCode) {
        let current_window = CurrentWindow::default();
        let server = server_answering(&current_window, Some(validated_token(SELECTOR)), status);

        server.get(path).await;

        assert_eq!(total_counted_now(&current_window), 0);
    }

    #[tokio::test]
    async fn counts_nothing_for_pretrusted_tokens() {
        let current_window = CurrentWindow::default();
        let pretrusted = EdgeToken {
            status: TokenValidationStatus::Trusted,
            ..validated_token(SELECTOR)
        };
        let server = server_answering(&current_window, Some(pretrusted), StatusCode::OK);

        server.get("/api/client/features").await.assert_status_ok();

        assert_eq!(total_counted_now(&current_window), 0);
    }

    #[tokio::test]
    async fn counts_nothing_for_tokens_without_a_token_key() {
        let current_window = CurrentWindow::default();
        let legacy_proxy_secret = EdgeToken {
            token: "legacy-proxy-secret".into(),
            ..validated_token(SELECTOR)
        };
        let server = server_answering(&current_window, Some(legacy_proxy_secret), StatusCode::OK);

        server.get("/api/frontend").await.assert_status_ok();

        assert_eq!(total_counted_now(&current_window), 0);
    }

    #[tokio::test]
    #[traced_test]
    async fn reports_the_layer_order_when_a_billable_request_has_no_token() {
        let current_window = CurrentWindow::default();
        let server = server_answering(&current_window, None, StatusCode::OK);

        let response = server.get("/api/client/features").await;

        response.assert_status_ok();
        response.assert_text("handler body");
        assert_eq!(total_counted_now(&current_window), 0);
        assert!(logs_contain(
            "found no EdgeToken on a billable request to /api/client/features"
        ));
        assert!(logs_contain(
            "validate_token must run outside count_billable_requests: check the layer order in lib.rs"
        ));
    }

    #[tokio::test]
    #[traced_test]
    async fn stays_quiet_when_a_request_without_a_token_is_not_billable() {
        let current_window = CurrentWindow::default();
        let server = server_answering(&current_window, None, StatusCode::OK);

        server.get("/api/client/register").await.assert_status_ok();

        assert!(!logs_contain("found no EdgeToken"));
    }

    fn mode_from(mode_args: &[&str]) -> Result<EdgeMode, clap::Error> {
        let args = std::iter::once("unleash-edge").chain(mode_args.iter().copied());
        CliArgs::try_parse_from(args).map(|args| args.mode)
    }

    #[test_case(&["offline"], false; "offline mode")]
    #[test_case(&["edge", "-u", "http://localhost:4242"], false; "edge mode without the flag")]
    #[test_case(&["edge", "-u", "http://localhost:4242", "--usage-reports"], true; "edge mode with the flag")]
    fn usage_reports_run_only_in_edge_mode_with_the_flag(mode_args: &[&str], expected: bool) {
        let mode = mode_from(mode_args).unwrap();

        assert_eq!(usage_reports_enabled(&mode), expected);
    }

    #[test]
    fn offline_mode_cannot_turn_usage_reports_on() {
        assert!(mode_from(&["offline", "--usage-reports"]).is_err());
    }
}
