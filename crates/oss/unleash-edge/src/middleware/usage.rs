use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;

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
