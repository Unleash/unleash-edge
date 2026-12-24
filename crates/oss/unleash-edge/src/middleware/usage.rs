mod report;

use arc_swap::ArcSwap;
use axum::Extension;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use dashmap::DashMap;
use http::{HeaderMap, StatusCode};
use rand::{RngExt, rng};
use report::{QueuedReport, Report, Reporter, UsageReports};
use serde::{Serialize, Serializer};
use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};
use tracing::{error, warn};
use ulid::Ulid;
use unleash_edge_cli::EdgeMode;
use unleash_edge_http_client::instance_data::find_first_valid_token;
use unleash_edge_http_client::{
    UnleashClient, UsageReportResult, UsageReportStatus, UsageReportWarnings, UsageReportsNotStored,
};
use unleash_edge_types::headers::UNLEASH_INTERVAL;
use unleash_edge_types::metrics::instance_data::Hosting;
use unleash_edge_types::tokens::{EdgeToken, redacted_token};
use unleash_edge_types::{BackgroundTask, TokenCache, TokenValidationStatus};

const DEFAULT_FEATURES_INTERVAL_MS: u64 = 15_000;
const FEATURES_BUCKET_SIZE_MS: u64 = 5_000;
const DEFAULT_METRICS_INTERVAL_MS: u64 = 60_000;
const METRICS_BUCKET_SIZE_MS: u64 = 60_000;
const LONGEST_BUCKET_START_MS: u64 = 3_600_000;
const WINDOW_LENGTH: Duration = Duration::from_secs(60);
const MAX_RETRYABLE_ANSWERS: u32 = 10;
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
        Some(Extension(token)) => TokenKey::parse(&token),
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Clone)]
enum TokenKey {
    V1(String),
    V2(String),
    Pretrusted,
}

impl TokenKey {
    const V1_SECRET_MIN_LENGTH: usize = 13;
    const V2_SELECTOR_LENGTH: usize = 22;
    const V2_SECRET_LENGTH: usize = 43;
    const PRETRUSTED_KEY: &str = "v1:trusted";

    fn parse(edge_token: &EdgeToken) -> Option<Self> {
        match edge_token.status {
            TokenValidationStatus::Trusted => Some(TokenKey::Pretrusted),
            TokenValidationStatus::Validated
            | TokenValidationStatus::Unknown
            | TokenValidationStatus::Invalid => Self::parse_unleash_token(&edge_token.token),
        }
    }

    fn parse_unleash_token(token: &str) -> Option<Self> {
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

impl Serialize for TokenKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            TokenKey::V1(token) => serializer.collect_str(&format_args!("v1:{token}")),
            TokenKey::V2(selector) => serializer.collect_str(&format_args!("v2:{selector}")),
            TokenKey::Pretrusted => serializer.collect_str(Self::PRETRUSTED_KEY),
        }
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
            TokenKey::Pretrusted => f.write_str(Self::PRETRUSTED_KEY),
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
pub struct CurrentWindow(Arc<ArcSwap<OpenWindow>>);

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

    fn seal(self, period: Period) -> SealedWindow {
        SealedWindow {
            period,
            counts: self.counts,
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

struct SealedWindow {
    period: Period,
    counts: DashMap<TokenKey, RequestCounts>,
}

struct Period {
    from: SystemTime,
    to: SystemTime,
}

impl Period {
    fn epoch_ms(&self) -> [u64; 2] {
        [epoch_ms(self.from), epoch_ms(self.to)]
    }
}

fn epoch_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since_epoch| {
        u64::try_from(since_epoch.as_millis()).unwrap_or(u64::MAX)
    })
}

pub(crate) fn usage_reports_enabled(mode: &EdgeMode) -> bool {
    matches!(mode, EdgeMode::Edge(edge_args) if edge_args.usage_reports)
}

pub(crate) fn create_usage_tasks(
    current_window: CurrentWindow,
    edge_id: Ulid,
    origin: Hosting,
    unleash_client: Arc<UnleashClient>,
    token_cache: Arc<TokenCache>,
    pending_max_bytes: usize,
) -> [BackgroundTask; 2] {
    let pending_reports = PendingReports::new(pending_max_bytes);
    let (report_queued, report_queued_receiver) = watch::channel(());
    [
        create_swap_and_seal_usage_windows_task(
            current_window,
            Reporter::new(edge_id, origin),
            pending_reports.clone(),
            report_queued,
        ),
        create_send_usage_reports_task(
            pending_reports,
            report_queued_receiver,
            Backoff::new(full_jitter),
            move |report: Arc<QueuedReport>| {
                let unleash_client = unleash_client.clone();
                let token_cache = token_cache.clone();
                async move { send_upstream(&unleash_client, &token_cache, &report).await }
            },
        ),
    ]
}

fn create_swap_and_seal_usage_windows_task(
    current_window: CurrentWindow,
    mut reporter: Reporter,
    pending_reports: PendingReports,
    report_queued: watch::Sender<()>,
) -> BackgroundTask {
    let mut opened_at = SystemTime::now();
    Box::pin(async move {
        let mut ticks = interval_at(Instant::now() + WINDOW_LENGTH, WINDOW_LENGTH);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let sealed_at = SystemTime::now();
            let old_window = current_window.swap().await;
            let sealed_window = old_window.seal(Period {
                from: opened_at,
                to: sealed_at,
            });
            for report in reporter.build_reports(sealed_window) {
                pending_reports.push(report);
            }
            report_queued.send_replace(());
            opened_at = sealed_at;
        }
    })
}

#[derive(Clone)]
struct PendingReports {
    max_bytes: usize,
    queue: Arc<Mutex<ReportQueue>>,
}

impl PendingReports {
    fn new(max_bytes: usize) -> Self {
        PendingReports {
            max_bytes,
            queue: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ReportQueue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, report: Report) {
        let (edge_id, seq) = (report.edge_id, report.seq);
        match QueuedReport::try_from(report) {
            Ok(queued) => self.push_within_limit(queued),
            Err(reason) => error!(
                "Dropped usage report {seq} of Edge {edge_id}: it could not be turned into JSON: {reason}"
            ),
        }
    }

    fn push_within_limit(&self, report: QueuedReport) {
        let mut queue = self.lock();
        queue.push(report);
        while queue.bytes > self.max_bytes
            && let Some(dropped) = queue.remove_at(0)
        {
            warn!(
                "Dropped usage report {} of Edge {}: the queue is over its limit of {} bytes",
                dropped.seq, dropped.edge_id, self.max_bytes
            );
        }
    }

    fn oldest(&self) -> Option<Arc<QueuedReport>> {
        let queue = self.lock();
        queue.reports.front().map(|pending| pending.report.clone())
    }

    fn remove(&self, seq: u64) {
        let mut queue = self.lock();
        if let Some(index) = queue
            .reports
            .iter()
            .position(|pending| pending.report.seq == seq)
        {
            queue.remove_at(index);
        }
    }

    fn count_retryable_answer(&self, seq: u64) -> u32 {
        let mut queue = self.lock();
        let Some(pending) = queue
            .reports
            .iter_mut()
            .find(|pending| pending.report.seq == seq)
        else {
            return 0;
        };
        pending.retryable_answers += 1;
        pending.retryable_answers
    }
}

struct PendingReport {
    report: Arc<QueuedReport>,
    retryable_answers: u32,
}

#[derive(Default)]
struct ReportQueue {
    reports: VecDeque<PendingReport>,
    bytes: usize,
}

impl ReportQueue {
    fn push(&mut self, report: QueuedReport) {
        self.bytes += report.bytes();
        self.reports.push_back(PendingReport {
            report: Arc::new(report),
            retryable_answers: 0,
        });
    }

    fn remove_at(&mut self, index: usize) -> Option<Arc<QueuedReport>> {
        let removed = self.reports.remove(index)?.report;
        self.bytes = self.bytes.saturating_sub(removed.bytes());
        Some(removed)
    }
}

fn create_send_usage_reports_task<SendReport, Sending>(
    pending_reports: PendingReports,
    mut report_queued: watch::Receiver<()>,
    mut backoff: Backoff,
    send: SendReport,
) -> BackgroundTask
where
    SendReport: Fn(Arc<QueuedReport>) -> Sending + Send + 'static,
    Sending: Future<Output = Delivery> + Send,
{
    Box::pin(async move {
        loop {
            let Some(report) = pending_reports.oldest() else {
                if report_queued.changed().await.is_err() {
                    return;
                }
                continue;
            };
            let (edge_id, seq) = (report.edge_id, report.seq);
            match send(report).await {
                Delivery::Stored => {
                    pending_reports.remove(seq);
                    backoff.reset();
                }
                Delivery::StoredInPart(left_out) => {
                    warn!(
                        "Upstream stored usage report {seq} of Edge {edge_id} without {} malformed token keys and {} malformed interval buckets",
                        left_out.dropped_token_keys, left_out.dropped_interval_buckets
                    );
                    pending_reports.remove(seq);
                    backoff.reset();
                }
                Delivery::Rejected(reason) => {
                    warn!(
                        "Dropped usage report {seq} of Edge {edge_id}: upstream rejected it: {reason}"
                    );
                    pending_reports.remove(seq);
                    backoff.reset();
                }
                Delivery::Unstorable(reason) => {
                    warn!("Dropped usage report {seq} of Edge {edge_id}: {reason}");
                    pending_reports.remove(seq);
                }
                Delivery::Retryable(reason) => {
                    if pending_reports.count_retryable_answer(seq) >= MAX_RETRYABLE_ANSWERS {
                        error!(
                            "Dropped usage report {seq} of Edge {edge_id} after {MAX_RETRYABLE_ANSWERS} retryable answers: {reason}"
                        );
                        pending_reports.remove(seq);
                        backoff.reset();
                        continue;
                    }
                    let wait = backoff.next_wait(None);
                    warn!(
                        "Upstream did not confirm that usage report {seq} of Edge {edge_id} was stored, retrying in {wait:?}: {reason}"
                    );
                    sleep(wait).await;
                }
                Delivery::Blocked(reason) => {
                    let wait = backoff.next_wait(None);
                    error!(
                        "Usage report {seq} of Edge {edge_id} was not stored, retrying in {wait:?}: {reason}"
                    );
                    sleep(wait).await;
                }
                Delivery::NotStoredYet {
                    reason,
                    retry_after,
                } => {
                    let wait = backoff.next_wait(retry_after);
                    warn!(
                        "Usage report {seq} of Edge {edge_id} was not stored, retrying in {wait:?}: {reason}"
                    );
                    sleep(wait).await;
                }
            }
        }
    })
}

#[derive(Debug, PartialEq)]
enum Delivery {
    Stored,
    StoredInPart(UsageReportWarnings),
    Rejected(String),
    Retryable(String),
    Unstorable(String),
    Blocked(String),
    NotStoredYet {
        reason: String,
        retry_after: Option<Duration>,
    },
}

impl Delivery {
    fn of(report: &QueuedReport, results: Vec<UsageReportResult>) -> Self {
        results
            .into_iter()
            .find(|result| result.edge_id == report.edge_id && result.seq == report.seq)
            .map_or_else(
                || Delivery::Retryable("upstream gave no result for it".into()),
                Delivery::from,
            )
    }
}

impl From<UsageReportResult> for Delivery {
    fn from(result: UsageReportResult) -> Self {
        match result.status {
            UsageReportStatus::Accepted
            | UsageReportStatus::Duplicate
            | UsageReportStatus::Queued => match result.warnings {
                Some(warnings) if warnings != UsageReportWarnings::default() => {
                    Delivery::StoredInPart(warnings)
                }
                _ => Delivery::Stored,
            },
            UsageReportStatus::Rejected => {
                Delivery::Rejected(result.reason.unwrap_or_else(|| "no reason given".into()))
            }
            UsageReportStatus::Unknown(status) => {
                Delivery::Retryable(format!("upstream gave it the unknown status {status:?}"))
            }
        }
    }
}

impl From<UsageReportsNotStored> for Delivery {
    fn from(error: UsageReportsNotStored) -> Self {
        let reason = error.to_string();
        match error {
            UsageReportsNotStored::Refused {
                status: StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE,
                ..
            }
            | UsageReportsNotStored::Unreadable(_) => Delivery::Unstorable(reason),
            UsageReportsNotStored::Refused {
                status: StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND,
                ..
            } => Delivery::Blocked(reason),
            UsageReportsNotStored::Refused { retry_after, .. } => Delivery::NotStoredYet {
                reason,
                retry_after,
            },
            UsageReportsNotStored::Failed(_) => Delivery::NotStoredYet {
                reason,
                retry_after: None,
            },
        }
    }
}

struct Backoff {
    limit: Duration,
    jitter: fn(Duration) -> Duration,
}

impl Backoff {
    const FIRST_LIMIT: Duration = Duration::from_secs(1);
    const LONGEST_LIMIT: Duration = Duration::from_secs(300);

    fn new(jitter: fn(Duration) -> Duration) -> Self {
        Backoff {
            limit: Self::FIRST_LIMIT,
            jitter,
        }
    }

    fn reset(&mut self) {
        self.limit = Self::FIRST_LIMIT;
    }

    fn next_wait(&mut self, retry_after: Option<Duration>) -> Duration {
        let wait = match retry_after {
            Some(asked) => asked.min(Self::LONGEST_LIMIT),
            None => (self.jitter)(self.limit),
        };
        self.limit = (self.limit * 2).min(Self::LONGEST_LIMIT);
        wait
    }
}

fn full_jitter(limit: Duration) -> Duration {
    rng().random_range(Duration::ZERO..=limit)
}

async fn send_upstream(
    unleash_client: &UnleashClient,
    token_cache: &TokenCache,
    report: &QueuedReport,
) -> Delivery {
    let Some(token) = find_first_valid_token(token_cache) else {
        return Delivery::NotStoredYet {
            reason: "no validated backend token to send it with".into(),
            retry_after: None,
        };
    };
    match unleash_client
        .send_usage_reports(&UsageReports::from(report), &token)
        .await
    {
        Ok(results) => Delivery::of(report, results),
        Err(error) => error.into(),
    }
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
    use unleash_edge_http_client::ClientMetaInformation;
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
        assert_eq!(
            TokenKey::parse(&validated(token)),
            Some(TokenKey::V1(token.into()))
        );
    }

    #[test_case("Q2hhbmdlTWVQbGVhc2VYWQ" ; "plain selector")]
    #[test_case("selector_abcdefghijklm" ; "selector with an underscore")]
    #[test_case("-_-_-_-_-_-_-_-_-_-_-_" ; "selector of only separators")]
    fn parses_v2_tokens_as_their_selector(selector: &str) {
        let token = format!("*:development.v2_{selector}_{V2_SECRET}");

        assert_eq!(
            TokenKey::parse(&validated(&token)),
            Some(TokenKey::V2(selector.into()))
        );
    }

    #[test_case("*:development.v2_short_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDE" ; "short selector")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_tooshort" ; "short secret")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDEF" ; "long secret")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ" ; "no secret")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYW!_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDE" ; "selector not base64url")]
    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_abcdefghijklmnopqrstuvwxyz0123456789-_ABCD!" ; "secret not base64url")]
    fn rejects_malformed_v2_tokens(token: &str) {
        assert_eq!(TokenKey::parse(&validated(token)), None);
    }

    #[test]
    fn v2_keys_never_show_the_secret() {
        let token = format!("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_{V2_SECRET}");

        let key = TokenKey::parse(&validated(&token)).expect("a valid v2 token");

        for shown in [format!("{key}"), format!("{key:?}")] {
            assert_eq!(shown, "v2:Q2hhbmdlTWVQbGVhc2VYWQ");
        }
    }

    #[test]
    fn v1_keys_never_show_the_secret() {
        let secret = "abcdefghijklmnopqrstuvwxyz";
        let token = format!("*:development.{secret}");

        let key = TokenKey::parse(&validated(&token)).expect("a valid v1 token");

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
        assert_eq!(TokenKey::parse(&validated(token)), None);
    }

    fn counted(
        counts: &DashMap<TokenKey, RequestCounts>,
        token: &TokenKey,
        request: BillableRequest,
    ) -> u64 {
        counts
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

        assert_eq!(
            counted(&window.counts, &token, BillableRequest::Frontend),
            3
        );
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

        assert_eq!(counted(&window.counts, &token, request), 80_000);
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

        assert_eq!(counted(&window.counts, &token, request), 2);
    }

    #[test]
    fn counts_features_buckets_apart() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());
        let default_bucket = BillableRequest::Features(IntervalBucket::for_features(None));
        let slower_bucket = BillableRequest::Features(IntervalBucket::for_features(Some(20_000)));

        window.count(&token, default_bucket);
        window.count(&token, slower_bucket);

        assert_eq!(counted(&window.counts, &token, default_bucket), 1);
        assert_eq!(counted(&window.counts, &token, slower_bucket), 1);
    }

    #[test]
    fn counts_metrics_buckets_apart() {
        let window = OpenWindow::default();
        let token = TokenKey::V2("Q2hhbmdlTWVQbGVhc2VYWQ".into());
        let default_bucket = BillableRequest::Metrics(IntervalBucket::for_metrics(None));
        let slower_bucket = BillableRequest::Metrics(IntervalBucket::for_metrics(Some(120_000)));

        window.count(&token, default_bucket);
        window.count(&token, slower_bucket);

        assert_eq!(counted(&window.counts, &token, default_bucket), 1);
        assert_eq!(counted(&window.counts, &token, slower_bucket), 1);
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
                &window.counts,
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
    async fn swaps_the_usage_window_once_every_window_length() {
        let current_window = CurrentWindow::default();
        let swapping_and_sealing = tokio::spawn(create_swap_and_seal_usage_windows_task(
            current_window.clone(),
            Reporter::new(edge_id(), Hosting::SelfHosted),
            PendingReports::new(usize::MAX),
            watch::Sender::new(()),
        ));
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

        swapping_and_sealing.abort();
    }

    async fn seal_windows_counting(requests_per_window: &[u64]) -> Vec<Arc<QueuedReport>> {
        let current_window = CurrentWindow::default();
        let pending_reports = PendingReports::new(usize::MAX);
        let swapping_and_sealing = tokio::spawn(create_swap_and_seal_usage_windows_task(
            current_window.clone(),
            Reporter::new(edge_id(), Hosting::SelfHosted),
            pending_reports.clone(),
            watch::Sender::new(()),
        ));
        let token = TokenKey::V2(SELECTOR.into());
        let start = Instant::now();

        for (window_index, requests) in (1..).zip(requests_per_window) {
            for _ in 0..*requests {
                current_window.count(&token, BillableRequest::Frontend);
            }
            tokio::time::sleep_until(start + WINDOW_LENGTH * window_index + Duration::from_secs(1))
                .await;
        }
        swapping_and_sealing.abort();

        let mut queue = pending_reports.lock();
        queue
            .reports
            .drain(..)
            .map(|pending| pending.report)
            .collect()
    }

    fn report_json(report: &QueuedReport) -> serde_json::Value {
        serde_json::to_value(report).expect("a report serializes")
    }

    fn period_of(report: &QueuedReport) -> [u64; 2] {
        serde_json::from_value(report_json(report)["period"].take())
            .expect("a period is two timestamps")
    }

    fn frontend_requests_in(report: &QueuedReport) -> u64 {
        report_json(report)["tokens"][format!("v2:{SELECTOR}")]["frontend"]
            .as_u64()
            .unwrap_or(0)
    }

    #[tokio::test(start_paused = true)]
    async fn queues_a_report_with_the_counts_of_the_old_window() {
        let queued = seal_windows_counting(&[3]).await;

        assert_eq!(queued.len(), 1);
        assert_eq!(frontend_requests_in(&queued[0]), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn queues_reports_oldest_first() {
        let queued = seal_windows_counting(&[1, 2, 3]).await;

        let counts: Vec<u64> = queued
            .iter()
            .map(|report| frontend_requests_in(report))
            .collect();
        assert_eq!(counts, vec![1, 2, 3]);
    }

    #[tokio::test(start_paused = true)]
    async fn numbers_queued_reports_from_zero_up() {
        let queued = seal_windows_counting(&[0, 0, 0]).await;

        let numbered: Vec<(Ulid, u64)> = queued
            .iter()
            .map(|report| (report.edge_id, report.seq))
            .collect();
        assert_eq!(
            numbered,
            vec![(edge_id(), 0), (edge_id(), 1), (edge_id(), 2)]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn queues_every_report_of_a_big_window_in_order() {
        let current_window = CurrentWindow::default();
        let pending_reports = PendingReports::new(usize::MAX);
        let swapping_and_sealing = tokio::spawn(create_swap_and_seal_usage_windows_task(
            current_window.clone(),
            Reporter::new(edge_id(), Hosting::SelfHosted),
            pending_reports.clone(),
            watch::Sender::new(()),
        ));
        for number in 0..2_000 {
            let token = TokenKey::V1(format!("default:development.{number:064}"));
            current_window.count(&token, BillableRequest::Frontend);
        }

        sleep(WINDOW_LENGTH + Duration::from_secs(1)).await;
        swapping_and_sealing.abort();

        let seqs: Vec<u64> = pending_reports
            .lock()
            .reports
            .iter()
            .map(|pending| pending.report.seq)
            .collect();
        assert_eq!(seqs, vec![0, 1, 2]);
    }

    #[tokio::test(start_paused = true)]
    async fn each_queued_report_starts_where_the_previous_one_ended() {
        let queued = seal_windows_counting(&[0, 0, 0]).await;

        let periods: Vec<[u64; 2]> = queued.iter().map(|report| period_of(report)).collect();
        assert_eq!(periods.len(), 3);
        for [from, to] in &periods {
            assert!(from <= to);
        }
        for pair in periods.windows(2) {
            assert_eq!(pair[1][0], pair[0][1]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sends_one_report_for_each_sealed_window() {
        let current_window = CurrentWindow::default();
        let pending_reports = PendingReports::new(usize::MAX);
        let (report_queued, report_queued_receiver) = watch::channel(());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let swapping_and_sealing = tokio::spawn(create_swap_and_seal_usage_windows_task(
            current_window.clone(),
            Reporter::new(edge_id(), Hosting::SelfHosted),
            pending_reports.clone(),
            report_queued,
        ));
        let sending = tokio::spawn(create_send_usage_reports_task(
            pending_reports.clone(),
            report_queued_receiver,
            Backoff::new(full_jitter),
            {
                let sent = sent.clone();
                move |report: Arc<QueuedReport>| {
                    sent.lock()
                        .expect("no test panicked holding the lock")
                        .push((report.edge_id, report.seq));
                    async { Delivery::Stored }
                }
            },
        ));
        current_window.count(&TokenKey::V2(SELECTOR.into()), BillableRequest::Frontend);

        tokio::time::sleep_until(Instant::now() + WINDOW_LENGTH * 2 + Duration::from_secs(1)).await;

        assert_eq!(
            *sent.lock().expect("no test panicked holding the lock"),
            vec![(edge_id(), 0), (edge_id(), 1)]
        );
        assert!(pending_reports.oldest().is_none());
        swapping_and_sealing.abort();
        sending.abort();
    }

    fn not_stored_yet() -> Delivery {
        Delivery::NotStoredYet {
            reason: "upstream answered 503 Service Unavailable".into(),
            retry_after: None,
        }
    }

    fn asked_to_wait(seconds: u64) -> Delivery {
        Delivery::NotStoredYet {
            reason: "upstream answered 429 Too Many Requests".into(),
            retry_after: Some(Duration::from_secs(seconds)),
        }
    }

    async fn attempts_answered_with(
        reports: usize,
        answers: Vec<Delivery>,
    ) -> (Vec<(u64, u64)>, PendingReports) {
        let pending_reports = PendingReports::new(usize::MAX);
        let mut reporter = Reporter::new(edge_id(), Hosting::SelfHosted);
        for _ in 0..reports {
            for report in reporter.build_reports(sealed_between(0, 60_000, OpenWindow::default())) {
                pending_reports.push(report);
            }
        }
        let answers = Arc::new(Mutex::new(VecDeque::from(answers)));
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let (_report_queued, report_queued_receiver) = watch::channel(());
        let start = Instant::now();
        let shipping = tokio::spawn(create_send_usage_reports_task(
            pending_reports.clone(),
            report_queued_receiver,
            Backoff::new(|limit| limit),
            {
                let attempts = attempts.clone();
                move |report: Arc<QueuedReport>| {
                    attempts
                        .lock()
                        .expect("no test panicked holding the lock")
                        .push((report.seq, start.elapsed().as_secs()));
                    let answer = answers
                        .lock()
                        .expect("no test panicked holding the lock")
                        .pop_front()
                        .unwrap_or(Delivery::Stored);
                    async move { answer }
                }
            },
        ));

        tokio::time::sleep(Duration::from_secs(3_600)).await;
        shipping.abort();

        let attempts = attempts
            .lock()
            .expect("no test panicked holding the lock")
            .clone();
        (attempts, pending_reports)
    }

    fn seqs_sent(attempts: &[(u64, u64)]) -> Vec<u64> {
        attempts.iter().map(|(seq, _)| *seq).collect()
    }

    fn seconds_between(attempts: &[(u64, u64)]) -> Vec<u64> {
        attempts
            .windows(2)
            .map(|pair| pair[1].1 - pair[0].1)
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn retries_the_oldest_report_until_upstream_stores_it() {
        let (attempts, pending_reports) =
            attempts_answered_with(2, vec![not_stored_yet(), not_stored_yet()]).await;

        assert_eq!(seqs_sent(&attempts), vec![0, 0, 0, 1]);
        assert!(pending_reports.oldest().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_twice_as_long_after_each_failure_up_to_five_minutes() {
        let failures = std::iter::repeat_with(not_stored_yet).take(10).collect();

        let (attempts, _) = attempts_answered_with(1, failures).await;

        assert_eq!(
            seconds_between(&attempts),
            vec![1, 2, 4, 8, 16, 32, 64, 128, 256, 300]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waits_one_second_again_after_a_report_is_stored() {
        let (attempts, _) = attempts_answered_with(
            2,
            vec![not_stored_yet(), Delivery::Stored, not_stored_yet()],
        )
        .await;

        assert_eq!(seqs_sent(&attempts), vec![0, 0, 1, 1]);
        assert_eq!(seconds_between(&attempts), vec![1, 0, 1]);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_as_long_as_upstream_asks() {
        let (attempts, _) = attempts_answered_with(1, vec![asked_to_wait(10)]).await;

        assert_eq!(seconds_between(&attempts), vec![10]);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_at_most_five_minutes_when_upstream_asks_for_longer() {
        let (attempts, _) = attempts_answered_with(1, vec![asked_to_wait(3_600)]).await;

        assert_eq!(seconds_between(&attempts), vec![300]);
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn drops_a_report_upstream_can_never_store_and_sends_the_next() {
        let (attempts, pending_reports) = attempts_answered_with(
            2,
            vec![Delivery::Unstorable(
                "upstream answered 400 Bad Request".into(),
            )],
        )
        .await;

        assert_eq!(attempts, vec![(0, 0), (1, 0)]);
        assert!(pending_reports.oldest().is_none());
        assert!(logs_contain(
            "Dropped usage report 0 of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV: upstream answered 400 Bad Request"
        ));
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn keeps_retrying_a_report_upstream_blocks() {
        let (attempts, _) = attempts_answered_with(
            1,
            vec![Delivery::Blocked(
                "upstream answered 401 Unauthorized".into(),
            )],
        )
        .await;

        assert_eq!(attempts, vec![(0, 0), (0, 1)]);
        assert!(logs_contain(
            "Usage report 0 of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV was not stored, retrying in 1s: upstream answered 401 Unauthorized"
        ));
    }

    fn report_with_tokens(reporter: &mut Reporter, tokens: usize) -> Report {
        let window = OpenWindow::default();
        for number in 0..tokens {
            window.count(
                &TokenKey::V2(format!("{number:022}")),
                BillableRequest::Frontend,
            );
        }
        reporter
            .build_reports(sealed_between(0, 60_000, window))
            .remove(0)
    }

    fn queued_bytes(tokens: usize) -> usize {
        let mut reporter = Reporter::new(edge_id(), Hosting::SelfHosted);
        QueuedReport::try_from(report_with_tokens(&mut reporter, tokens))
            .expect("a report serializes")
            .bytes()
    }

    fn queue_with_limit(max_bytes: usize, tokens_per_report: &[usize]) -> PendingReports {
        let pending_reports = PendingReports::new(max_bytes);
        let mut reporter = Reporter::new(edge_id(), Hosting::SelfHosted);
        for tokens in tokens_per_report {
            pending_reports.push(report_with_tokens(&mut reporter, *tokens));
        }
        pending_reports
    }

    fn seqs_queued(pending_reports: &PendingReports) -> Vec<u64> {
        let queue = pending_reports.lock();
        queue
            .reports
            .iter()
            .map(|pending| pending.report.seq)
            .collect()
    }

    #[test]
    fn keeps_every_report_when_the_queue_is_exactly_at_its_limit() {
        let pending_reports = queue_with_limit(3 * queued_bytes(1), &[1, 1, 1]);

        assert_eq!(seqs_queued(&pending_reports), vec![0, 1, 2]);
        assert_eq!(pending_reports.lock().bytes, 3 * queued_bytes(1));
    }

    #[test]
    #[traced_test]
    fn drops_and_logs_the_oldest_reports_when_the_queue_is_over_its_limit() {
        let limit = 3 * queued_bytes(1) - 1;

        let pending_reports = queue_with_limit(limit, &[1, 1, 1, 1]);

        assert_eq!(seqs_queued(&pending_reports), vec![2, 3]);
        assert_eq!(pending_reports.lock().bytes, 2 * queued_bytes(1));
        for seq in [0, 1] {
            assert!(logs_contain(&format!(
                "Dropped usage report {seq} of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV: the queue is over its limit of {limit} bytes"
            )));
        }
        assert!(!logs_contain("Dropped usage report 2"));
    }

    #[test]
    fn drops_as_many_small_reports_as_a_big_one_needs() {
        let limit = queued_bytes(50) + queued_bytes(1);

        let pending_reports = queue_with_limit(limit, &[1, 1, 1, 1, 50]);

        assert_eq!(seqs_queued(&pending_reports), vec![3, 4]);
        assert_eq!(pending_reports.lock().bytes, limit);
    }

    #[test]
    #[traced_test]
    fn drops_a_report_bigger_than_the_whole_limit() {
        let pending_reports = queue_with_limit(queued_bytes(50) - 1, &[1, 50]);

        assert_eq!(seqs_queued(&pending_reports), Vec::<u64>::new());
        assert_eq!(pending_reports.lock().bytes, 0);
        assert!(logs_contain("Dropped usage report 1 of Edge"));
    }

    #[test]
    fn removing_a_report_makes_room_for_a_new_one() {
        let pending_reports = PendingReports::new(2 * queued_bytes(1));
        let mut reporter = Reporter::new(edge_id(), Hosting::SelfHosted);
        pending_reports.push(report_with_tokens(&mut reporter, 1));
        pending_reports.push(report_with_tokens(&mut reporter, 1));

        pending_reports.remove(0);
        assert_eq!(pending_reports.lock().bytes, queued_bytes(1));
        pending_reports.push(report_with_tokens(&mut reporter, 1));

        assert_eq!(seqs_queued(&pending_reports), vec![1, 2]);
        assert_eq!(pending_reports.lock().bytes, 2 * queued_bytes(1));
    }

    #[test_case(not_stored_yet(); "when the send fails")]
    #[test_case(Delivery::Stored; "when upstream stores it")]
    #[tokio::test(start_paused = true)]
    async fn sends_the_next_report_after_the_one_being_sent_is_dropped(answer: Delivery) {
        let pending_reports = PendingReports::new(queued_bytes(1));
        let mut reporter = Reporter::new(edge_id(), Hosting::SelfHosted);
        pending_reports.push(report_with_tokens(&mut reporter, 1));
        let first_send = Mutex::new(Some((report_with_tokens(&mut reporter, 1), answer)));
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let (_report_queued, report_queued_receiver) = watch::channel(());
        let sending = tokio::spawn(create_send_usage_reports_task(
            pending_reports.clone(),
            report_queued_receiver,
            Backoff::new(|limit| limit),
            {
                let attempts = attempts.clone();
                let pending_reports = pending_reports.clone();
                move |report: Arc<QueuedReport>| {
                    attempts
                        .lock()
                        .expect("no test panicked holding the lock")
                        .push(report.seq);
                    let first_send = first_send
                        .lock()
                        .expect("no test panicked holding the lock")
                        .take();
                    let answer = match first_send {
                        Some((newer_report, answer)) => {
                            pending_reports.push(newer_report);
                            answer
                        }
                        None => Delivery::Stored,
                    };
                    async move { answer }
                }
            },
        ));

        tokio::time::sleep(Duration::from_secs(60)).await;
        sending.abort();

        assert_eq!(
            *attempts.lock().expect("no test panicked holding the lock"),
            vec![0, 1]
        );
        assert!(pending_reports.oldest().is_none());
    }

    fn refused(status: StatusCode, retry_after: Option<Duration>) -> Delivery {
        Delivery::from(UsageReportsNotStored::Refused {
            status,
            retry_after,
        })
    }

    fn result(seq: u64, status: UsageReportStatus) -> UsageReportResult {
        UsageReportResult {
            edge_id: edge_id(),
            seq,
            status,
            reason: None,
            warnings: None,
        }
    }

    fn delivery_of_first_report(results: Vec<UsageReportResult>) -> Delivery {
        let report = report_with_tokens(&mut Reporter::new(edge_id(), Hosting::SelfHosted), 1);
        let queued = QueuedReport::try_from(report).expect("a report serializes");
        Delivery::of(&queued, results)
    }

    #[test_case(UsageReportStatus::Accepted ; "accepted")]
    #[test_case(UsageReportStatus::Duplicate ; "duplicate")]
    #[test_case(UsageReportStatus::Queued ; "queued")]
    fn a_report_with_a_known_good_status_is_stored(status: UsageReportStatus) {
        assert_eq!(
            delivery_of_first_report(vec![result(0, status)]),
            Delivery::Stored
        );
    }

    #[test]
    fn a_rejected_report_keeps_the_reason_upstream_gave() {
        let rejected = UsageReportResult {
            reason: Some("period ends before it starts".into()),
            ..result(0, UsageReportStatus::Rejected)
        };

        assert_eq!(
            delivery_of_first_report(vec![rejected]),
            Delivery::Rejected("period ends before it starts".into())
        );
    }

    #[test]
    fn an_unknown_status_is_a_retryable_answer() {
        let unknown = result(0, UsageReportStatus::Unknown("postponed".into()));

        assert_eq!(
            delivery_of_first_report(vec![unknown]),
            Delivery::Retryable("upstream gave it the unknown status \"postponed\"".into())
        );
    }

    #[test]
    fn no_result_for_the_report_is_a_retryable_answer() {
        let other_seq = result(1, UsageReportStatus::Accepted);
        let other_edge = UsageReportResult {
            edge_id: Ulid::nil(),
            ..result(0, UsageReportStatus::Accepted)
        };

        assert_eq!(
            delivery_of_first_report(vec![other_seq, other_edge]),
            Delivery::Retryable("upstream gave no result for it".into())
        );
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn drops_a_rejected_report_and_waits_one_second_again_after_it() {
        let (attempts, _) = attempts_answered_with(
            2,
            vec![
                not_stored_yet(),
                Delivery::Rejected("period ends before it starts".into()),
                not_stored_yet(),
            ],
        )
        .await;

        assert_eq!(attempts, vec![(0, 0), (0, 1), (1, 1), (1, 2)]);
        assert!(logs_contain(
            "Dropped usage report 0 of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV: upstream rejected it: period ends before it starts"
        ));
    }

    fn retryable_answers(times: usize) -> Vec<Delivery> {
        std::iter::repeat_with(|| Delivery::Retryable("upstream gave no result for it".into()))
            .take(times)
            .collect()
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn keeps_a_report_after_nine_retryable_answers() {
        let (attempts, _) = attempts_answered_with(1, retryable_answers(9)).await;

        assert_eq!(seqs_sent(&attempts), vec![0; 10]);
        assert_eq!(
            seconds_between(&attempts),
            vec![1, 2, 4, 8, 16, 32, 64, 128, 256]
        );
        assert!(logs_contain(
            "Upstream did not confirm that usage report 0 of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV was stored, retrying in 1s: upstream gave no result for it"
        ));
        assert!(!logs_contain("Dropped usage report"));
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn drops_a_report_at_its_tenth_retryable_answer_and_waits_one_second_again() {
        let mut answers = retryable_answers(10);
        answers.push(not_stored_yet());

        let (attempts, pending_reports) = attempts_answered_with(2, answers).await;

        assert_eq!(seqs_sent(&attempts[..10]), vec![0; 10]);
        assert_eq!(seqs_sent(&attempts[10..]), vec![1, 1]);
        assert_eq!(seconds_between(&attempts[9..]), vec![0, 1]);
        assert_eq!(pending_reports.lock().bytes, 0);
        assert!(logs_contain(
            "Dropped usage report 0 of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV after 10 retryable answers: upstream gave no result for it"
        ));
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn failed_sends_do_not_count_as_retryable_answers() {
        let mut answers = retryable_answers(5);
        answers.push(not_stored_yet());
        answers.extend(retryable_answers(4));

        let (attempts, _) = attempts_answered_with(1, answers).await;

        assert_eq!(seqs_sent(&attempts), vec![0; 11]);
        assert!(!logs_contain("Dropped usage report"));
    }

    #[tokio::test(start_paused = true)]
    async fn counts_retryable_answers_for_each_report_apart() {
        let mut answers = retryable_answers(9);
        answers.push(Delivery::Stored);
        answers.extend(retryable_answers(9));

        let (attempts, _) = attempts_answered_with(2, answers).await;

        assert_eq!(seqs_sent(&attempts), [[0; 10], [1; 10]].concat());
    }

    #[tokio::test(start_paused = true)]
    #[traced_test]
    async fn removes_a_report_stored_in_part_and_logs_how_much_was_left_out() {
        let stored_in_part = Delivery::from(UsageReportResult {
            warnings: Some(UsageReportWarnings {
                dropped_token_keys: 2,
                dropped_interval_buckets: 1,
            }),
            ..result(0, UsageReportStatus::Accepted)
        });

        let (attempts, _) = attempts_answered_with(2, vec![stored_in_part]).await;

        assert_eq!(attempts, vec![(0, 0), (1, 0)]);
        assert!(logs_contain(
            "Upstream stored usage report 0 of Edge 01ARZ3NDEKTSV4RRFFQ69G5FAV without 2 malformed token keys and 1 malformed interval buckets"
        ));
    }

    #[test_case(StatusCode::BAD_REQUEST ; "bad request")]
    #[test_case(StatusCode::PAYLOAD_TOO_LARGE ; "payload too large")]
    fn a_report_upstream_rejects_as_malformed_or_too_large_is_unstorable(status: StatusCode) {
        assert_eq!(
            refused(status, None),
            Delivery::Unstorable(format!("upstream answered {status}"))
        );
    }

    #[test]
    fn a_report_whose_answer_is_unreadable_is_unstorable() {
        assert_eq!(
            Delivery::from(UsageReportsNotStored::Unreadable("not JSON".into())),
            Delivery::Unstorable("not JSON".into())
        );
    }

    #[test_case(StatusCode::UNAUTHORIZED ; "unauthorized")]
    #[test_case(StatusCode::FORBIDDEN ; "forbidden")]
    #[test_case(StatusCode::NOT_FOUND ; "not found")]
    fn a_report_upstream_refuses_to_take_is_blocked(status: StatusCode) {
        assert_eq!(
            refused(status, None),
            Delivery::Blocked(format!("upstream answered {status}"))
        );
    }

    #[test_case(StatusCode::TOO_MANY_REQUESTS ; "too many requests")]
    #[test_case(StatusCode::REQUEST_TIMEOUT ; "request timeout")]
    #[test_case(StatusCode::INTERNAL_SERVER_ERROR ; "internal server error")]
    #[test_case(StatusCode::BAD_GATEWAY ; "bad gateway")]
    #[test_case(StatusCode::SERVICE_UNAVAILABLE ; "service unavailable")]
    fn other_refusals_are_retried_when_upstream_asks(status: StatusCode) {
        assert_eq!(
            refused(status, Some(Duration::from_secs(7))),
            Delivery::NotStoredYet {
                reason: format!("upstream answered {status}"),
                retry_after: Some(Duration::from_secs(7)),
            }
        );
    }

    #[test]
    fn a_report_that_could_not_be_sent_is_retried() {
        assert_eq!(
            Delivery::from(UsageReportsNotStored::Failed("connection refused".into())),
            Delivery::NotStoredYet {
                reason: "connection refused".into(),
                retry_after: None,
            }
        );
    }

    #[test]
    fn full_jitter_waits_no_longer_than_the_limit() {
        for limit in [
            Duration::ZERO,
            Duration::from_millis(1),
            Duration::from_secs(1),
            Duration::from_secs(300),
        ] {
            for _ in 0..1_000 {
                assert!(full_jitter(limit) <= limit);
            }
        }
    }

    #[tokio::test]
    async fn keeps_a_report_while_there_is_no_validated_backend_token() {
        let unleash_client = UnleashClient::from_url_with_backing_client(
            url::Url::parse("http://localhost:1").expect("a valid URL"),
            "Authorization".into(),
            reqwest::Client::new(),
            ClientMetaInformation {
                app_name: "usage-tests".into(),
                instance_id: edge_id(),
                connection_id: edge_id(),
            },
        );
        let report = Reporter::new(edge_id(), Hosting::SelfHosted)
            .build_reports(sealed_between(0, 60_000, OpenWindow::default()))
            .remove(0);
        let queued = QueuedReport::try_from(report).expect("a report serializes");

        assert_eq!(
            send_upstream(&unleash_client, &TokenCache::default(), &queued).await,
            Delivery::NotStoredYet {
                reason: "no validated backend token to send it with".into(),
                retry_after: None,
            }
        );
    }

    pub(super) const V1_TOKEN: &str =
        "aproject:development.5c806b5320c88cf27e81f3e9b97dab298a77d5879316e3c2d806206b";

    pub(super) fn edge_id() -> Ulid {
        Ulid::from_string("01ARZ3NDEKTSV4RRFFQ69G5FAV").expect("a valid ULID")
    }

    pub(super) fn sealed_between(from_ms: u64, to_ms: u64, window: OpenWindow) -> SealedWindow {
        window.seal(Period {
            from: UNIX_EPOCH + Duration::from_millis(from_ms),
            to: UNIX_EPOCH + Duration::from_millis(to_ms),
        })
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

    pub(super) const SELECTOR: &str = "Q2hhbmdlTWVQbGVhc2VYWQ";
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
            &current_window.0.load().counts,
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

    fn validated(token: &str) -> EdgeToken {
        EdgeToken {
            token: token.into(),
            status: TokenValidationStatus::Validated,
            ..EdgeToken::default()
        }
    }

    fn pretrusted(token: &str) -> EdgeToken {
        EdgeToken {
            token: token.into(),
            status: TokenValidationStatus::Trusted,
            ..EdgeToken::default()
        }
    }

    async fn counted_for_pretrusted(tokens: &[&str]) -> Vec<(TokenKey, u64)> {
        let current_window = CurrentWindow::default();
        for token in tokens {
            let server = server_answering(&current_window, Some(pretrusted(token)), StatusCode::OK);
            server.get("/api/frontend").await.assert_status_ok();
        }

        let counts = &current_window.0.load().counts;
        counts
            .iter()
            .map(|entry| {
                let key = entry.key().clone();
                let frontend_requests = counted(counts, &key, BillableRequest::Frontend);
                (key, frontend_requests)
            })
            .collect()
    }

    #[test_case("*:development.v2_Q2hhbmdlTWVQbGVhc2VYWQ_abcdefghijklmnopqrstuvwxyz0123456789-_ABCDE" ; "v2 token")]
    #[test_case(V1_TOKEN ; "well formed v1 token")]
    #[test_case("secret-123" ; "legacy secret")]
    #[test_case("*:development.pretrusted" ; "short v1 secret")]
    #[test_case("has a space" ; "secret with a space")]
    #[test_case("" ; "empty secret")]
    #[tokio::test]
    async fn counts_every_pretrusted_token_under_the_shared_key(token: &str) {
        assert_eq!(
            counted_for_pretrusted(&[token]).await,
            vec![(TokenKey::Pretrusted, 1)]
        );
    }

    #[tokio::test]
    async fn adds_up_different_pretrusted_tokens_under_the_shared_key() {
        assert_eq!(
            counted_for_pretrusted(&["secret-one", "secret-two"]).await,
            vec![(TokenKey::Pretrusted, 2)]
        );
    }

    #[test]
    fn the_shared_pretrusted_key_shows_as_v1_trusted() {
        let key = TokenKey::Pretrusted;

        for shown in [format!("{key}"), format!("{key:?}")] {
            assert_eq!(shown, "v1:trusted");
        }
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
