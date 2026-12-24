use super::{BillableRequest, RequestCounts, SealedWindow, TokenKey};
use serde::{Serialize, Serializer};
use serde_json::value::{RawValue, to_raw_value};
use std::collections::BTreeMap;
use std::mem;
use ulid::Ulid;
use unleash_edge_types::metrics::instance_data::Hosting;

const MAX_BODY_BYTES: usize = 90 * 1024;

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

    pub(super) fn build_reports(&mut self, window: SealedWindow) -> Vec<Report> {
        let period = window.period.epoch_ms();
        let mut full_reports = Vec::new();
        let mut report = self.start_report(period);
        let mut body_bytes = report.body_bytes();

        for (token, requests) in window.counts {
            let counts = TokenCounts::from(requests);
            let entry_bytes = json_bytes(&token) + ":".len() + json_bytes(&counts) + ",".len();
            if body_bytes + entry_bytes > MAX_BODY_BYTES && !report.tokens.is_empty() {
                full_reports.push(mem::replace(&mut report, self.start_report(period)));
                body_bytes = report.body_bytes();
            }
            report.tokens.insert(token, counts);
            body_bytes += entry_bytes;
        }

        full_reports.push(report);
        full_reports
    }

    fn start_report(&mut self, period: [u64; 2]) -> Report {
        let seq = self.next_seq;
        self.next_seq += 1;
        Report {
            edge_id: self.edge_id,
            seq,
            period,
            origin: self.origin,
            tokens: BTreeMap::new(),
        }
    }
}

fn json_bytes(value: &impl Serialize) -> usize {
    serde_json::to_vec(value).map_or(0, |json| json.len())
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

impl Report {
    fn body_bytes(&self) -> usize {
        json_bytes(&UsageReports::from(self))
    }
}

pub(super) struct QueuedReport {
    pub(super) edge_id: Ulid,
    pub(super) seq: u64,
    pub(super) period: [u64; 2],
    json: Box<RawValue>,
}

impl QueuedReport {
    pub(super) fn bytes(&self) -> usize {
        self.json.get().len()
    }
}

impl TryFrom<Report> for QueuedReport {
    type Error = serde_json::Error;

    fn try_from(report: Report) -> Result<Self, Self::Error> {
        Ok(QueuedReport {
            edge_id: report.edge_id,
            seq: report.seq,
            period: report.period,
            json: to_raw_value(&report)?,
        })
    }
}

impl Serialize for QueuedReport {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.json.serialize(serializer)
    }
}

#[derive(Serialize)]
pub(super) struct UsageReports<'a, R> {
    reports: Vec<ReportEnvelope<'a, R>>,
}

#[derive(Serialize)]
struct ReportEnvelope<'a, R> {
    report: &'a R,
    via: Vec<Ulid>,
}

impl<'a, R> From<&'a R> for UsageReports<'a, R> {
    fn from(report: &'a R) -> Self {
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

    fn only_report(window: SealedWindow) -> Report {
        let mut reports = Reporter::new(edge_id(), Hosting::SelfHosted).build_reports(window);
        assert_eq!(reports.len(), 1);
        reports.remove(0)
    }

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

        let report = only_report(sealed_between(1_764_064_800_000, 1_764_064_860_000, window));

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
        let report = only_report(sealed_between(0, 60_000, OpenWindow::default()));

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
    fn a_queued_report_is_sent_as_the_same_json_as_the_report_it_came_from() {
        let window = OpenWindow::default();
        window.count(
            &TokenKey::V1(V1_TOKEN.into()),
            BillableRequest::Features(IntervalBucket(0)),
        );
        window.count(&TokenKey::V2(SELECTOR.into()), BillableRequest::Frontend);
        let report = only_report(sealed_between(0, 60_000, window));
        let body_of_report =
            serde_json::to_string(&UsageReports::from(&report)).expect("usage reports serialize");

        let queued = QueuedReport::try_from(report).expect("a report serializes");

        assert_eq!(
            serde_json::to_string(&UsageReports::from(&queued)).expect("usage reports serialize"),
            body_of_report
        );
    }

    #[test]
    fn reports_an_empty_window_with_no_tokens() {
        let report = only_report(sealed_between(0, 60_000, OpenWindow::default()));

        assert_eq!(
            serde_json::to_value(&report).expect("a report serializes")["tokens"],
            json!({})
        );
    }

    const BIG_WINDOW_TOKENS: u64 = 2_000;

    fn numbered_token(number: u64) -> TokenKey {
        TokenKey::V1(format!("default:development.{number:064}"))
    }

    fn requests_from(number: u64) -> u64 {
        number % 5 + 1
    }

    fn big_window() -> SealedWindow {
        let window = OpenWindow::default();
        for number in 0..BIG_WINDOW_TOKENS {
            count_times(
                &window,
                &numbered_token(number),
                BillableRequest::Frontend,
                requests_from(number),
            );
        }
        sealed_between(0, 60_000, window)
    }

    fn reports_of_big_window() -> Vec<Report> {
        Reporter::new(edge_id(), Hosting::SelfHosted).build_reports(big_window())
    }

    fn sent_body_bytes(report: &Report) -> usize {
        serde_json::to_string(&UsageReports::from(report))
            .expect("usage reports serialize")
            .len()
    }

    #[test]
    fn splits_a_big_window_into_reports_that_fit_the_limit() {
        let reports = reports_of_big_window();

        assert!(reports.len() > 1);
        for report in &reports {
            assert!(sent_body_bytes(report) <= 90 * 1024);
        }
    }

    #[test]
    fn fills_every_report_but_the_last() {
        let reports = reports_of_big_window();
        let entry_bytes = format!(r#""v1:default:development.{:064}":{{"frontend":1}},"#, 0).len();

        let (_, full_reports) = reports.split_last().expect("at least one report");
        for report in full_reports {
            assert!(sent_body_bytes(report) + entry_bytes >= 90 * 1024);
        }
    }

    #[test]
    fn puts_every_token_in_exactly_one_report_with_all_its_counts() {
        let mut reported: Vec<(TokenKey, Option<u64>)> = reports_of_big_window()
            .into_iter()
            .flat_map(|report| report.tokens)
            .map(|(token, counts)| (token, counts.frontend))
            .collect();
        reported.sort();

        let counted: Vec<(TokenKey, Option<u64>)> = (0..BIG_WINDOW_TOKENS)
            .map(|number| (numbered_token(number), Some(requests_from(number))))
            .collect();
        assert_eq!(reported, counted);
    }

    #[test]
    fn numbers_the_reports_of_a_window_in_a_row_with_the_same_period() {
        let mut reporter = Reporter::new(edge_id(), Hosting::SelfHosted);
        let big = reporter.build_reports(big_window());
        let next = reporter.build_reports(sealed_between(60_000, 120_000, OpenWindow::default()));

        let numbered: Vec<(u64, [u64; 2])> = big
            .iter()
            .chain(&next)
            .map(|report| (report.seq, report.period))
            .collect();
        let expected: Vec<(u64, [u64; 2])> = (0..)
            .zip(big.iter().map(|_| [0, 60_000]).chain([[60_000, 120_000]]))
            .collect();
        assert_eq!(numbered, expected);
    }

    #[test]
    fn gives_a_token_over_the_limit_a_report_of_its_own() {
        let window = OpenWindow::default();
        let too_big = numbered_token(0);
        for bucket in 0..20_000 {
            window.count(&too_big, BillableRequest::Features(IntervalBucket(bucket)));
        }
        window.count(&numbered_token(1), BillableRequest::Frontend);

        let reports = Reporter::new(edge_id(), Hosting::SelfHosted)
            .build_reports(sealed_between(0, 60_000, window));

        let tokens_per_report: Vec<usize> =
            reports.iter().map(|report| report.tokens.len()).collect();
        assert_eq!(tokens_per_report, vec![1, 1]);
    }
}
