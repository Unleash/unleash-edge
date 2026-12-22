use super::{BillableRequest, RequestCounts, SealedWindow, TokenKey};
use serde::Serialize;
use std::collections::BTreeMap;
use ulid::Ulid;
use unleash_edge_types::metrics::instance_data::Hosting;

pub(super) struct Reporter {
    edge_id: Ulid,
    origin: Hosting,
    next_seq: u64,
}

impl Reporter {
    pub(super) fn new(edge_id: Ulid, origin: Hosting) -> Self {
        Reporter {
            edge_id,
            origin,
            next_seq: 0,
        }
    }

    pub(super) fn report(&mut self, window: SealedWindow) -> Report {
        let seq = self.next_seq;
        self.next_seq += 1;
        Report {
            edge_id: self.edge_id,
            seq,
            period: window.period.epoch_ms(),
            origin: self.origin,
            tokens: window
                .counts
                .into_iter()
                .map(|(token, requests)| (token, TokenCounts::from(requests)))
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    pub(super) edge_id: Ulid,
    pub(super) seq: u64,
    period: [u64; 2],
    origin: Hosting,
    tokens: BTreeMap<TokenKey, TokenCounts>,
}

#[derive(Serialize)]
pub(super) struct UsageReports<'a> {
    reports: Vec<ReportEnvelope<'a>>,
}

#[derive(Serialize)]
struct ReportEnvelope<'a> {
    report: &'a Report,
    via: Vec<Ulid>,
}

impl<'a> From<&'a Report> for UsageReports<'a> {
    fn from(report: &'a Report) -> Self {
        UsageReports {
            reports: vec![ReportEnvelope {
                report,
                via: Vec::new(),
            }],
        }
    }
}

#[derive(Default, Serialize)]
struct TokenCounts {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    features: BTreeMap<u64, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    metrics: BTreeMap<u64, u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frontend: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    streaming: Option<StreamingCounts>,
}

impl From<RequestCounts> for TokenCounts {
    fn from(requests: RequestCounts) -> Self {
        let mut counts = TokenCounts::default();
        for (request, count) in requests {
            let count = count.into_inner();
            match request {
                BillableRequest::Features(bucket) => {
                    counts.features.insert(bucket.start_ms(), count);
                }
                BillableRequest::Metrics(bucket) => {
                    counts.metrics.insert(bucket.start_ms(), count);
                }
                BillableRequest::Frontend => counts.frontend = Some(count),
                BillableRequest::StreamingConnection => {
                    counts.streaming = Some(StreamingCounts { connections: count })
                }
            }
        }
        counts
    }
}

#[derive(Serialize)]
struct StreamingCounts {
    connections: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::middleware::usage::tests::{SELECTOR, V1_TOKEN, edge_id, sealed_between};
    use crate::middleware::usage::{IntervalBucket, OpenWindow};
    use serde_json::json;

    fn count_times(window: &OpenWindow, token: &TokenKey, request: BillableRequest, times: u64) {
        for _ in 0..times {
            window.count(token, request);
        }
    }

    #[test]
    fn reports_a_sealed_window_in_the_wire_shape() {
        let window = OpenWindow::default();
        let v1 = TokenKey::V1(V1_TOKEN.into());
        let v2 = TokenKey::V2(SELECTOR.into());
        count_times(
            &window,
            &v2,
            BillableRequest::Features(IntervalBucket(0)),
            4,
        );
        count_times(
            &window,
            &v2,
            BillableRequest::Features(IntervalBucket(45_000)),
            2,
        );
        count_times(&window, &v2, BillableRequest::Metrics(IntervalBucket(0)), 3);
        count_times(&window, &v2, BillableRequest::Frontend, 5);
        count_times(&window, &v2, BillableRequest::StreamingConnection, 1);
        count_times(&window, &v1, BillableRequest::Frontend, 6);
        count_times(&window, &TokenKey::Pretrusted, BillableRequest::Frontend, 7);

        let report = Reporter::new(edge_id(), Hosting::SelfHosted).report(sealed_between(
            1_764_064_800_000,
            1_764_064_860_000,
            window,
        ));

        assert_eq!(
            serde_json::to_value(&report).expect("a report serializes"),
            json!({
                "edgeId": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                "seq": 0,
                "period": [1_764_064_800_000_u64, 1_764_064_860_000_u64],
                "origin": "self-hosted",
                "tokens": {
                    "v2:Q2hhbmdlTWVQbGVhc2VYWQ": {
                        "features": { "0": 4, "45000": 2 },
                        "metrics": { "0": 3 },
                        "frontend": 5,
                        "streaming": { "connections": 1 }
                    },
                    "v1:aproject:development.5c806b5320c88cf27e81f3e9b97dab298a77d5879316e3c2d806206b": {
                        "frontend": 6
                    },
                    "v1:trusted": {
                        "frontend": 7
                    }
                }
            })
        );
    }

    #[test]
    fn wraps_a_report_in_the_request_body_shape() {
        let report = Reporter::new(edge_id(), Hosting::SelfHosted).report(sealed_between(
            0,
            60_000,
            OpenWindow::default(),
        ));

        assert_eq!(
            serde_json::to_value(UsageReports::from(&report)).expect("usage reports serialize"),
            json!({
                "reports": [{
                    "report": {
                        "edgeId": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                        "seq": 0,
                        "period": [0, 60_000],
                        "origin": "self-hosted",
                        "tokens": {}
                    },
                    "via": []
                }]
            })
        );
    }

    #[test]
    fn reports_an_empty_window_with_no_tokens() {
        let report = Reporter::new(edge_id(), Hosting::SelfHosted).report(sealed_between(
            0,
            60_000,
            OpenWindow::default(),
        ));

        assert_eq!(
            serde_json::to_value(&report).expect("a report serializes")["tokens"],
            json!({})
        );
    }
}
