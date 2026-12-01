use http::HeaderMap;
use std::{
    num::NonZeroU32,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tracing::{info, warn};
use unleash_types::client_features::Context;

use crate::{
    EnricherError, WorkerPool,
    metrics::{record_enrichment, record_error, record_timeout},
    serializable_header::SerializableHeaders,
};

#[derive(Clone)]
pub struct ContextEnricher {
    worker_pool: Option<Arc<WorkerPool>>,
    fail_on_error: bool,
}

impl ContextEnricher {
    pub fn disabled() -> Self {
        Self {
            worker_pool: None,
            fail_on_error: false,
        }
    }

    pub async fn start(
        worker_count: NonZeroU32,
        script_path: PathBuf,
        fail_on_error: bool,
    ) -> Result<Self, EnricherError> {
        Ok(Self {
            worker_pool: Some(Arc::new(
                WorkerPool::start(worker_count, script_path).await?,
            )),
            fail_on_error,
        })
    }

    pub async fn try_enrich(
        &self,
        context: &Context,
        headers: &HeaderMap,
        timeout: Duration,
    ) -> Result<Option<Context>, String> {
        let Some(worker_pool) = self.worker_pool.as_ref() else {
            return Ok(None);
        };
        let start = Instant::now();

        match worker_pool
            .request_enrichment(context, SerializableHeaders(headers), timeout)
            .await
        {
            Ok(enriched_context) => {
                record_enrichment(start.elapsed());
                Ok(Some(enriched_context))
            }
            Err(error) => {
                match &error {
                    EnricherError::Timeout(message) => {
                        record_timeout(start.elapsed());
                        info!(
                            "Context enrichment timed out, falling back to original context: {message}"
                        );
                    }
                    _ => {
                        record_error(start.elapsed());
                        warn!(
                            "Failed to enrich frontend context, falling back to original context: {error}"
                        );
                    }
                }
                if self.fail_on_error {
                    Err(error.to_string())
                } else {
                    Ok(None)
                }
            }
        }
    }
}
