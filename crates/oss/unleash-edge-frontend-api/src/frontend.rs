use crate::client_ip::ClientIp;
use crate::querystring_extractor::QsQueryCfg;
use crate::{all_features, enabled_features};
use axum::body::Body;
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderMap, Response, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use ipnet::IpNet;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use tracing::instrument;
use unleash_edge_appstate::edge_token_extractor::{AuthState, AuthToken};
use unleash_edge_appstate::{AppState, ContextEnricher};
use unleash_edge_feature_cache::FeatureCache;
use unleash_edge_types::errors::EdgeError;
use unleash_edge_types::metrics::MetricsCache;
use unleash_edge_types::tokens::{EdgeToken, cache_key};
use unleash_edge_types::{EdgeJsonResult, EdgeResult, EngineCache, TokenCache};
use unleash_types::client_features::Context;
use unleash_types::client_metrics::{ClientApplication, ClientMetrics, ConnectVia};
use unleash_types::frontend::{EvaluatedToggle, EvaluatedVariant, FrontendResult};

const CONTEXT_ENRICHER_TIMEOUT: Duration = Duration::from_millis(250);

#[utoipa::path(
    get,
    path = "/frontend/all",
    context_path = "/api",
    summary = "Get all evaluated feature flags",
    description = "Returns all feature flags that the frontend token can access, evaluated against the given context, including flags that evaluate to disabled. Provide the context as query parameters. This endpoint is unavailable when Edge runs with `--disable-all-endpoint`.",
    responses(
(status = 200, description = "All feature flags available to the token, evaluated for the given context", body = FrontendResult),
(status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
    ),
    params(Context),
    security(
("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, client_ip, headers, context))]
pub async fn frontend_get_all_features(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    QsQueryCfg(context): QsQueryCfg<Context>,
) -> EdgeJsonResult<FrontendResult> {
    let context = try_enrich(&app_state, context, &headers).await?;
    all_features(app_state, edge_token, &context, client_ip)
}

#[utoipa::path(
    post,
    path = "/frontend/all",
    context_path = "/api",
    summary = "Get all evaluated feature flags using POST",
    description = "Returns all feature flags that the frontend token can access, evaluated against the given context, including flags that evaluate to disabled. Provide the context in the request body. This endpoint is unavailable when Edge runs with `--disable-all-endpoint`.",
    responses(
        (status = 200, description = "All feature flags available to the token, evaluated for the given context", body = FrontendResult),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
    ),
    request_body = Context,
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, client_ip, headers, context))]
pub async fn frontend_post_all_features(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    Json(context): Json<Context>,
) -> EdgeJsonResult<FrontendResult> {
    let context = try_enrich(&app_state, context, &headers).await?;
    all_features(app_state, edge_token, &context, client_ip)
}

#[utoipa::path(
    get,
    path = "/frontend",
    context_path = "/api",
    summary = "Get enabled feature flags",
    description = "Returns the feature flags that evaluate to enabled for the given context, with each flag's variant and impression data setting. Provide the context as query parameters, such as `userId` and `sessionId`. For custom context fields, use `properties[<name>]=<value>`.",
    responses(
        (status = 200, description = "The feature flags that evaluate to enabled for the given context", body = FrontendResult),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
    ),
    params(Context),
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, client_ip, headers, context))]
pub async fn frontend_get_enabled_features(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    QsQueryCfg(context): QsQueryCfg<Context>,
) -> EdgeJsonResult<FrontendResult> {
    let context = try_enrich(&app_state, context, &headers).await?;

    enabled_features(app_state, edge_token, &context, client_ip)
}

#[utoipa::path(
    post,
    path = "/frontend",
    context_path = "/api",
    summary = "Get enabled feature flags using POST",
    description = "Returns the feature flags that evaluate to enabled for the given context, with each flag's variant and impression data setting. Provide the context in the request body.",
    responses(
        (status = 200, description = "The feature flags that evaluate to enabled for the given context", body = FrontendResult),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
    ),
    request_body = Context,
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, client_ip, headers, context))]
pub async fn frontend_post_enabled_features(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    Json(context): Json<Context>,
) -> EdgeJsonResult<FrontendResult> {
    let context = try_enrich(&app_state, context, &headers).await?;
    enabled_features(app_state, edge_token, &context, client_ip)
}

#[utoipa::path(
    post,
    path = "/frontend/client/metrics",
    context_path = "/api",
    summary = "Register frontend usage metrics",
    description = "Accepts usage metrics from a frontend SDK. The metrics record how many times each flag evaluated to enabled and disabled in a time window, and how many times each variant was returned. Edge forwards the metrics to the upstream Unleash instance.",
    responses(
        (status = 202, description = "The metrics were accepted"),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
    ),
    request_body = ClientMetrics,
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, metrics))]
pub async fn frontend_post_metrics(
    app_state: State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    Json(metrics): Json<ClientMetrics>,
) -> impl IntoResponse {
    unleash_edge_metrics::client_metrics::register_client_metrics(
        edge_token,
        metrics,
        app_state.metrics_cache.clone(),
    );
    Response::builder()
        .status(StatusCode::ACCEPTED)
        .body(Body::empty())
        .unwrap()
}

#[utoipa::path(
    post,
    path = "/frontend/client/register",
    context_path = "/api",
    summary = "Register a frontend SDK",
    description = "Registers a frontend SDK instance with its application name, instance ID, and SDK version. Edge forwards the registration to the upstream Unleash instance, where it appears in the application overview.",
    responses(
        (status = 202, description = "The registration was accepted"),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint")
    ),
    request_body = ClientApplication,
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, client_application))]
pub async fn frontend_register_client(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    Json(client_application): Json<ClientApplication>,
) -> impl IntoResponse {
    unleash_edge_metrics::client_metrics::register_client_application(
        edge_token,
        &app_state.connect_via,
        client_application,
        app_state.metrics_cache.clone(),
    );
    Response::builder()
        .status(StatusCode::ACCEPTED)
        .body(Body::empty())
        .unwrap()
}

#[utoipa::path(
    get,
    path = "/frontend/features/{feature_name}",
    context_path = "/api",
    summary = "Get a single evaluated feature flag",
    description = "Returns the evaluated state of a single feature flag by name for the given context. Provide the context as query parameters. Returns `404` if the flag doesn't exist or the token can't access it.",
    params(
        ("feature_name" = String, Path, description = "The name of the feature flag"),
        Context
    ),
    responses(
        (status = 200, description = "The evaluated state of the feature flag", body = EvaluatedToggle),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint"),
        (status = 404, description = "The feature flag was not found")
    ),
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, feature_name, context, client_ip, headers))]
pub async fn frontend_get_feature(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    Path(feature_name): Path<String>,
    QsQueryCfg(context): QsQueryCfg<Context>,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
) -> EdgeJsonResult<EvaluatedToggle> {
    let context = try_enrich(&app_state, context, &headers).await?;
    evaluate_feature(
        &app_state.token_cache,
        &app_state.engine_cache,
        &edge_token,
        feature_name,
        context,
        client_ip,
    )
    .map(Json)
}

#[utoipa::path(
    post,
    path = "/frontend/features/{feature_name}",
    context_path = "/api",
    summary = "Get a single evaluated feature flag using POST",
    description = "Returns the evaluated state of a single feature flag by name for the given context. Provide the context in the request body. Returns `404` if the flag doesn't exist or the token can't access it.",
    params(
        ("feature_name" = String, Path, description = "The name of the feature flag")
    ),
    responses(
        (status = 200, description = "The evaluated state of the feature flag", body = EvaluatedToggle),
        (status = 403, description = "The token is missing, invalid, or not allowed to access this endpoint"),
        (status = 404, description = "The feature flag was not found")
    ),
    request_body = Context,
    security(
        ("Authorization" = [])
    )
)]
#[instrument(skip(app_state, edge_token, feature_name, context, client_ip, headers))]
pub async fn frontend_post_feature(
    State(app_state): State<FrontendState>,
    AuthToken(edge_token): AuthToken,
    Path(feature_name): Path<String>,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    Json(context): Json<Context>,
) -> EdgeJsonResult<EvaluatedToggle> {
    let context = try_enrich(&app_state, context, &headers).await?;
    evaluate_feature(
        &app_state.token_cache,
        &app_state.engine_cache,
        &edge_token,
        feature_name,
        context,
        client_ip,
    )
    .map(Json)
}

async fn try_enrich(
    app_state: &FrontendState,
    context: Context,
    headers: &HeaderMap,
) -> EdgeResult<Context> {
    Ok(app_state
        .context_enricher
        .try_enrich(&context, headers, CONTEXT_ENRICHER_TIMEOUT)
        .await
        .map_err(EdgeError::ContextEnrichmentFailed)?
        .unwrap_or(context))
}

#[instrument(skip(token_cache, engine_cache, edge_token, feature_name, incoming_context))]
fn evaluate_feature(
    token_cache: &TokenCache,
    engine_cache: &EngineCache,
    edge_token: &EdgeToken,
    feature_name: String,
    incoming_context: Context,
    ip: Option<IpAddr>,
) -> EdgeResult<EvaluatedToggle> {
    let context: Context = incoming_context.clone();
    let context_with_ip = if context.remote_address.is_none() {
        Context {
            remote_address: ip.map(|ip| ip.to_string()),
            ..context
        }
    } else {
        context
    };
    let validated_token = token_cache
        .get(&edge_token.token)
        .ok_or(EdgeError::EdgeTokenError)?
        .value()
        .clone();
    engine_cache
        .get(&cache_key(&validated_token))
        .and_then(|engine| engine.resolve(&feature_name, &context_with_ip, &None))
        .filter(|resolved_toggle| {
            validated_token.projects.contains(&"*".into())
                || validated_token.projects.contains(&resolved_toggle.project)
        })
        .map(|r| EvaluatedToggle {
            name: feature_name.clone(),
            enabled: r.enabled,
            variant: EvaluatedVariant {
                name: r.variant.name,
                enabled: r.variant.enabled,
                payload: r.variant.payload,
            },
            impression_data: r.impression_data,
            impressionData: r.impression_data,
        })
        .ok_or_else(|| EdgeError::FeatureNotFound(feature_name.clone()))
}

#[derive(Clone)]
pub struct FrontendState {
    pub token_cache: Arc<TokenCache>,
    pub features_cache: Arc<FeatureCache>,
    pub engine_cache: Arc<EngineCache>,
    pub metrics_cache: Arc<MetricsCache>,
    pub connect_via: ConnectVia,
    pub trust_proxy: bool,
    pub proxy_trusted_servers: Vec<IpNet>,
    pub context_enricher: ContextEnricher,
}

impl FromRef<AppState> for FrontendState {
    fn from_ref(app: &AppState) -> Self {
        Self {
            features_cache: app.features_cache.clone(),
            token_cache: app.token_cache.clone(),
            engine_cache: app.engine_cache.clone(),
            metrics_cache: app.metrics_cache.clone(),
            connect_via: app.connect_via.clone(),
            trust_proxy: app.trust_proxy,
            proxy_trusted_servers: app.proxy_trusted_servers.clone(),
            context_enricher: app.context_enricher.clone(),
        }
    }
}

pub(crate) fn frontend_router_for<S>(disable_all_endpoints: bool) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    FrontendState: FromRef<S>,
    AuthState: FromRef<S>,
{
    let mut common_router = Router::new()
        .route(
            "/frontend",
            get(frontend_get_enabled_features).post(frontend_post_enabled_features),
        )
        .route(
            "/frontend/features/{feature_name}",
            get(frontend_get_feature).post(frontend_post_feature),
        )
        .route("/frontend/client/metrics", post(frontend_post_metrics))
        .route("/frontend/client/register", post(frontend_register_client))
        .route(
            "/proxy",
            get(frontend_get_enabled_features).post(frontend_post_enabled_features),
        )
        .route("/proxy/client/metrics", post(frontend_post_metrics))
        .route("/proxy/client/register", post(frontend_register_client));
    if !disable_all_endpoints {
        common_router = common_router
            .route(
                "/frontend/all",
                get(frontend_get_all_features).post(frontend_post_all_features),
            )
            .route("/frontend/all/client/metrics", post(frontend_post_metrics))
            .route(
                "/frontend/all/client/register",
                post(frontend_register_client),
            )
            .route(
                "/proxy/all",
                get(frontend_get_all_features).post(frontend_post_all_features),
            )
            .route("/proxy/all/client/metrics", post(frontend_post_metrics))
            .route("/proxy/all/client/register", post(frontend_register_client));
    }
    common_router
}

pub fn router(disable_all_endpoints: bool) -> Router<AppState> {
    frontend_router_for::<AppState>(disable_all_endpoints)
}

#[cfg(test)]
mod tests {
    use axum::extract::FromRef;
    use axum::extract::connect_info::MockConnectInfo;
    use axum::http::StatusCode;
    use axum_test::TestServer;
    use ipnet::IpNet;
    use serde_json::json;
    use std::fs;
    use std::io::BufReader;
    use std::net::SocketAddr;
    use std::path::PathBuf;
    use std::str::FromStr;
    use std::sync::Arc;
    use unleash_edge_appstate::ContextEnricher;
    use unleash_edge_appstate::edge_token_extractor::AuthState;
    use unleash_edge_cli::AuthHeaders;
    use unleash_edge_feature_cache::FeatureCache;
    use unleash_edge_types::metrics::MetricsCache;
    use unleash_edge_types::tokens::{EdgeToken, cache_key};
    use unleash_edge_types::{EngineCache, TokenCache, TokenType, TokenValidationStatus};
    use unleash_types::client_features::{
        ClientFeature, ClientFeatures, Constraint, Operator, Strategy,
    };
    use unleash_types::client_metrics::ConnectVia;
    use unleash_types::frontend::FrontendResult;
    use unleash_yggdrasil::{EngineState, UpdateMessage};

    use crate::frontend::FrontendState;

    #[derive(Clone)]
    struct TestState {
        frontend: FrontendState,
        auth: AuthState,
    }

    impl FromRef<TestState> for AuthState {
        fn from_ref(s: &TestState) -> Self {
            s.auth.clone()
        }
    }

    impl FromRef<TestState> for FrontendState {
        fn from_ref(s: &TestState) -> Self {
            s.frontend.clone()
        }
    }

    impl TestState {
        fn from_caches(token_cache: Arc<TokenCache>, engine_cache: Arc<EngineCache>) -> Self {
            TestState {
                frontend: FrontendState {
                    token_cache,
                    engine_cache,
                    features_cache: Arc::new(FeatureCache::new(Default::default())),
                    metrics_cache: Arc::new(MetricsCache::default()),
                    connect_via: ConnectVia {
                        app_name: "unleash-edge".into(),
                        instance_id: "unleash-edge-test-server".into(),
                    },
                    trust_proxy: false,
                    proxy_trusted_servers: vec![],
                    context_enricher: ContextEnricher::disabled(),
                },
                auth: AuthState {
                    token_cache: Arc::new(TokenCache::new()),
                    auth_headers: AuthHeaders::default(),
                },
            }
        }

        fn from_caches_with_trust_proxy(
            token_cache: Arc<TokenCache>,
            engine_cache: Arc<EngineCache>,
        ) -> Self {
            let mut state = Self::from_caches(token_cache, engine_cache);
            state.frontend.trust_proxy = true;
            state
        }

        fn from_caches_with_trusted_proxy_server(
            token_cache: Arc<TokenCache>,
            engine_cache: Arc<EngineCache>,
            trusted_proxy: IpNet,
        ) -> Self {
            let mut state = Self::from_caches_with_trust_proxy(token_cache, engine_cache);
            state.frontend.proxy_trusted_servers = vec![trusted_proxy];
            state
        }
    }

    fn frontend_test_server(test_state: TestState, disable_all_endpoints: bool) -> TestServer {
        let router = super::frontend_router_for::<TestState>(disable_all_endpoints)
            .with_state(test_state)
            .into_make_service_with_connect_info::<SocketAddr>();
        TestServer::builder().http_transport().build(router)
    }

    fn frontend_test_server_with_ip(test_state: TestState, ip_addr: &str) -> TestServer {
        let fake_addr = SocketAddr::from_str(ip_addr).unwrap();
        let router = super::frontend_router_for::<TestState>(false)
            .with_state(test_state)
            .layer(MockConnectInfo(fake_addr));
        TestServer::builder().http_transport().build(router)
    }

    fn frontend_test_server_without_connect_info(test_state: TestState) -> TestServer {
        let router = super::frontend_router_for::<TestState>(false).with_state(test_state);
        TestServer::builder().http_transport().build(router)
    }

    #[tokio::test]
    async fn get_requests_to_enabled_endpoint_gets_only_enabled_features() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(
            client_features_with_one_enabled_toggle_and_one_disabled_toggle(),
        ));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .get("/frontend")
            .add_header("Authorization", frontend_token.token)
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let result = res.json::<FrontendResult>();
        assert_eq!(result.toggles.len(), 1);
        assert_eq!(result.toggles[0].name, "test");
    }

    #[tokio::test]
    async fn get_requests_to_all_endpoint_gets_all_features() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(
            client_features_with_one_enabled_toggle_and_one_disabled_toggle(),
        ));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, false);
        let res = server
            .get("/frontend/all")
            .add_header("Authorization", frontend_token.token)
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let result = res.json::<FrontendResult>();
        assert_eq!(result.toggles.len(), 2);
        assert!(result.toggles[0].enabled);
        assert!(!result.toggles[1].enabled);
    }

    #[tokio::test]
    async fn get_requests_parses_context_from_url() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(
            client_features_with_constraint_requiring_user_id_of_seven(),
        ));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .get("/frontend?userId=7")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let result = res.json::<FrontendResult>();
        assert_eq!(result.toggles.len(), 1);
        assert_eq!(result.toggles[0].name, "test");
        let wrong_user_response = server
            .get("/frontend?userId=152")
            .add_header("Authorization", frontend_token.token)
            .await;
        assert_eq!(wrong_user_response.status_code(), StatusCode::OK);
        let wrong_user_result = wrong_user_response.json::<FrontendResult>();
        assert!(wrong_user_result.toggles.is_empty());
    }

    #[tokio::test]
    async fn post_requests_parses_context_from_body() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(
            client_features_with_constraint_requiring_user_id_of_seven(),
        ));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .post("/frontend")
            .add_header("Authorization", frontend_token.token.clone())
            .json(&json!({
                "userId": 7
            }))
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let result = res.json::<FrontendResult>();
        assert_eq!(result.toggles.len(), 1);
        assert_eq!(result.toggles[0].name, "test");
        let wrong_user_response = server
            .post("/frontend")
            .add_header("Authorization", frontend_token.token)
            .json(&json!({
                "userId": 170
            }))
            .await;
        assert_eq!(wrong_user_response.status_code(), StatusCode::OK);
        let wrong_user_result = wrong_user_response.json::<FrontendResult>();
        assert!(wrong_user_result.toggles.is_empty());
    }

    #[tokio::test]
    async fn proxy_and_frontend_returns_same_response() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(
            client_features_with_one_enabled_toggle_and_one_disabled_toggle(),
        ));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let frontend_response = server
            .get("/frontend")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(frontend_response.status_code(), StatusCode::OK);
        let frontend_result = frontend_response.json::<FrontendResult>();
        let proxy_response = server
            .get("/proxy")
            .add_header("Authorization", frontend_token.token)
            .await;
        assert_eq!(proxy_response.status_code(), StatusCode::OK);
        let proxy_result = proxy_response.json::<FrontendResult>();
        assert!(frontend_result.toggles.iter().all(|frontend_toggle| {
            proxy_result.toggles.iter().any(|proxy_toggle| {
                frontend_toggle.enabled == proxy_toggle.enabled
                    && frontend_toggle.impression_data == proxy_toggle.impression_data
                    && frontend_toggle.name == proxy_toggle.name
            })
        }))
    }

    #[tokio::test]
    async fn can_get_single_feature_with_top_level_properties() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(
            client_features_with_constraint_requiring_test_property_to_be_42(),
        ));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .get("/frontend/features/test?test_property=42")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
    }

    #[tokio::test]
    async fn trying_to_evaluate_feature_you_do_not_have_access_to_will_give_not_found() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("dx:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/hostedexample.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .get("/frontend/features/variantsPerEnvironment")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(res.status_code(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn can_handle_custom_context_fields() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/with_custom_constraint.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .get("/frontend?properties[companyId]=bricks")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
        let res = server
            .get("/frontend?properties%5BcompanyId%5D=bricks")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
    }
    #[tokio::test]
    async fn can_handle_custom_context_fields_with_post() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/with_custom_constraint.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server(test_state, true);
        let res = server
            .post("/frontend")
            .add_header("Authorization", frontend_token.token.clone())
            .json(&json!({
                "properties": {
                    "companyId": "bricks"
                }
            }))
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
    }

    #[tokio::test]
    async fn will_evaluate_ip_strategy_from_middleware() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server_with_ip(test_state.clone(), "192.168.0.1:80");
        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
        assert_eq!(frontend_result.toggles[0].name, "ip_addr");
    }

    #[tokio::test]
    async fn trusts_x_forwarded_for_when_trust_proxy_is_enabled() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches_with_trust_proxy(token_cache, engine_cache);
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("X-Forwarded-For", "192.168.0.1, 217.0.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
        assert_eq!(frontend_result.toggles[0].name, "ip_addr");
    }

    #[tokio::test]
    async fn ignores_x_forwarded_for_when_trust_proxy_is_disabled() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("X-Forwarded-For", "192.168.0.1, 217.0.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert!(frontend_result.toggles.is_empty());
    }

    #[tokio::test]
    async fn trusts_forwarded_header_when_trust_proxy_is_enabled() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches_with_trust_proxy(token_cache, engine_cache);
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("Forwarded", "For=192.168.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
        assert_eq!(frontend_result.toggles[0].name, "ip_addr");
    }

    #[tokio::test]
    async fn trusts_forwarded_header_with_for_after_by_parameter() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches_with_trust_proxy(token_cache, engine_cache);
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("Forwarded", "by=10.0.0.1;for=192.168.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
        assert_eq!(frontend_result.toggles[0].name, "ip_addr");
    }

    #[tokio::test]
    async fn trusts_first_forwarded_element() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches_with_trust_proxy(token_cache, engine_cache);
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("Forwarded", "for=192.168.0.1;proto=https, for=10.0.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
        assert_eq!(frontend_result.toggles[0].name, "ip_addr");
    }

    #[tokio::test]
    async fn handles_missing_connect_info_without_failing_request() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches(token_cache, engine_cache);
        let server = frontend_test_server_without_connect_info(test_state);

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert!(frontend_result.toggles.is_empty());
    }

    #[tokio::test]
    async fn only_trusts_forwarded_headers_from_configured_proxy_servers() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches_with_trusted_proxy_server(
            token_cache,
            engine_cache,
            "10.0.0.0/24".parse().unwrap(),
        );
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("X-Forwarded-For", "192.168.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert_eq!(frontend_result.toggles.len(), 1);
    }

    #[tokio::test]
    async fn ignores_forwarded_headers_from_untrusted_proxy_servers() {
        let token_cache = Arc::new(TokenCache::new());
        let mut frontend_token =
            EdgeToken::from_str("*:development.abc123").expect("Failed to parse frontend token");
        frontend_token.token_type = Some(TokenType::Frontend);
        frontend_token.status = TokenValidationStatus::Validated;
        token_cache.insert(frontend_token.token.clone(), frontend_token.clone());
        let engine_state = EngineState::default();
        engine_state.take_state(UpdateMessage::FullResponse(features_from_disk(
            "../../../examples/ip_address_feature.json",
        )));
        let engine_cache = Arc::new(EngineCache::new());
        engine_cache.insert(cache_key(&frontend_token), engine_state);
        let test_state = TestState::from_caches_with_trusted_proxy_server(
            token_cache,
            engine_cache,
            "127.0.0.1/32".parse().unwrap(),
        );
        let server = frontend_test_server_with_ip(test_state, "10.0.0.1:80");

        let res = server
            .get("/frontend")
            .add_header("Content-Type", "application/json")
            .add_header("Authorization", frontend_token.token.clone())
            .add_header("X-Forwarded-For", "192.168.0.1")
            .await;

        assert_eq!(res.status_code(), StatusCode::OK);
        let frontend_result = res.json::<FrontendResult>();
        assert!(frontend_result.toggles.is_empty());
    }

    fn client_features_with_one_enabled_toggle_and_one_disabled_toggle() -> ClientFeatures {
        ClientFeatures {
            version: 1,
            features: vec![
                ClientFeature {
                    name: "test".into(),
                    enabled: true,
                    strategies: None,
                    ..ClientFeature::default()
                },
                ClientFeature {
                    name: "test2".into(),
                    enabled: false,
                    strategies: None,
                    ..ClientFeature::default()
                },
            ],
            segments: None,
            query: None,
            meta: None,
        }
    }
    fn client_features_with_constraint_requiring_user_id_of_seven() -> ClientFeatures {
        ClientFeatures {
            version: 1,
            features: vec![ClientFeature {
                name: "test".into(),
                enabled: true,
                strategies: Some(vec![Strategy {
                    name: "default".into(),
                    sort_order: None,
                    segments: None,
                    variants: None,
                    constraints: Some(vec![Constraint {
                        context_name: "userId".into(),
                        operator: Operator::In,
                        case_insensitive: false,
                        inverted: false,
                        values: Some(vec!["7".into()]),
                        value: None,
                    }]),
                    parameters: None,
                }]),
                ..ClientFeature::default()
            }],
            segments: None,
            query: None,
            meta: None,
        }
    }
    fn client_features_with_constraint_requiring_test_property_to_be_42() -> ClientFeatures {
        ClientFeatures {
            version: 1,
            features: vec![ClientFeature {
                name: "test".into(),
                enabled: true,
                strategies: Some(vec![Strategy {
                    name: "default".into(),
                    sort_order: None,
                    segments: None,
                    variants: None,
                    constraints: Some(vec![Constraint {
                        context_name: "test_property".into(),
                        operator: Operator::In,
                        case_insensitive: false,
                        inverted: false,
                        values: Some(vec!["42".into()]),
                        value: None,
                    }]),
                    parameters: None,
                }]),
                ..ClientFeature::default()
            }],
            segments: None,
            query: None,
            meta: None,
        }
    }
    fn features_from_disk(path: &str) -> ClientFeatures {
        let path = PathBuf::from(path);
        let file = fs::File::open(path).unwrap();
        let reader = BufReader::new(file);
        serde_json::from_reader(reader).unwrap()
    }

    #[cfg(feature = "enterprise")]
    mod context_enricher_tests {
        use super::*;
        use std::num::NonZeroU32;
        use std::process::Command;
        use tempfile::{NamedTempFile, TempPath};

        fn node_is_available() -> bool {
            Command::new("node")
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        }

        fn write_temp_enricher(source: &str) -> TempPath {
            let file =
                NamedTempFile::with_suffix(".cjs").expect("failed to create temp enricher file");
            let path = file.into_temp_path();
            fs::write(&path, source).expect("failed to write temp enricher script");
            path
        }

        async fn context_enricher_for(source: &str) -> ContextEnricher {
            context_enricher_with(source, false).await
        }

        async fn context_enricher_with(source: &str, fail_on_error: bool) -> ContextEnricher {
            let script = write_temp_enricher(source);
            ContextEnricher::start(
                NonZeroU32::new(1).expect("worker count should be non-zero"),
                script.to_path_buf(),
                fail_on_error,
            )
            .await
            .expect("failed to start context enricher")
        }

        async fn status_with_fail_on_error(source: &str) -> StatusCode {
            let token_cache = Arc::new(TokenCache::new());
            let mut frontend_token = EdgeToken::from_str("*:development.abc123")
                .expect("Failed to parse frontend token");
            frontend_token.token_type = Some(TokenType::Frontend);
            frontend_token.status = TokenValidationStatus::Validated;
            let engine_state = EngineState::default();
            engine_state.take_state(UpdateMessage::FullResponse(
                client_features_with_constraint_requiring_user_id_of_seven(),
            ));
            let engine_cache = Arc::new(EngineCache::new());
            engine_cache.insert(cache_key(&frontend_token), engine_state);
            let mut test_state = TestState::from_caches(token_cache, engine_cache);
            test_state.frontend.context_enricher = context_enricher_with(source, true).await;
            let server = frontend_test_server(test_state, true);

            server
                .get("/frontend?userId=7")
                .add_header("Authorization", frontend_token.token)
                .await
                .status_code()
        }

        #[tokio::test]
        async fn enrichment_error_fails_request_with_500_when_fail_on_error_is_set() {
            if !node_is_available() {
                return;
            }

            let status = status_with_fail_on_error(
                r#"
                module.exports = async () => {
                    throw new Error("enrichment failed");
                };
                "#,
            )
            .await;

            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        }

        #[tokio::test]
        async fn enrichment_timeout_fails_request_with_504_when_fail_on_error_is_set() {
            if !node_is_available() {
                return;
            }

            let status = status_with_fail_on_error(
                r#"
                module.exports = () => new Promise(() => {});
                "#,
            )
            .await;

            assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        }

        #[tokio::test]
        async fn frontend_requests_use_enriched_context_when_worker_pool_is_configured() {
            if !node_is_available() {
                return;
            }

            let token_cache = Arc::new(TokenCache::new());
            let mut frontend_token = EdgeToken::from_str("*:development.abc123")
                .expect("Failed to parse frontend token");
            frontend_token.token_type = Some(TokenType::Frontend);
            frontend_token.status = TokenValidationStatus::Validated;
            let engine_state = EngineState::default();
            engine_state.take_state(UpdateMessage::FullResponse(
                client_features_with_constraint_requiring_user_id_of_seven(),
            ));
            let engine_cache = Arc::new(EngineCache::new());
            engine_cache.insert(cache_key(&frontend_token), engine_state);
            let mut test_state = TestState::from_caches(token_cache, engine_cache);
            test_state.frontend.context_enricher = context_enricher_for(
                r#"
                module.exports = async (context, headers) => ({
                    ...context,
                    userId: headers["x-enricher-user"],
                });
                "#,
            )
            .await;
            let server = frontend_test_server(test_state, true);

            let res = server
                .get("/frontend")
                .add_header("Authorization", frontend_token.token)
                .add_header("x-enricher-user", "7")
                .await;

            assert_eq!(res.status_code(), StatusCode::OK);
            let result = res.json::<FrontendResult>();
            assert_eq!(result.toggles.len(), 1);
            assert_eq!(result.toggles[0].name, "test");
        }

        #[tokio::test]
        async fn frontend_requests_fall_back_to_original_context_when_enrichment_fails() {
            if !node_is_available() {
                return;
            }

            let token_cache = Arc::new(TokenCache::new());
            let mut frontend_token = EdgeToken::from_str("*:development.abc123")
                .expect("Failed to parse frontend token");
            frontend_token.token_type = Some(TokenType::Frontend);
            frontend_token.status = TokenValidationStatus::Validated;
            let engine_state = EngineState::default();
            engine_state.take_state(UpdateMessage::FullResponse(
                client_features_with_constraint_requiring_user_id_of_seven(),
            ));
            let engine_cache = Arc::new(EngineCache::new());
            engine_cache.insert(cache_key(&frontend_token), engine_state);
            let mut test_state = TestState::from_caches(token_cache, engine_cache);
            test_state.frontend.context_enricher = context_enricher_for(
                r#"
                module.exports = async () => {
                    throw new Error("enrichment failed");
                };
                "#,
            )
            .await;
            let server = frontend_test_server(test_state, true);

            let res = server
                .get("/frontend?userId=7")
                .add_header("Authorization", frontend_token.token)
                .await;

            assert_eq!(res.status_code(), StatusCode::OK);
            let result = res.json::<FrontendResult>();
            assert_eq!(result.toggles.len(), 1);
            assert_eq!(result.toggles[0].name, "test");
        }
    }
}
