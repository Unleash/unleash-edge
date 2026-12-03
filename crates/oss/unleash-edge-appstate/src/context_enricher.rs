#[cfg(feature = "enterprise")]
pub use unleash_edge_context_enrichers::ContextEnricher;

#[cfg(not(feature = "enterprise"))]
mod disabled {
    use axum::http::{HeaderMap, StatusCode};
    use std::time::Duration;
    use unleash_types::client_features::Context;

    #[derive(Clone, Default)]
    pub struct ContextEnricher;

    impl ContextEnricher {
        pub fn disabled() -> Self {
            Self
        }

        pub async fn try_enrich(
            &self,
            _context: &Context,
            _: &HeaderMap,
            _: Duration,
        ) -> Result<Option<Context>, StatusCode> {
            Ok(None)
        }
    }
}

#[cfg(not(feature = "enterprise"))]
pub use disabled::ContextEnricher;
