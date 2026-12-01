use std::sync::Arc;

use axum::extract::{FromRef, State};
use axum::routing::post;
use axum::{Json, Router};
use tracing::instrument;
use unleash_edge_appstate::AppState;
use unleash_edge_auth::token_validator::TokenValidator;
use unleash_edge_types::errors::EdgeError;
use unleash_edge_types::tokens::{EdgeToken, TokenStrings, ValidatedTokens};
use unleash_edge_types::{
    DEFAULT_MAX_TOKENS_PER_VALIDATE, EdgeJsonResult, TokenCache, TokenValidationStatus,
};

#[derive(Clone)]
pub struct EdgeApiState {
    pub token_cache: Arc<TokenCache>,
    pub token_validator: Arc<Option<TokenValidator>>,
}

impl FromRef<AppState> for EdgeApiState {
    fn from_ref(app_state: &AppState) -> Self {
        EdgeApiState {
            token_cache: app_state.token_cache.clone(),
            token_validator: app_state.token_validator.clone(),
        }
    }
}

#[utoipa::path(
    post,
    path = "/edge/validate",
    summary = "Check which tokens are valid",
    description = "Accepts a list of tokens and returns the valid ones, along with their type and the projects and environment they have access to. Returns a 400 if too many tokens are sent in a single request.",
    responses(
        (status = 200, description = "Return valid tokens from list of tokens passed in to validate", body = ValidatedTokens),
        (status = 400, description = "Too many tokens in a single request")
    ),
    request_body = TokenStrings
)]
#[instrument(skip(app_state, tokens))]
async fn validate(
    app_state: State<EdgeApiState>,
    tokens: Json<TokenStrings>,
) -> EdgeJsonResult<ValidatedTokens> {
    // Without a validator (offline mode) tokens are only looked up in the local
    // cache, so the default limit applies.
    let max = app_state
        .token_validator
        .as_ref()
        .as_ref()
        .map_or(DEFAULT_MAX_TOKENS_PER_VALIDATE, |v| {
            v.limits.max_tokens_per_validate
        });
    if tokens.tokens.len() > max {
        return Err(EdgeError::TooManyTokens {
            max,
            received: tokens.tokens.len(),
        });
    }
    match *app_state.token_validator {
        Some(ref validator) => {
            let known_tokens = validator.register_tokens(tokens.tokens.clone()).await?;
            Ok(Json(ValidatedTokens {
                tokens: known_tokens
                    .into_iter()
                    .filter(|t| t.status == TokenValidationStatus::Validated)
                    .collect(),
            }))
        }
        None => {
            let tokens_to_check = tokens.tokens.clone();
            let valid_tokens: Vec<EdgeToken> = tokens_to_check
                .iter()
                .filter_map(|t| app_state.token_cache.get(t).map(|e| e.value().clone()))
                .map(|mut token| {
                    token.status = TokenValidationStatus::Validated;
                    token
                })
                .collect();
            Ok(Json(ValidatedTokens {
                tokens: valid_tokens,
            }))
        }
    }
}

pub fn edge_api_router_for<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    EdgeApiState: FromRef<S>,
{
    Router::new().route("/validate", post(validate))
}

pub fn router() -> Router<AppState> {
    edge_api_router_for::<AppState>()
}
