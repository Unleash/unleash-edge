use crate::{CacheContainer, EdgeInfo, OTEL_INIT, SHOULD_DEFER_VALIDATION};
use chrono::{Duration, Utc};
use dashmap::DashMap;
use http::{HeaderMap, StatusCode};
use ipnet::IpNet;
use std::collections::HashSet;

use crate::middleware::usage::{CurrentWindow, create_usage_tasks};
#[cfg(feature = "enterprise")]
use std::collections::HashMap;
#[cfg(feature = "enterprise")]
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch::{Receiver, channel};
use tracing::{debug, error, info, warn};
use ulid::Ulid;
use unleash_edge_appstate::token_cache_observer::observe_tokens_in_background;
use unleash_edge_appstate::{AppState, ContextEnricher};
use unleash_edge_auth::token_validator::{
    TokenValidator, create_deferred_validation_task, create_revalidation_of_startup_tokens_task,
    create_revalidation_task,
};
use unleash_edge_cli::{
    AuthHeaders, EdgeArgs, LogFormat, OtelExporterProtocol, RedisArgs, RedisMode, S3Args,
};
use unleash_edge_delta::cache::{DeltaCache, DeltaHydrationEvent};
use unleash_edge_delta::cache_manager::{DeltaCacheManager, create_terminate_sse_connections_task};
use unleash_edge_feature_cache::FeatureCache;
use unleash_edge_feature_refresh::delta_refresh::{
    DELTA_CACHE_LIMIT, DeltaRefresher, start_streaming_delta_background_task,
};
use unleash_edge_feature_refresh::refresh_metrics::{
    HYDRATION_SOURCE, initialize_feature_refresh_metrics, observe_applied_state,
    observe_feature_state_warnings,
};
use unleash_edge_feature_refresh::{
    FeatureRefreshConfig, FeatureRefresher, HydratorType, start_refresh_features_background_task,
};
use unleash_edge_http_client::instance_data::{
    InstanceDataSending, create_once_off_send_instance_data, create_send_instance_data_task,
};
use unleash_edge_http_client::{ClientMetaInformation, UnleashClient};
use unleash_edge_metrics::metrics_pusher::{PrometheusWriteTaskArgs, create_prometheus_write_task};
use unleash_edge_metrics::send_unleash_metrics::{
    create_once_off_send_metrics, create_send_metrics_task,
};
use unleash_edge_persistence::file::FilePersister;
use unleash_edge_persistence::redis::RedisPersister;
#[cfg(feature = "s3-persistence")]
use unleash_edge_persistence::s3::s3_persister::S3Persister;
use unleash_edge_persistence::{
    EdgePersistence, create_once_off_persist, create_persist_data_task,
};
use unleash_edge_tracing::{TracingOpts, init_tracing_and_logging, shutdown_logging};
use unleash_edge_types::enterprise::{ApplicationLicenseState, LicenseState};
use unleash_edge_types::errors::EdgeError;
use unleash_edge_types::metrics::MetricsCache;
use unleash_edge_types::metrics::instance_data::{EdgeInstanceData, Hosting};
use unleash_edge_types::tokens::{EdgeToken, cache_key};
use unleash_edge_types::{
    BackgroundTask, EdgeResult, EngineCache, RefreshState, TokenCache, TokenLimits, TokenType,
    TokenValidationStatus,
};
use unleash_types::client_metrics::ConnectVia;
use unleash_yggdrasil::{EngineState, UpdateMessage};
use url::Url;

pub fn build_caches() -> CacheContainer {
    let token_cache: TokenCache = DashMap::default();
    let features_cache: FeatureCache = FeatureCache::new(DashMap::default());
    let delta_cache_manager = DeltaCacheManager::new();
    let engine_cache: EngineCache = DashMap::default();
    (
        Arc::new(token_cache),
        Arc::new(features_cache),
        Arc::new(delta_cache_manager),
        Arc::new(engine_cache),
    )
}

#[derive(Debug, Clone, Default)]
pub struct PersistenceArgs {
    pub s3: Option<S3Args>,
    pub redis: Option<RedisArgs>,
    pub backup_folder: Option<PathBuf>,
}

impl From<&EdgeArgs> for PersistenceArgs {
    fn from(value: &EdgeArgs) -> Self {
        Self {
            s3: value.s3.clone(),
            redis: value.redis.clone(),
            backup_folder: value.backup_folder.clone(),
        }
    }
}

async fn get_data_source(args: &PersistenceArgs) -> Option<Arc<dyn EdgePersistence>> {
    if let Some(redis_args) = args.redis.clone() {
        let mut filtered_redis_args = redis_args.clone();
        if filtered_redis_args.redis_password.is_some() {
            filtered_redis_args.redis_password = Some("[redacted]".to_string());
        }
        debug!("Configuring Redis persistence {filtered_redis_args:?}");
        let redis_persister = match redis_args.redis_mode {
            RedisMode::Single => redis_args.to_url().map(|url| {
                RedisPersister::new(&url, redis_args.read_timeout(), redis_args.write_timeout())
                    .expect("Failed to connect to redis")
            }),
            RedisMode::Cluster => redis_args.redis_url.clone().map(|urls| {
                RedisPersister::new_with_cluster(
                    urls,
                    redis_args.read_timeout(),
                    redis_args.write_timeout(),
                )
                .expect("Failed to connect to redis cluster")
            }),
        }
        .unwrap_or_else(|| {
            panic!(
                "Could not build a redis persister from redis_args {:?}",
                args.redis
            )
        });
        return Some(Arc::new(redis_persister));
    }
    #[cfg(feature = "s3-persistence")]
    if let Some(s3_args) = args.s3.clone() {
        let s3_persister = S3Persister::new_from_env(
            &s3_args
                .s3_bucket_name
                .clone()
                .expect("Clap is confused, there's no bucket name"),
            s3_args.s3_force_path_style,
        )
        .await;
        return Some(Arc::new(s3_persister));
    }

    if let Some(backup_folder) = args.backup_folder.clone() {
        debug!("Configuring file persistence {backup_folder:?}");
        let backup_client = FilePersister::new(&backup_folder);
        return Some(Arc::new(backup_client));
    }

    None
}

async fn hydrate_from_persistent_storage(
    cache: CacheContainer,
    storage: Arc<dyn EdgePersistence>,
    desired_envs: &HashSet<String>,
) {
    let (token_cache, features_cache, delta_cache, engine_cache) = cache;
    let tokens = storage.load_tokens().await.unwrap_or_else(|error| {
        warn!("Failed to load tokens from cache {error:?}");
        vec![]
    });
    let features = storage.load_features().await.unwrap_or_else(|error| {
        warn!("Failed to load features from cache {error:?}");
        Default::default()
    });
    for token in tokens {
        debug!("Hydrating tokens {token:?}");
        token_cache.insert(token.token.clone(), token);
    }

    let last_event_ids = storage.load_last_event_ids().await.unwrap_or_else(|error| {
        warn!("Failed to load last event ids from cache {error:?}");
        Default::default()
    });

    for (key, features) in features {
        if !desired_envs.is_empty() && !desired_envs.contains(&key) {
            continue;
        }
        // A cache key can be a raw token. Only use explicit environment metadata
        // as a metric label, including when an old backup has no matching token.
        let environment = token_cache.iter().find_map(|token| {
            (cache_key(token.value()) == key)
                .then(|| token.environment.clone())
                .flatten()
        });
        let environment = environment.as_deref().unwrap_or("*");
        initialize_feature_refresh_metrics(environment);
        debug!("Hydrating features for {key:?}");
        features_cache.insert(key.clone(), features);
        let features = features_cache.get(&key).expect("just restored features");
        let engine_state = EngineState::default();

        let warnings = engine_state.take_state(UpdateMessage::FullResponse(features.clone()));
        if let Some(warnings) = warnings {
            observe_feature_state_warnings(environment, HYDRATION_SOURCE, warnings.len());
            warn!("Failed to hydrate features for {key:?}: {warnings:?}");
        }
        engine_cache.insert(key.clone(), engine_state);
        observe_applied_state(environment, &features);

        if !features.features.is_empty() {
            delta_cache.insert_cache(
                key.as_str(),
                DeltaCache::new(
                    DeltaHydrationEvent {
                        event_id: *last_event_ids.get(&key).unwrap_or(&0),
                        features: features.features.clone(),
                        segments: features.segments.clone().unwrap_or_default(),
                    },
                    DELTA_CACHE_LIMIT,
                ),
            );
        } else {
            debug!(
                "Skipping delta cache hydration for {key:?} because persisted feature set is empty or missing a last event id"
            );
        }
    }
}

pub struct EdgeBuilderArgs {
    streaming: bool,
    delta: bool,
    upstream_url: Url,
    client_meta_information: ClientMetaInformation,
    edge_instance_data: Arc<EdgeInstanceData>,
    auth_headers: AuthHeaders,
    http_client: reqwest::Client,
    tokens: Vec<EdgeToken>,
    custom_client_headers: Vec<(String, String)>,
    persistence_args: PersistenceArgs,
    tx: Option<UnboundedSender<String>>,
    pretrusted_tokens: Option<Vec<(String, EdgeToken)>>,
    features_refresh_interval: Duration,
    token_limits: TokenLimits,
}

pub async fn build_edge(
    EdgeBuilderArgs {
        streaming,
        delta,
        upstream_url,
        client_meta_information,
        edge_instance_data,
        auth_headers,
        http_client,
        tokens,
        custom_client_headers,
        persistence_args,
        tx,
        pretrusted_tokens,
        features_refresh_interval,
        token_limits,
    }: EdgeBuilderArgs,
) -> EdgeResult<EdgeInfo> {
    let (token_cache, feature_cache, delta_cache, engine_cache) = build_caches();
    let persistence = get_data_source(&persistence_args).await;
    tokens.iter().for_each(|token| {
        if token.status == TokenValidationStatus::Validated {
            token_cache.insert(token.token.clone(), token.clone());
        }
    });
    let unleash_client = Arc::new(
        UnleashClient::from_url_with_backing_client(
            upstream_url,
            auth_headers
                .upstream_auth_header
                .clone()
                .unwrap_or("Authorization".to_string()),
            http_client,
            client_meta_information.clone(),
        )
        .with_custom_client_headers(custom_client_headers.clone()),
    );

    if let Some(token_pairs) = &pretrusted_tokens {
        for (token_string, trusted_token) in token_pairs {
            token_cache.insert(token_string.clone(), trusted_token.clone());
        }
    }

    let token_validator = TokenValidator::new_lazy(
        unleash_client.clone(),
        token_cache.clone(),
        persistence.clone(),
        tx,
    )
    .with_limits(token_limits);

    let feature_config =
        FeatureRefreshConfig::new(features_refresh_interval, client_meta_information.clone());

    let hydrator_type = load_hydrator(LoadHydratorArgs {
        unleash_client: unleash_client.clone(),
        feature_cache: feature_cache.clone(),
        delta_cache_manager: delta_cache.clone(),
        engine_cache: engine_cache.clone(),
        feature_config: &feature_config,
        client_meta_information: &client_meta_information,
        edge_instance_data: edge_instance_data.clone(),
        streaming,
        features_refresh_interval,
    });

    let _ = token_validator
        .register_tokens(tokens.clone().into_iter().map(|t| t.token).collect())
        .await;
    let desired_envs: HashSet<String> = tokens
        .iter()
        .filter_map(|f| f.environment.clone())
        .collect();
    if let Some(persistence) = persistence.clone() {
        hydrate_from_persistent_storage(
            (
                token_cache.clone(),
                feature_cache.clone(),
                delta_cache.clone(),
                engine_cache.clone(),
            ),
            persistence,
            &desired_envs,
        )
        .await;
    }
    if token_cache.is_empty() {
        error!("Edge was not able to validate any of the tokens configured at startup");
        return Err(EdgeError::NoTokens("No valid tokens provided on startup. At least one valid token must be specified at startup".into()));
    }
    enforce_single_backend_token_per_env(streaming, delta, tokens)?;
    for validated_token in token_cache
        .iter()
        .filter(|candidate| candidate.value().token_type == Some(TokenType::Backend))
        .filter(|candidate| {
            desired_envs.is_empty()
                || candidate
                    .environment
                    .as_ref()
                    .map(|e| desired_envs.contains(e))
                    .unwrap_or(false)
        })
    {
        hydrator_type
            .register_token_for_refresh(validated_token.clone(), None)
            .await;
        if let Some(env) = validated_token.environment.as_ref() {
            edge_instance_data.observe_api_key_refresh(
                env.clone(),
                validated_token.projects.clone(),
                feature_cache
                    .get(&cache_key(&validated_token))
                    .map(|f| f.value().clone())
                    .and_then(|features| features.meta.and_then(|meta| meta.revision_id))
                    .unwrap_or(0),
                Utc::now(),
            );
        }
    }
    hydrator_type.hydrate_new_tokens().await;
    if !desired_envs.is_empty() {
        token_cache.retain(|_, token| {
            token.token_type != Some(TokenType::Backend)
                || token
                    .environment
                    .as_ref()
                    .is_some_and(|environment| desired_envs.contains(environment))
        });
        feature_cache.keep_wanted_environments(&desired_envs);
        delta_cache.keep_wanted_environments(&desired_envs);
        engine_cache.retain(|e, _| desired_envs.contains(e));
    }
    Ok((
        (token_cache, feature_cache, delta_cache, engine_cache),
        Arc::new(token_validator),
        hydrator_type,
        persistence,
    ))
}

#[cfg(feature = "enterprise")]
fn enforce_single_backend_token_per_env(
    streaming: bool,
    delta: bool,
    tokens: Vec<EdgeToken>,
) -> EdgeResult<()> {
    if !(delta || streaming) {
        return Ok(());
    }

    let mut tokens_by_env: HashMap<String, Vec<EdgeToken>> = HashMap::new();
    for token in &tokens {
        if let Some(environment) = token.environment.clone() {
            tokens_by_env
                .entry(environment)
                .or_default()
                .push(token.clone());
        }
    }

    let mut offenders: Vec<(String, Vec<EdgeToken>)> = tokens_by_env
        .into_iter()
        .filter(|(_, tokens)| tokens.len() > 1)
        .collect();
    if offenders.is_empty() {
        return Ok(());
    }

    offenders.sort_by(|left, right| left.0.cmp(&right.0));

    let mut lines = Vec::new();
    lines.push("In DELTA/STREAMING mode, only one token per environment is allowed.".to_string());
    for (environment, tokens) in offenders {
        let mut projects: HashSet<String> = HashSet::new();
        for token in tokens {
            for project in token.projects.iter() {
                projects.insert(project.clone());
            }
        }
        let mut project_list: Vec<String> = projects.into_iter().collect();
        project_list.sort();
        let project_hint = if project_list.is_empty() || project_list.iter().any(|p| p == "*") {
            "*".to_string()
        } else {
            project_list.join(", ")
        };

        lines.push(format!(
            "Provide a single merged-scope token for {environment} covering projects: {project_hint} (or * if intended)."
        ));
    }

    Err(EdgeError::InvalidTokenConfig(lines.join("\n")))
}

#[cfg(not(feature = "enterprise"))]
fn enforce_single_backend_token_per_env(
    _streaming: bool,
    _delta: bool,
    _tokens: Vec<EdgeToken>,
) -> EdgeResult<()> {
    Ok(())
}
pub struct EdgeStateArgs {
    pub client_meta_information: ClientMetaInformation,
    pub instances_observed_for_app_context: Arc<RwLock<Vec<EdgeInstanceData>>>,
    pub auth_headers: AuthHeaders,
    pub http_client: reqwest::Client,
    pub hosting_type: Hosting,
    pub client_id: String,
    pub app_id: Ulid,
    pub otel_endpoint_url: Option<String>,
    pub otel_protocol: OtelExporterProtocol,
    pub log_format: LogFormat,
    pub upstream_url: Url,
    pub custom_client_headers: Vec<(String, String)>,
    pub tokens: Vec<EdgeToken>,
    pub base_path: String,
    pub http_deny_list: Option<Vec<IpNet>>,
    pub http_allow_list: Option<Vec<IpNet>>,
    pub trust_proxy: bool,
    pub proxy_trusted_servers: Vec<IpNet>,
    pub streaming: bool,
    pub delta: bool,
    pub persistence_args: PersistenceArgs,
    pub pretrusted_tokens: Option<Vec<(String, EdgeToken)>>,
    pub features_refresh_interval: Duration,
    pub metrics_interval_seconds: i64,
    pub token_revalidation_interval_seconds: u64,
    pub token_limits: TokenLimits,
    pub prometheus_remote_write_url: Option<String>,
    pub prometheus_push_interval: u64,
    pub prometheus_headers: HeaderMap,
    pub hostname: Option<String>,
    pub ec2_instance_id: Option<String>,
    pub context_enricher: ContextEnricherConfig,
    pub usage_window: Option<CurrentWindow>,
    pub usage_pending_max_bytes: usize,
}

#[derive(Debug, Clone, Default)]
pub enum ContextEnricherConfig {
    #[default]
    Disabled,
    #[cfg(feature = "enterprise")]
    Enabled {
        script_path: PathBuf,
        worker_count: NonZeroU32,
        fail_on_error: bool,
    },
}

impl From<&EdgeArgs> for ContextEnricherConfig {
    fn from(edge_args: &EdgeArgs) -> Self {
        #[cfg(feature = "enterprise")]
        {
            if let Some(script_path) = edge_args.context_enricher.context_enricher_script.clone() {
                return Self::Enabled {
                    script_path,
                    worker_count: edge_args
                        .context_enricher
                        .context_enricher_workers
                        .unwrap_or_else(|| NonZeroU32::new(1).unwrap()),
                    fail_on_error: edge_args.context_enricher.context_enricher_fail_on_error,
                };
            }
        }

        #[cfg(not(feature = "enterprise"))]
        let _ = edge_args;
        Self::Disabled
    }
}

impl From<&EdgeStateArgs> for TracingOpts {
    fn from(value: &EdgeStateArgs) -> Self {
        Self {
            otel_exporter_otlp_endpoint: value.otel_endpoint_url.clone(),
            client_id: value.client_id.clone(),
            app_id: value.app_id.to_string(),
            otel_exporter_protocol: value.otel_protocol.clone(),
            log_format: value.log_format.clone(),
        }
    }
}

pub async fn build_edge_state(
    args: EdgeStateArgs,
) -> EdgeResult<(AppState, Vec<BackgroundTask>, Vec<BackgroundTask>)> {
    let edge_instance_data = Arc::new(EdgeInstanceData::new(
        &args.client_meta_information.app_name,
        &args.app_id,
        Some(args.hosting_type),
    ));

    OTEL_INIT.get_or_init(|| {
        Arc::new(init_tracing_and_logging(TracingOpts::from(&args)).unwrap_or_default())
    });

    let unleash_client = Arc::new(
        UnleashClient::from_url_with_backing_client(
            args.upstream_url.clone(),
            args.auth_headers
                .upstream_auth_header
                .clone()
                .unwrap_or("Authorization".to_string()),
            args.http_client.clone(),
            args.client_meta_information.clone(),
        )
        .with_custom_client_headers(args.custom_client_headers.clone()),
    );

    let (deferred_validation_tx, deferred_validation_rx) = if *SHOULD_DEFER_VALIDATION {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };

    let (
        (token_cache, features_cache, delta_cache_manager, engine_cache),
        token_validator,
        hydrator_type,
        persistence,
    ) = build_edge(EdgeBuilderArgs {
        streaming: args.streaming,
        delta: args.delta,
        upstream_url: args.upstream_url.clone(),
        client_meta_information: args.client_meta_information.clone(),
        edge_instance_data: edge_instance_data.clone(),
        auth_headers: args.auth_headers.clone(),
        http_client: args.http_client.clone(),
        tokens: args.tokens.clone(),
        custom_client_headers: args.custom_client_headers.clone(),
        persistence_args: args.persistence_args,
        tx: deferred_validation_tx,
        pretrusted_tokens: args.pretrusted_tokens,
        features_refresh_interval: args.features_refresh_interval,
        token_limits: args.token_limits,
    })
    .await?;

    let found_tokens: Vec<EdgeToken> = token_cache
        .clone()
        .iter()
        .map(|t| t.value().clone())
        .collect();

    let license_state = ApplicationLicenseState::new(
        match resolve_license(
            &unleash_client,
            persistence.clone(),
            &found_tokens,
            &args.client_meta_information,
        )
        .await?
        {
            LicenseState::Valid => LicenseState::Valid,
            LicenseState::Expired => LicenseState::Expired,
            LicenseState::Invalid => Err(EdgeError::HeartbeatError(
                "License is invalid".into(),
                StatusCode::FORBIDDEN,
            ))?,
        },
    );

    let instance_data_sender: Arc<InstanceDataSending> = Arc::new(InstanceDataSending::from_args(
        args.auth_headers.clone(),
        args.upstream_url,
        &args.client_meta_information,
        args.custom_client_headers.clone(),
        args.base_path,
        args.http_client,
    )?);
    let metrics_cache = Arc::new(MetricsCache::default());
    let context_enricher = build_context_enricher(args.context_enricher).await?;

    let mut background_tasks = create_edge_mode_background_tasks(BackgroundTaskArgs {
        app_name: args.client_meta_information.app_name.clone(),
        client_id: args.client_id.clone(),
        client_meta_information: args.client_meta_information.clone(),
        deferred_validation_rx,
        edge_instance_data: edge_instance_data.clone(),
        feature_cache: features_cache.clone(),
        delta_cache_manager: delta_cache_manager.clone(),
        instance_data_sender: instance_data_sender.clone(),
        instances_observed_for_app_context: args.instances_observed_for_app_context.clone(),
        metrics_cache_clone: metrics_cache.clone(),
        persistence: persistence.clone(),
        refresher: hydrator_type.clone(),
        startup_tokens: args.tokens.clone(),
        token_cache: token_cache.clone(),
        unleash_client: unleash_client.clone(),
        validator: token_validator.clone(),
        license_state: license_state.clone(),

        metrics_interval_seconds: args.metrics_interval_seconds,
        token_revalidation_interval_seconds: args.token_revalidation_interval_seconds,
        tokens: args.tokens.clone(),
        prometheus_remote_write_url: args.prometheus_remote_write_url,
        prometheus_push_interval: args.prometheus_push_interval,
        prometheus_headers: args.prometheus_headers,
        custom_client_headers: args.custom_client_headers,
        hostname: args.hostname,
        ec2_instance_id: args.ec2_instance_id,
    });
    if let Some(usage_window) = args.usage_window {
        background_tasks.extend(create_usage_tasks(
            usage_window,
            args.app_id,
            args.hosting_type,
            unleash_client.clone(),
            token_cache.clone(),
            args.usage_pending_max_bytes,
        ));
    }
    let shutdown_args = ShutdownTaskArgs {
        delta_cache_manager: delta_cache_manager.clone(),
        edge_instance_data: edge_instance_data.clone(),
        feature_cache: features_cache.clone(),
        instance_data_sender: instance_data_sender.clone(),
        instances_observed_for_app_context: args.instances_observed_for_app_context.clone(),
        metrics_cache: metrics_cache.clone(),
        persistence: persistence.clone(),
        startup_tokens: args.tokens.clone(),
        token_cache: token_cache.clone(),
        unleash_client: unleash_client.clone(),
    };
    let shutdown_tasks = create_shutdown_tasks(shutdown_args);

    let app_state = AppState {
        token_cache,
        features_cache,
        engine_cache,
        hydrator: Some(hydrator_type),
        token_validator: Arc::new(Some(token_validator.as_ref().clone())),
        metrics_cache,
        delta_cache_manager: Some(delta_cache_manager),
        edge_instance_data,
        connected_instances: args.instances_observed_for_app_context.clone(),
        deny_list: args.http_deny_list.unwrap_or_default(),
        allow_list: args.http_allow_list.unwrap_or_default(),
        trust_proxy: args.trust_proxy,
        proxy_trusted_servers: args.proxy_trusted_servers,
        context_enricher,
        auth_headers: args.auth_headers.clone(),
        connect_via: ConnectVia {
            app_name: args.client_meta_information.app_name.clone(),
            instance_id: args.client_meta_information.instance_id.clone().to_string(),
        },
        license_state: license_state.clone(),
    };

    Ok((app_state, background_tasks, shutdown_tasks))
}

async fn build_context_enricher(
    config: ContextEnricherConfig,
) -> Result<ContextEnricher, EdgeError> {
    match config {
        ContextEnricherConfig::Disabled => Ok(ContextEnricher::disabled()),
        #[cfg(feature = "enterprise")]
        ContextEnricherConfig::Enabled {
            script_path,
            worker_count,
            fail_on_error,
        } => ContextEnricher::start(worker_count, script_path, fail_on_error)
            .await
            .map_err(|error| EdgeError::ContextEnricherError(error.to_string())),
    }
}

pub(crate) struct ShutdownTaskArgs {
    persistence: Option<Arc<dyn EdgePersistence>>,
    delta_cache_manager: Arc<DeltaCacheManager>,
    token_cache: Arc<TokenCache>,
    feature_cache: Arc<FeatureCache>,
    metrics_cache: Arc<MetricsCache>,
    startup_tokens: Vec<EdgeToken>,
    unleash_client: Arc<UnleashClient>,
    instance_data_sender: Arc<InstanceDataSending>,
    edge_instance_data: Arc<EdgeInstanceData>,
    instances_observed_for_app_context: Arc<RwLock<Vec<EdgeInstanceData>>>,
}

fn create_shutdown_tasks(
    ShutdownTaskArgs {
        persistence,
        delta_cache_manager,
        token_cache,
        feature_cache,
        metrics_cache,
        startup_tokens,
        unleash_client,
        instance_data_sender,
        edge_instance_data,
        instances_observed_for_app_context,
    }: ShutdownTaskArgs,
) -> Vec<BackgroundTask> {
    let mut tasks = vec![];

    if let Some(persistence) = persistence {
        tasks.push(create_once_off_persist(
            persistence,
            token_cache.clone(),
            feature_cache,
            delta_cache_manager.clone(),
        ));
    }

    tasks.push(create_once_off_send_metrics(
        metrics_cache,
        unleash_client,
        startup_tokens,
    ));

    tasks.push(create_once_off_send_instance_data(
        instance_data_sender.clone(),
        edge_instance_data.clone(),
        instances_observed_for_app_context.clone(),
        token_cache.clone(),
    ));

    tasks.push(create_terminate_sse_connections_task(
        delta_cache_manager.clone(),
    ));

    if let Some(otel) = OTEL_INIT.get() {
        tasks.push(shutdown_logging(otel.clone()));
    };

    tasks
}
pub(crate) struct BackgroundTaskArgs {
    app_name: String,
    client_id: String,
    client_meta_information: ClientMetaInformation,
    deferred_validation_rx: Option<tokio::sync::mpsc::UnboundedReceiver<String>>,
    edge_instance_data: Arc<EdgeInstanceData>,
    feature_cache: Arc<FeatureCache>,
    delta_cache_manager: Arc<DeltaCacheManager>,
    instance_data_sender: Arc<InstanceDataSending>,
    instances_observed_for_app_context: Arc<RwLock<Vec<EdgeInstanceData>>>,
    metrics_cache_clone: Arc<MetricsCache>,
    persistence: Option<Arc<dyn EdgePersistence>>,
    refresher: HydratorType,
    startup_tokens: Vec<EdgeToken>,
    token_cache: Arc<TokenCache>,
    unleash_client: Arc<UnleashClient>,
    validator: Arc<TokenValidator>,
    license_state: ApplicationLicenseState,
    metrics_interval_seconds: i64,
    token_revalidation_interval_seconds: u64,
    tokens: Vec<EdgeToken>,
    prometheus_remote_write_url: Option<String>,
    prometheus_push_interval: u64,
    prometheus_headers: HeaderMap,
    custom_client_headers: Vec<(String, String)>,
    hostname: Option<String>,
    ec2_instance_id: Option<String>,
}
fn create_edge_mode_background_tasks(
    BackgroundTaskArgs {
        app_name,
        client_id,
        client_meta_information,
        deferred_validation_rx,
        edge_instance_data,
        feature_cache,
        delta_cache_manager,
        instance_data_sender,
        instances_observed_for_app_context,
        metrics_cache_clone,
        startup_tokens,
        persistence,
        refresher,
        token_cache,
        unleash_client,
        validator,
        #[allow(unused_variables)] // license_state used in enterprise feature
        license_state,
        metrics_interval_seconds,
        token_revalidation_interval_seconds,
        tokens,
        prometheus_remote_write_url,
        prometheus_push_interval,
        prometheus_headers,
        custom_client_headers,
        hostname,
        ec2_instance_id,
    }: BackgroundTaskArgs,
) -> Vec<BackgroundTask> {
    #[allow(unused_variables)] // refresh_state_tx used in enterprise feature
    let (refresh_state_tx, refresh_state_rx) = channel(RefreshState::Running);

    let mut tasks: Vec<BackgroundTask> = vec![
        create_send_metrics_task(
            metrics_cache_clone.clone(),
            unleash_client.clone(),
            startup_tokens.clone(),
            metrics_interval_seconds,
        ),
        create_revalidation_task(&validator, token_revalidation_interval_seconds),
        create_revalidation_of_startup_tokens_task(
            &validator,
            tokens.clone().into_iter().map(|t| t.token).collect(),
            refresher.clone(),
        ),
        create_send_instance_data_task(
            instance_data_sender.clone(),
            edge_instance_data.clone(),
            instances_observed_for_app_context.clone(),
            token_cache.clone(),
        ),
        observe_tokens_in_background(
            edge_instance_data.app_name.clone(),
            edge_instance_data.identifier.clone(),
            validator.clone(),
        ),
    ];

    if let Some(url) = prometheus_remote_write_url {
        tasks.push(create_prometheus_write_task(PrometheusWriteTaskArgs {
            url,
            interval: prometheus_push_interval,
            app_name,
            client_id,
            instance_id: client_meta_information.instance_id.to_string(),
            headers: prometheus_headers.clone(),
            hostname,
            ec2_instance_id,
        }));
    }

    let hydration_task = match &refresher {
        HydratorType::Streaming(delta_refresher) => create_stream_task(
            custom_client_headers,
            client_meta_information.clone(),
            delta_refresher.clone(),
            refresh_state_rx,
        ),
        HydratorType::Polling(feature_refresher) => {
            create_poll_task(feature_refresher.clone(), refresh_state_rx)
        }
    };
    tasks.push(hydration_task);

    if let Some(persistence) = persistence.clone() {
        tasks.push(create_persist_data_task(
            persistence.clone(),
            token_cache.clone(),
            feature_cache.clone(),
            delta_cache_manager,
        ));
    } else {
        info!("No persistence configured, skipping persistence");
    }

    if let Some(rx) = deferred_validation_rx {
        tasks.push(create_deferred_validation_task(validator, rx));
    }

    #[cfg(feature = "enterprise")]
    {
        use unleash_edge_enterprise::create_enterprise_heartbeat_task;
        tasks.push(create_enterprise_heartbeat_task(
            unleash_client,
            token_cache.clone(),
            refresh_state_tx,
            client_meta_information.connection_id,
            license_state,
            persistence,
        ));
    }

    tasks
}

fn create_poll_task(
    feature_refresher: Arc<FeatureRefresher>,
    refresh_state_rx: Receiver<RefreshState>,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    info!("Starting polling background task");
    Box::pin(async move {
        start_refresh_features_background_task(feature_refresher, refresh_state_rx).await;
    })
}

fn create_stream_task(
    custom_client_headers: Vec<(String, String)>,
    client_meta_information: ClientMetaInformation,
    delta_refresher: Arc<DeltaRefresher>,
    refresh_state_rx: Receiver<RefreshState>,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    let custom_headers = custom_client_headers.clone();
    Box::pin(async move {
        let _ = start_streaming_delta_background_task(
            delta_refresher,
            client_meta_information,
            custom_headers,
            refresh_state_rx,
        )
        .await;
    })
}

struct LoadHydratorArgs<'a> {
    streaming: bool,
    unleash_client: Arc<UnleashClient>,
    feature_cache: Arc<FeatureCache>,
    delta_cache_manager: Arc<DeltaCacheManager>,
    engine_cache: Arc<EngineCache>,
    feature_config: &'a FeatureRefreshConfig,
    client_meta_information: &'a ClientMetaInformation,
    edge_instance_data: Arc<EdgeInstanceData>,
    features_refresh_interval: Duration,
}

#[cfg(feature = "enterprise")]
fn load_hydrator(
    LoadHydratorArgs {
        streaming,
        unleash_client,
        feature_cache,
        delta_cache_manager,
        engine_cache,
        feature_config,
        client_meta_information,
        edge_instance_data,
        features_refresh_interval,
    }: LoadHydratorArgs,
) -> HydratorType {
    if streaming {
        let delta_refresher = Arc::new(DeltaRefresher {
            unleash_client: unleash_client.clone(),
            tokens_to_refresh: Arc::new(Default::default()),
            delta_cache_manager: delta_cache_manager.clone(),
            features_cache: feature_cache.clone(),
            engine_cache: engine_cache.clone(),
            refresh_interval: features_refresh_interval,
            streaming: true,
            client_meta_information: client_meta_information.clone(),
            edge_instance_data: edge_instance_data.clone(),
        });

        HydratorType::Streaming(delta_refresher)
    } else {
        let feature_refresher = Arc::new(FeatureRefresher::new(
            unleash_client,
            feature_cache.clone(),
            delta_cache_manager.clone(),
            engine_cache.clone(),
            feature_config.clone(),
            edge_instance_data.clone(),
        ));

        HydratorType::Polling(feature_refresher)
    }
}

#[cfg(not(feature = "enterprise"))]
fn load_hydrator(
    #[allow(unused_variables)] LoadHydratorArgs {
        unleash_client,
        feature_cache,
        delta_cache_manager,
        engine_cache,
        feature_config,
        client_meta_information,
        edge_instance_data,
        streaming,
        features_refresh_interval,
    }: LoadHydratorArgs,
) -> HydratorType {
    let feature_refresher = Arc::new(FeatureRefresher::new(
        unleash_client,
        feature_cache.clone(),
        delta_cache_manager.clone(),
        engine_cache.clone(),
        feature_config.clone(),
        edge_instance_data.clone(),
    ));

    HydratorType::Polling(feature_refresher)
}

#[cfg(feature = "enterprise")]
pub async fn resolve_license(
    unleash_client: &UnleashClient,
    persistence: Option<Arc<dyn EdgePersistence>>,
    tokens: &[EdgeToken],
    client_meta_information: &ClientMetaInformation,
) -> Result<LicenseState, EdgeError> {
    debug!("Starting enterprise license check");
    // Only a validated backend token can authenticate the heartbeat. The caller passes the whole
    // token cache, which has no stable order and also holds pretrusted frontend tokens.
    let tokens: Vec<&EdgeToken> = tokens
        .iter()
        .filter(|token| {
            token.status == TokenValidationStatus::Validated
                && token.token_type == Some(TokenType::Backend)
        })
        .collect();
    if tokens.is_empty() {
        match persistence {
            Some(p) => p.load_license_state().await.map_err(|_| {
                EdgeError::HeartbeatError(
                    "No tokens available to check license and failed to load from persistence"
                        .into(),
                    StatusCode::SERVICE_UNAVAILABLE,
                )
            }),
            None => Err(EdgeError::HeartbeatError(
                "No tokens available to check license and no cached license found".into(),
                StatusCode::SERVICE_UNAVAILABLE,
            )),
        }
    } else {
        match unleash_client
            .send_heartbeat(
                tokens.first().unwrap(),
                &client_meta_information.instance_id,
            )
            .await
        {
            Ok(license) => {
                if let Some(persistence) = persistence {
                    let _ = persistence.save_license_state(&license).await;
                }
                Ok(license)
            }

            Err(_) => {
                if let Some(persistence) = persistence {
                    persistence.load_license_state().await.map_err(|_| {
                        EdgeError::HeartbeatError(
                            "Could not load license from either persistence or API".into(),
                            StatusCode::SERVICE_UNAVAILABLE,
                        )
                    })
                } else {
                    Err(EdgeError::HeartbeatError(
                        "Could not reach upstream API and no cached license found".into(),
                        StatusCode::SERVICE_UNAVAILABLE,
                    ))
                }
            }
        }
    }
}

#[cfg(not(feature = "enterprise"))]
pub async fn resolve_license(
    _unleash_client: &UnleashClient,
    _persistence: Option<Arc<dyn EdgePersistence>>,
    _startup_tokens: &[EdgeToken],
    _client_meta_information: &ClientMetaInformation,
) -> Result<LicenseState, EdgeError> {
    debug!("Running non enterprise Edge, skipping license check");
    Ok(LicenseState::Valid)
}

#[cfg(test)]
mod tests {
    use crate::edge_builder::{EdgeBuilderArgs, PersistenceArgs, build_caches, build_edge};
    use ahash::{HashMap, HashMapExt};
    use axum::Json;
    use axum::Router;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum_test::TestServer;
    use chrono::Duration;
    use std::env::temp_dir;
    use std::str::FromStr;
    use std::sync::{Arc, Mutex};
    use ulid::Ulid;
    use unleash_edge_cli::AuthHeaders;
    use unleash_edge_feature_refresh::refresh_metrics::{
        HYDRATION_SOURCE, feature_state_warnings_total,
    };
    use unleash_edge_http_client::ClientMetaInformation;
    use unleash_edge_persistence::EdgePersistence;
    use unleash_edge_persistence::file::FilePersister;
    use unleash_edge_types::TokenType;
    use unleash_edge_types::metrics::instance_data::{EdgeInstanceData, Hosting};
    use unleash_edge_types::tokens::EdgeToken;
    use unleash_types::client_features::{
        ClientFeature, ClientFeatures, Constraint, Operator, Segment, Strategy,
    };
    use unleash_yggdrasil::{EngineState, UpdateMessage};

    fn client_features_with_invalid_single_value_constraint() -> ClientFeatures {
        ClientFeatures {
            version: 1,
            features: vec![ClientFeature {
                name: "invalid-constraint-flag".to_string(),
                enabled: true,
                strategies: Some(vec![Strategy {
                    name: "default".to_string(),
                    parameters: None,
                    sort_order: None,
                    segments: None,
                    constraints: Some(vec![Constraint {
                        context_name: "userId".to_string(),
                        operator: Operator::NumEq,
                        case_insensitive: false,
                        inverted: false,
                        values: None,
                        value: None,
                    }]),
                    variants: None,
                }]),
                ..Default::default()
            }],
            segments: None,
            query: None,
            meta: None,
        }
    }

    #[tokio::test]
    async fn hydrates_delta_cache_from_persistent_feature_backup() {
        let key = "development".to_string();
        let feature = ClientFeature {
            name: "test-flag".to_string(),
            enabled: true,
            ..Default::default()
        };
        let segment = Segment {
            id: 7,
            constraints: vec![],
        };
        let features = ClientFeatures {
            features: vec![feature.clone()],
            version: 2,
            segments: Some(vec![segment.clone()]),
            query: None,
            meta: None,
        };

        let backup_folder = temp_dir().join(Ulid::generate().to_string());
        let persister = FilePersister::new(&backup_folder);
        persister
            .save_features(vec![(key.clone(), features.clone())])
            .await
            .unwrap();
        persister
            .save_tokens(vec![
                unleash_edge_types::tokens::EdgeToken::try_from(format!("*:{key}.secret")).unwrap(),
            ])
            .await
            .unwrap();
        let mut last_event_ids = HashMap::new();
        last_event_ids.insert(key.clone(), 42);
        persister.save_last_event_ids(last_event_ids).await.unwrap();

        let (token_cache, features_cache, delta_cache, engine_cache) = build_caches();
        super::hydrate_from_persistent_storage(
            (
                token_cache,
                features_cache.clone(),
                delta_cache.clone(),
                engine_cache.clone(),
            ),
            Arc::new(persister),
            &Default::default(),
        )
        .await;

        assert!(features_cache.get(&key).is_some());
        assert!(engine_cache.get(&key).is_some());

        let delta_cache = delta_cache
            .get(&key)
            .expect("delta cache should be hydrated from persisted features");
        let hydration_event = delta_cache.get_hydration_event();
        assert_eq!(hydration_event.event_id, 42);
        assert_eq!(hydration_event.features, vec![feature]);
        assert_eq!(hydration_event.segments, vec![segment]);
    }

    #[tokio::test]
    async fn hydration_warnings_increment_feature_state_warnings_metric() {
        let key = "hydration-metrics-test".to_string();
        let backup_folder = temp_dir().join(Ulid::generate().to_string());
        let persister = FilePersister::new(&backup_folder);
        let features = client_features_with_invalid_single_value_constraint();
        let expected_increment = EngineState::default()
            .take_state(UpdateMessage::FullResponse(features.clone()))
            .map_or(0, |warnings| {
                u64::try_from(warnings.len()).expect("warning count should fit in u64")
            });
        persister
            .save_tokens(vec![
                unleash_edge_types::tokens::EdgeToken::try_from(format!("*:{key}.secret")).unwrap(),
            ])
            .await
            .unwrap();
        persister
            .save_features(vec![(key.clone(), features)])
            .await
            .unwrap();

        let initial = feature_state_warnings_total(&key, HYDRATION_SOURCE);
        let (token_cache, features_cache, delta_cache, engine_cache) = build_caches();
        super::hydrate_from_persistent_storage(
            (token_cache, features_cache, delta_cache, engine_cache),
            Arc::new(persister),
            &Default::default(),
        )
        .await;

        assert_eq!(
            feature_state_warnings_total(&key, HYDRATION_SOURCE),
            initial + expected_increment
        );
    }

    #[tokio::test]
    async fn refreshes_only_configured_environment_and_prunes_persisted_stale_environment() {
        let configured = "development";
        let stale = "production";
        let mut configured_token = EdgeToken::from_str("default:development.configured").unwrap();
        configured_token.token_type = Some(TokenType::Backend);
        let mut stale_token = EdgeToken::from_str("default:production.stale").unwrap();
        stale_token.token_type = Some(TokenType::Backend);

        let backup_folder = temp_dir().join(Ulid::generate().to_string());
        let persister = FilePersister::new(&backup_folder);
        persister
            .save_tokens(vec![configured_token.clone(), stale_token.clone()])
            .await
            .unwrap();
        let features = ClientFeatures {
            features: vec![ClientFeature {
                name: "persisted-flag".to_string(),
                enabled: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        persister
            .save_features(vec![
                (configured.to_string(), features.clone()),
                (stale.to_string(), features.clone()),
            ])
            .await
            .unwrap();

        let refreshed_tokens = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_tokens = refreshed_tokens.clone();
        let server = TestServer::builder().http_transport().build(
            Router::new()
                .route("/api/client/register", post(|| async { StatusCode::OK }))
                .route(
                    "/api/client/features",
                    get(move |headers: HeaderMap| {
                        let seen_tokens = seen_tokens.clone();
                        let features = features.clone();
                        async move {
                            seen_tokens.lock().unwrap().push(
                                headers
                                    .get("authorization")
                                    .unwrap()
                                    .to_str()
                                    .unwrap()
                                    .to_string(),
                            );
                            Json(features)
                        }
                    }),
                ),
        );
        let client_meta_information = ClientMetaInformation {
            app_name: "edge-builder-test".to_string(),
            instance_id: Ulid::generate(),
            connection_id: Ulid::generate(),
        };
        let edge_instance_data = Arc::new(EdgeInstanceData::new(
            &client_meta_information.app_name,
            &client_meta_information.instance_id,
            Some(Hosting::SelfHosted),
        ));

        let ((token_cache, feature_cache, delta_cache, engine_cache), _, hydrator, _) =
            build_edge(EdgeBuilderArgs {
                streaming: false,
                delta: false,
                upstream_url: server.server_url("/").unwrap(),
                client_meta_information,
                edge_instance_data,
                auth_headers: AuthHeaders::default(),
                http_client: reqwest::Client::new(),
                tokens: vec![configured_token.clone()],
                custom_client_headers: vec![],
                persistence_args: PersistenceArgs {
                    backup_folder: Some(backup_folder),
                    ..Default::default()
                },
                tx: None,
                pretrusted_tokens: None,
                features_refresh_interval: Duration::seconds(30),
                token_limits: Default::default(),
            })
            .await
            .unwrap();

        assert_eq!(
            *refreshed_tokens.lock().unwrap(),
            vec![configured_token.token.clone()]
        );
        let refresh_tokens = hydrator.tokens_to_refresh();
        assert!(refresh_tokens.contains_key(&configured_token.token));
        assert!(!refresh_tokens.contains_key(&stale_token.token));
        assert!(token_cache.contains_key(&configured_token.token));
        assert!(!token_cache.contains_key(&stale_token.token));
        assert!(feature_cache.get(configured).is_some());
        assert!(feature_cache.get(stale).is_none());
        assert!(delta_cache.get(configured).is_some());
        assert!(delta_cache.get(stale).is_none());
        assert!(engine_cache.contains_key(configured));
        assert!(!engine_cache.contains_key(stale));
    }

    #[tokio::test]
    async fn hydration_metrics_do_not_expose_raw_cache_keys() {
        let raw_key = "private-legacy-token-without-environment";
        let backup_folder = temp_dir().join(Ulid::generate().to_string());
        let persister = FilePersister::new(&backup_folder);
        let mut features = client_features_with_invalid_single_value_constraint();
        features.meta = Some(unleash_types::client_features::Meta {
            revision_id: Some(123),
            ..Default::default()
        });
        persister
            .save_features(vec![(raw_key.to_string(), features)])
            .await
            .unwrap();
        super::hydrate_from_persistent_storage(
            build_caches(),
            Arc::new(persister),
            &Default::default(),
        )
        .await;

        let metrics = prometheus::gather();
        for name in [
            "edge_feature_state_warnings_total",
            "edge_feature_refresh_errors_total",
            "edge_last_applied_revision_id",
            "edge_feature_state_fingerprint",
        ] {
            let family = metrics.iter().find(|metric| metric.name() == name).unwrap();
            assert!(family.get_metric().iter().any(|metric| {
                metric
                    .get_label()
                    .iter()
                    .any(|label| label.name() == "environment" && label.value() == "*")
            }));
            assert!(family.get_metric().iter().all(|metric| {
                metric
                    .get_label()
                    .iter()
                    .all(|label| label.value() != raw_key)
            }));
        }
    }
}

#[cfg(all(test, feature = "enterprise"))]
mod enterprise_tests {
    use crate::edge_builder::{EdgeBuilderArgs, PersistenceArgs, build_edge};
    use chrono::Duration;
    use std::path::Path;
    use std::str::FromStr;
    use std::sync::Arc;
    use ulid::Ulid;
    use unleash_edge_cli::{AuthHeaders, EdgeArgs, HmacConfig};
    use unleash_edge_http_client::ClientMetaInformation;
    use unleash_edge_types::metrics::instance_data::{ApiKeyIdentity, EdgeInstanceData, Hosting};
    use unleash_edge_types::tokens::EdgeToken;
    use url::Url;

    #[tokio::test]
    async fn restores_revision_id_from_backup_if_present() {
        let backup_folder = Path::new("../../../examples/backup/sandbox");
        let edge_args = EdgeArgs {
            upstream_url: "http://localhost:3063".to_string(),
            backup_folder: Some(backup_folder.to_path_buf()),
            metrics_interval_seconds: 0,
            features_refresh_interval_seconds: 30,
            token_revalidation_interval_seconds: 30,
            token_limits: Default::default(),
            tokens: vec![
                EdgeToken::from_str(
                    "default:development.f1339a9b0e67fd8dafe0a19a85809fb88262b2e74c213087c6b3b3a9",
                )
                .unwrap(),
            ],
            pretrusted_tokens: None,
            custom_client_headers: vec![],
            skip_ssl_verification: false,
            client_identity: None,
            upstream_certificate_file: None,
            upstream_request_timeout: 0,
            upstream_socket_timeout: 0,
            redis: None,
            s3: None,
            streaming: false,
            delta: false,
            consumption: false,
            usage_reports: false,
            usage_pending_max_bytes: 0,
            client_keepalive_timeout: 0,
            prometheus_remote_write_url: None,
            prometheus_push_interval: 0,
            prometheus_username: None,
            prometheus_password: None,
            prometheus_header: vec![],
            prometheus_user_id: None,
            hmac_config: HmacConfig::default(),
            hostname: None,
            ec2_instance_id: None,
            context_enricher: Default::default(),
        };
        let client_meta_information = ClientMetaInformation {
            app_name: "test_app".to_string(),
            instance_id: Ulid::generate(),
            connection_id: Ulid::generate(),
        };
        let edge_instance_data = Arc::new(EdgeInstanceData::new(
            &client_meta_information.app_name,
            &client_meta_information.instance_id,
            Some(Hosting::SelfHosted),
        ));
        let http_client = reqwest::Client::new();
        let _ = build_edge(EdgeBuilderArgs {
            streaming: edge_args.streaming,
            delta: edge_args.delta,
            upstream_url: Url::parse(&edge_args.upstream_url)
                .expect("Failed to parse test upstream url"),
            client_meta_information,
            edge_instance_data: edge_instance_data.clone(),
            auth_headers: AuthHeaders::default(),
            http_client,
            tokens: edge_args.tokens,
            custom_client_headers: edge_args.custom_client_headers,
            persistence_args: PersistenceArgs {
                s3: None,
                redis: None,
                backup_folder: edge_args.backup_folder,
            },
            tx: None,
            pretrusted_tokens: None,
            features_refresh_interval: Duration::seconds(
                edge_args.features_refresh_interval_seconds as i64,
            ),
            token_limits: edge_args.token_limits.into(),
        })
        .await
        .unwrap();
        assert_eq!(edge_instance_data.edge_api_key_revision_ids.len(), 1);
        let expected_key = ApiKeyIdentity {
            environment: "development".to_string(),
            projects: vec!["default".to_string()],
        };
        let revision_info = edge_instance_data
            .edge_api_key_revision_ids
            .get(&expected_key)
            .expect("revision id should be present for backed up key");
        assert_eq!(revision_info.revision_id, 80543)
    }

    #[test]
    fn rejects_multiple_tokens_same_env_in_delta() {
        let mut args = EdgeArgs {
            upstream_url: "http://localhost:4242".to_string(),
            tokens: vec![
                EdgeToken::from_str("project-a:development.abc").unwrap(),
                EdgeToken::from_str("project-b:development.def").unwrap(),
            ],
            ..Default::default()
        };
        args.delta = true;

        let result =
            super::enforce_single_backend_token_per_env(args.streaming, args.delta, args.tokens);
        assert!(result.is_err());
    }

    #[test]
    fn allows_multiple_envs_in_delta() {
        let mut args = EdgeArgs {
            upstream_url: "http://localhost:4242".to_string(),
            tokens: vec![
                EdgeToken::from_str("project-a:development.abc").unwrap(),
                EdgeToken::from_str("project-b:production.def").unwrap(),
            ],
            ..Default::default()
        };
        args.delta = true;

        let result =
            super::enforce_single_backend_token_per_env(args.streaming, args.delta, args.tokens);
        assert!(result.is_ok());
    }

    #[test]
    fn allows_multiple_tokens_same_env_in_polling() {
        let args = EdgeArgs {
            upstream_url: "http://localhost:4242".to_string(),
            tokens: vec![
                EdgeToken::from_str("project-a:development.abc").unwrap(),
                EdgeToken::from_str("project-b:development.def").unwrap(),
            ],
            ..Default::default()
        };

        let result =
            super::enforce_single_backend_token_per_env(args.streaming, args.delta, args.tokens);
        assert!(result.is_ok());
    }
}
