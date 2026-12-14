use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::StatusCode;

#[derive(Debug, PartialEq)]
pub enum RequestBilling {
    Billable(BillableRequest),
    NonBillable,
}

#[derive(Debug, PartialEq)]
pub enum BillableRequest {
    Features,
    Metrics,
    Frontend,
    StreamingConnection,
}

impl RequestBilling {
    pub fn classify(path: &str, status: StatusCode) -> Self {
        match BillableRequest::for_path(path) {
            Some(request) if request.bills_with(status) => RequestBilling::Billable(request),
            _ => RequestBilling::NonBillable,
        }
    }
}

impl BillableRequest {
    fn for_path(path: &str) -> Option<Self> {
        let path = path
            .strip_prefix("/api")
            .filter(|rest| rest.starts_with('/'))
            .unwrap_or(path);
        let mut segments = path.split('/').skip(1);

        match (segments.next(), segments.next(), segments.next()) {
            (Some("client"), Some("features"), _) | (Some("client"), Some("delta"), None) => {
                Some(BillableRequest::Features)
            }
            (Some("client"), Some("metrics"), None) => Some(BillableRequest::Metrics),
            (Some("client"), Some("streaming"), None) => Some(BillableRequest::StreamingConnection),
            (Some("frontend" | "proxy"), _, _) => Some(BillableRequest::Frontend),
            _ => None,
        }
    }

    fn bills_with(&self, status: StatusCode) -> bool {
        match self {
            BillableRequest::Features | BillableRequest::Frontend => {
                status.is_success() || status == StatusCode::NOT_MODIFIED
            }
            BillableRequest::Metrics | BillableRequest::StreamingConnection => status.is_success(),
        }
    }
}

pub async fn count_billable_requests(req: Request, next: Next) -> Response {
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::Router;
    use axum::http::StatusCode;
    use axum::middleware::from_fn;
    use axum::routing::get;
    use axum_test::TestServer;
    use test_case::test_case;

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
            RequestBilling::classify(path, status),
            RequestBilling::Billable(BillableRequest::Features)
        );
    }

    #[test_case("/api/client/metrics", StatusCode::OK)]
    #[test_case("/client/metrics", StatusCode::OK)]
    #[test_case("/api/client/metrics", StatusCode::ACCEPTED)]
    #[test_case("/client/metrics", StatusCode::ACCEPTED)]
    fn metrics_requests_are_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, status),
            RequestBilling::Billable(BillableRequest::Metrics)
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
            RequestBilling::classify(path, status),
            RequestBilling::Billable(BillableRequest::Frontend)
        );
    }

    #[test_case("/api/client/streaming", StatusCode::OK)]
    #[test_case("/client/streaming", StatusCode::OK)]
    fn streaming_connections_are_billable(path: &str, status: StatusCode) {
        assert_eq!(
            RequestBilling::classify(path, status),
            RequestBilling::Billable(BillableRequest::StreamingConnection)
        );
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
            RequestBilling::classify(path, status),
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
            RequestBilling::classify(path, status),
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
