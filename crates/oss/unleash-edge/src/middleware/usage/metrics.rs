use super::BillableRequest;
use prometheus::{Gauge, IntCounterVec, register_gauge, register_int_counter_vec};
use std::sync::LazyLock;

const ENDPOINT_LABEL: &str = "endpoint";
const RESULT_LABEL: &str = "result";

static BILLABLE_REQUESTS: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "billable_requests_total",
        "Number of billable SDK requests this Edge served, by whether it could count them for a token",
        &[ENDPOINT_LABEL, RESULT_LABEL]
    )
    .expect("failed to register billable_requests_total")
});

static HANDED_OVER_UNTIL: LazyLock<Gauge> = LazyLock::new(|| {
    register_gauge!(
        "billable_requests_handed_over_until_timestamp_seconds",
        "Unix time up to which upstream has stored the billable requests this Edge counted, except those in dropped usage reports"
    )
    .expect("failed to register billable_requests_handed_over_until_timestamp_seconds")
});

pub(super) enum CountResult {
    Counted,
    NoToken,
}

pub(super) fn observe_billable_request(request: BillableRequest, result: CountResult) {
    let endpoint = match request {
        BillableRequest::Features(_) => "features",
        BillableRequest::Metrics(_) => "metrics",
        BillableRequest::Frontend => "frontend",
        BillableRequest::StreamingConnection => "streaming",
    };
    let result = match result {
        CountResult::Counted => "counted",
        CountResult::NoToken => "no_token",
    };
    BILLABLE_REQUESTS
        .with_label_values(&[endpoint, result])
        .inc();
}

pub(super) fn observe_handed_over_until(epoch_ms: u64) {
    HANDED_OVER_UNTIL.set(epoch_ms as f64 / 1000.0);
}
