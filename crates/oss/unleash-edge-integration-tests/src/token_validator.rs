#[cfg(test)]
mod tests {
    use axum::extract::FromRef;
    use axum::response::IntoResponse;
    use axum::routing::post;
    use axum::{Json, Router};
    use axum_test::TestServer;
    use chrono::Duration;
    use dashmap::DashMap;
    use reqwest::Url;
    use serde::{Deserialize, Serialize};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use ulid::Ulid;
    use unleash_edge_auth::invalid_token_cache::InvalidTokenCache;
    use unleash_edge_auth::token_validator::TokenStatusCounts;
    use unleash_edge_auth::token_validator::TokenValidator;
    use unleash_edge_edge_api::{EdgeApiState, edge_api_router_for};
    use unleash_edge_http_client::{
        ClientMetaInformation, HttpClientArgs, UnleashClient, new_reqwest_client,
    };
    use unleash_edge_persistence::EdgePersistence;
    use unleash_edge_persistence::file::FilePersister;
    use unleash_edge_types::tokens::EdgeToken;
    use unleash_edge_types::{
        DEFAULT_MAX_TOKEN_LENGTH, DEFAULT_MAX_TOKENS_PER_VALIDATE, TokenCache, TokenLimits,
        TokenType, TokenValidationStatus, ValidateTokensRequest,
    };

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct EdgeTokens {
        pub tokens: Vec<EdgeToken>,
    }

    trait TestConfig {
        fn test_config() -> Self;
    }

    impl TestConfig for ClientMetaInformation {
        fn test_config() -> Self {
            ClientMetaInformation {
                app_name: "test_app".into(),
                instance_id: Ulid::generate(),
                connection_id: Ulid::generate(),
            }
        }
    }

    #[derive(Clone)]
    pub struct TestState {
        pub token_cache: Arc<TokenCache>,
        pub token_validator: Arc<Option<TokenValidator>>,
    }

    impl FromRef<TestState> for EdgeApiState {
        fn from_ref(app_state: &TestState) -> Self {
            EdgeApiState {
                token_cache: app_state.token_cache.clone(),
                token_validator: app_state.token_validator.clone(),
            }
        }
    }

    pub fn build_unleash_client(server_url: Url) -> Arc<UnleashClient> {
        Arc::new(UnleashClient::from_url_with_backing_client(
            server_url,
            "Authorization".to_string(),
            new_reqwest_client(HttpClientArgs {
                skip_ssl_verification: false,
                client_identity: None,
                upstream_certificate_file: None,
                connect_timeout: Duration::seconds(10),
                socket_timeout: Duration::seconds(10),
                keep_alive_timeout: Duration::seconds(10),
                client_meta_information: ClientMetaInformation::test_config(),
            })
            .unwrap(),
            ClientMetaInformation::test_config(),
        ))
    }

    async fn return_validated_tokens() -> impl IntoResponse {
        let tokens = EdgeTokens {
            tokens: valid_tokens().clone(),
        };
        Json(tokens)
    }

    fn valid_tokens() -> Vec<EdgeToken> {
        vec![EdgeToken {
            token: "*:development.1d38eefdd7bf72676122b008dcf330f2f2aa2f3031438e1b7e8f0d1f".into(),
            projects: vec!["*".into()],
            environment: Some("development".into()),
            token_type: Some(TokenType::Backend),
            status: TokenValidationStatus::Validated,
        }]
    }

    async fn test_validation_server() -> TestServer {
        let router = Router::new().route("/edge/validate", post(return_validated_tokens));
        TestServer::builder().http_transport().build(router)
    }

    /// Like [`test_validation_server`], but also counts the validation requests it receives.
    fn counting_validation_server() -> (TestServer, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let router = Router::new().route(
            "/edge/validate",
            post(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                return_validated_tokens()
            }),
        );
        (TestServer::builder().http_transport().build(router), calls)
    }

    fn validated_token(token: &str) -> EdgeToken {
        EdgeToken {
            status: TokenValidationStatus::Validated,
            token_type: Some(TokenType::Backend),
            ..EdgeToken::try_from(token.to_string()).expect("Bad test token")
        }
    }

    async fn wait_until(mut condition: impl FnMut() -> bool) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !condition() {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("Condition was not met in time");
    }

    async fn validation_server_with_valid_tokens(
        token_cache: Arc<DashMap<String, EdgeToken>>,
    ) -> TestServer {
        validation_server_with_limits(token_cache, TokenLimits::default()).await
    }

    async fn validation_server_with_limits(
        token_cache: Arc<DashMap<String, EdgeToken>>,
        limits: TokenLimits,
    ) -> TestServer {
        let token_validator = TokenValidator {
            token_cache: token_cache.clone(),
            persistence: None,
            unleash_client: build_unleash_client(Url::parse("http://localhost:4242").unwrap()),
            deferred_validation_tx: None,
            invalid_tokens: Default::default(),
            limits,
        };
        let test_state = TestState {
            token_cache,
            token_validator: Arc::new(Some(token_validator)),
        };

        let router = Router::new()
            .nest("/edge", edge_api_router_for::<TestState>())
            .with_state(test_state);
        TestServer::builder().http_transport().build(router)
    }

    #[tokio::test]
    pub async fn can_validate_tokens() {
        let (srv, upstream_calls) = counting_validation_server();
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));
        let validation_holder = TokenValidator {
            unleash_client,
            token_cache: Arc::new(DashMap::default()),
            persistence: None,
            deferred_validation_tx: None,
            invalid_tokens: Default::default(),
            limits: Default::default(),
        };

        let tokens_to_validate = vec![
            "*:development.1d38eefdd7bf72676122b008dcf330f2f2aa2f3031438e1b7e8f0d1f".into(),
            "*:production.abcdef1234567890".into(),
        ];
        validation_holder
            .register_tokens(tokens_to_validate)
            .await
            .expect("Couldn't register tokens");
        assert_eq!(validation_holder.token_cache.len(), 1);
        assert!(validation_holder.token_cache.iter().any(|t| t.value().token
            == "*:development.1d38eefdd7bf72676122b008dcf330f2f2aa2f3031438e1b7e8f0d1f"
            && t.status == TokenValidationStatus::Validated));
        assert!(
            validation_holder
                .invalid_tokens
                .contains("*:production.abcdef1234567890")
        );
        let again = validation_holder
            .register_tokens(vec!["*:production.abcdef1234567890".into()])
            .await
            .expect("Couldn't register tokens");
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].status, TokenValidationStatus::Invalid);
        assert_eq!(upstream_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    pub async fn tokens_with_wrong_format_is_not_included() {
        let srv = test_validation_server().await;
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));
        let validation_holder = TokenValidator {
            unleash_client,
            token_cache: Arc::new(DashMap::default()),
            persistence: None,
            deferred_validation_tx: None,
            invalid_tokens: Default::default(),
            limits: Default::default(),
        };
        let invalid_tokens = vec!["jamesbond".into(), "invalidtoken".into()];
        let validated_tokens = validation_holder
            .register_tokens(invalid_tokens)
            .await
            .unwrap();
        assert!(validated_tokens.is_empty());
    }

    #[tokio::test]
    pub async fn upstream_invalid_tokens_are_set_to_invalid() {
        let upstream_tokens = Arc::new(DashMap::default());
        let mut valid_token_development =
            EdgeToken::try_from("*:development.secret123".to_string()).expect("Bad Test Data");
        valid_token_development.status = TokenValidationStatus::Validated;
        valid_token_development.token_type = Some(TokenType::Backend);
        upstream_tokens.insert(
            valid_token_development.token.clone(),
            valid_token_development.clone(),
        );
        let mut no_longer_valid_token = EdgeToken::try_from("*:production.123secret".to_string())
            .expect("Bad test production token");
        no_longer_valid_token.status = TokenValidationStatus::Invalid;
        no_longer_valid_token.token_type = Some(TokenType::Backend);
        upstream_tokens.insert(
            no_longer_valid_token.token.clone(),
            no_longer_valid_token.clone(),
        );

        let srv = validation_server_with_valid_tokens(upstream_tokens).await;
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));

        let local_token_cache = Arc::new(DashMap::default());
        let mut previously_valid_token = no_longer_valid_token.clone();
        previously_valid_token.status = TokenValidationStatus::Validated;
        local_token_cache.insert(
            previously_valid_token.token.clone(),
            previously_valid_token.clone(),
        );
        let validation_holder = TokenValidator {
            unleash_client,
            token_cache: local_token_cache.clone(),
            persistence: None,
            deferred_validation_tx: None,
            invalid_tokens: Default::default(),
            limits: Default::default(),
        };
        let _ = validation_holder.revalidate_known_tokens().await;
        assert!(
            validation_holder
                .token_cache
                .iter()
                .all(|t| t.value().status == TokenValidationStatus::Invalid)
        );
    }

    #[tokio::test]
    pub async fn still_valid_tokens_are_left_untouched() {
        let upstream_tokens: Arc<DashMap<String, EdgeToken>> = Arc::new(DashMap::default());
        let mut valid_token_development =
            EdgeToken::try_from("*:development.secret123".to_string()).expect("Bad Test Data");
        valid_token_development.status = TokenValidationStatus::Validated;
        valid_token_development.token_type = Some(TokenType::Backend);
        let mut valid_token_production =
            EdgeToken::try_from("*:production.magic123".to_string()).expect("Bad Test Data");
        valid_token_production.status = TokenValidationStatus::Validated;
        valid_token_production.token_type = Some(TokenType::Frontend);
        upstream_tokens.insert(
            valid_token_development.token.clone(),
            valid_token_development.clone(),
        );
        upstream_tokens.insert(
            valid_token_production.token.clone(),
            valid_token_production.clone(),
        );
        let server = validation_server_with_valid_tokens(upstream_tokens).await;
        let unleash_client =
            build_unleash_client(server.server_url("/").expect("Couldn't build client"));
        let local_tokens: DashMap<String, EdgeToken> = DashMap::default();
        local_tokens.insert(
            valid_token_development.token.clone(),
            valid_token_development,
        );
        local_tokens.insert(
            valid_token_production.token.clone(),
            valid_token_production.clone(),
        );
        let validator = TokenValidator {
            token_cache: Arc::new(local_tokens),
            unleash_client,
            persistence: None,
            deferred_validation_tx: None,
            invalid_tokens: Default::default(),
            limits: Default::default(),
        };
        let _ = validator.revalidate_known_tokens().await;
        assert_eq!(validator.token_cache.len(), 2);
        assert!(
            validator
                .token_cache
                .iter()
                .all(|t| t.value().status == TokenValidationStatus::Validated)
        );
    }

    #[tokio::test]
    pub async fn deferred_validation_sends_tokens_to_channel() {
        let upstream_tokens: Arc<DashMap<String, EdgeToken>> = Arc::new(DashMap::default());
        let mut valid_token_development =
            EdgeToken::try_from("*:development.secret123".to_string()).expect("Bad Test Data");
        valid_token_development.status = TokenValidationStatus::Validated;
        valid_token_development.token_type = Some(TokenType::Backend);
        upstream_tokens.insert(
            valid_token_development.token.clone(),
            valid_token_development.clone(),
        );

        let server = validation_server_with_valid_tokens(upstream_tokens).await;
        let unleash_client =
            build_unleash_client(server.server_url("/").expect("Couldn't build client"));
        let local_tokens: DashMap<String, EdgeToken> = DashMap::default();
        local_tokens.insert(
            valid_token_development.token.clone(),
            valid_token_development.clone(),
        );

        let (deferred_validation_tx, mut deferred_validation_rx) =
            tokio::sync::mpsc::unbounded_channel();
        let validator = TokenValidator {
            token_cache: Arc::new(local_tokens),
            unleash_client,
            persistence: None,
            deferred_validation_tx: Some(deferred_validation_tx),
            invalid_tokens: Default::default(),
            limits: Default::default(),
        };
        let token = EdgeToken {
            token: "*:development.token".into(),
            projects: vec!["*".into()],
            environment: Some("test".into()),
            token_type: Some(TokenType::Backend),
            status: TokenValidationStatus::Unknown,
        };

        validator
            .deferred_token_registration(vec![token.token.clone()])
            .expect("Couldn't register token");

        assert_eq!(
            deferred_validation_rx.recv().await,
            Some(token.token.clone())
        );
        assert_eq!(validator.token_cache.len(), 1);
        assert!(validator.invalid_tokens.contains(&token.token));
    }

    #[tokio::test]
    pub async fn deferred_validation_promotes_validated_tokens_and_backs_up_all_of_them() {
        let pending = validated_token("*:development.secret123");
        let upstream_tokens: Arc<DashMap<String, EdgeToken>> = Arc::new(DashMap::default());
        upstream_tokens.insert(pending.token.clone(), pending.clone());
        let server = validation_server_with_valid_tokens(upstream_tokens).await;
        let already_known = validated_token("*:production.alreadyknown");
        let local_tokens: DashMap<String, EdgeToken> = DashMap::default();
        local_tokens.insert(already_known.token.clone(), already_known.clone());
        let backup_dir = tempfile::tempdir().unwrap();
        let persistence = Arc::new(FilePersister::new(backup_dir.path()));
        let (deferred_validation_tx, deferred_validation_rx) =
            tokio::sync::mpsc::unbounded_channel();
        let validator = Arc::new(TokenValidator::new_lazy(
            build_unleash_client(server.server_url("/").expect("Couldn't build client")),
            Arc::new(local_tokens),
            Some(persistence.clone()),
            Some(deferred_validation_tx),
        ));
        let background = validator.clone();
        tokio::spawn(async move {
            background
                .schedule_deferred_validation(deferred_validation_rx)
                .await
        });

        validator
            .deferred_token_registration(vec![pending.token.clone()])
            .expect("Couldn't register token");
        wait_until(|| persistence.token_path().exists()).await;

        assert_eq!(
            validator
                .token_cache
                .get(&pending.token)
                .map(|t| t.status.clone()),
            Some(TokenValidationStatus::Validated)
        );
        assert!(!validator.invalid_tokens.contains(&pending.token));
        let mut backed_up: Vec<String> = persistence
            .load_tokens()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.token)
            .collect();
        backed_up.sort();
        assert_eq!(backed_up, vec![pending.token, already_known.token]);
    }

    #[tokio::test]
    pub async fn junk_tokens_do_not_grow_the_token_cache_without_bound() {
        let srv = test_validation_server().await;
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));
        let validator = TokenValidator {
            unleash_client,
            token_cache: Arc::new(DashMap::default()),
            persistence: None,
            deferred_validation_tx: None,
            invalid_tokens: Arc::new(InvalidTokenCache::new(
                100,
                std::time::Duration::from_secs(3600),
            )),
            limits: Default::default(),
        };
        let junk: Vec<String> = (0..5_000).map(|i| format!("a:b.junk{i}")).collect();
        for chunk in junk.chunks(500) {
            validator
                .register_tokens(chunk.to_vec())
                .await
                .expect("Couldn't register tokens");
        }
        assert!(validator.token_cache.is_empty());
        assert!(validator.invalid_tokens.len() <= 100);
    }

    #[tokio::test]
    pub async fn overlong_tokens_are_never_sent_upstream() {
        let (srv, upstream_calls) = counting_validation_server();
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));
        let validator = TokenValidator::new(unleash_client, Arc::new(DashMap::default()), None);
        let long_token = format!("a:b.{}", "x".repeat(DEFAULT_MAX_TOKEN_LENGTH));
        let result = validator
            .register_tokens(vec![long_token])
            .await
            .expect("Couldn't register tokens");
        assert!(result.is_empty());
        assert_eq!(upstream_calls.load(Ordering::SeqCst), 0);
        assert!(validator.invalid_tokens.is_empty());
    }

    #[tokio::test]
    pub async fn token_backup_contains_every_validated_token() {
        let srv = test_validation_server().await;
        let already_known = validated_token("*:production.alreadyknown");
        let token_cache: Arc<TokenCache> = Arc::new(DashMap::default());
        token_cache.insert(already_known.token.clone(), already_known.clone());
        let backup_dir = tempfile::tempdir().unwrap();
        let persistence = Arc::new(FilePersister::new(backup_dir.path()));
        let validator = TokenValidator::new(
            build_unleash_client(srv.server_url("/").expect("Couldn't build client")),
            token_cache,
            Some(persistence.clone()),
        );
        let newly_validated = valid_tokens()[0].token.clone();

        validator
            .register_tokens(vec![newly_validated.clone()])
            .await
            .expect("Couldn't register tokens");

        let mut backed_up: Vec<String> = persistence
            .load_tokens()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.token)
            .collect();
        backed_up.sort();
        assert_eq!(backed_up, vec![newly_validated, already_known.token]);
    }

    #[tokio::test]
    pub async fn junk_tokens_do_not_touch_the_token_backup() {
        let srv = test_validation_server().await;
        let backup_dir = tempfile::tempdir().unwrap();
        let persistence = Arc::new(FilePersister::new(backup_dir.path()));
        let validator = TokenValidator::new(
            build_unleash_client(srv.server_url("/").expect("Couldn't build client")),
            Arc::new(DashMap::default()),
            Some(persistence.clone()),
        );

        validator
            .register_tokens(vec!["a:b.junk".into()])
            .await
            .expect("Couldn't register tokens");

        assert!(!persistence.token_path().exists());
    }

    #[tokio::test]
    pub async fn rejected_tokens_count_as_invalid() {
        let srv = test_validation_server().await;
        let validator = TokenValidator::new(
            build_unleash_client(srv.server_url("/").expect("Couldn't build client")),
            Arc::new(DashMap::default()),
            None,
        );

        validator
            .register_tokens(vec![valid_tokens()[0].token.clone(), "a:b.junk".into()])
            .await
            .expect("Couldn't register tokens");

        assert_eq!(
            validator.token_status_counts(),
            TokenStatusCounts {
                invalid: 1,
                validated: 1,
                ..TokenStatusCounts::default()
            }
        );
    }

    #[tokio::test]
    pub async fn large_validation_requests_are_split_into_batches_an_upstream_edge_accepts() {
        let upstream_tokens: Arc<DashMap<String, EdgeToken>> = Arc::new(DashMap::default());
        let tokens: Vec<String> = (0..2 * DEFAULT_MAX_TOKENS_PER_VALIDATE + 50)
            .map(|i| format!("*:development.token{i}"))
            .collect();
        for token in &tokens {
            upstream_tokens.insert(token.clone(), validated_token(token));
        }
        let server = validation_server_with_valid_tokens(upstream_tokens).await;
        let client = build_unleash_client(server.server_url("/").expect("Couldn't build client"));

        let validated = client
            .validate_tokens(ValidateTokensRequest {
                tokens: tokens.clone(),
            })
            .await
            .expect("Validation should succeed");

        assert_eq!(validated.len(), tokens.len());
    }

    #[tokio::test]
    pub async fn edge_validate_rejects_too_many_tokens() {
        let server = validation_server_with_valid_tokens(Arc::new(DashMap::default())).await;
        let tokens: Vec<String> = (0..=DEFAULT_MAX_TOKENS_PER_VALIDATE)
            .map(|i| format!("a:b.{i}"))
            .collect();
        let response = server
            .post("/edge/validate")
            .json(&serde_json::json!({ "tokens": tokens }))
            .await;

        response.assert_status_bad_request();
        let body: serde_json::Value = response.json();
        assert_eq!(body["max"], DEFAULT_MAX_TOKENS_PER_VALIDATE);
        assert_eq!(body["received"], DEFAULT_MAX_TOKENS_PER_VALIDATE + 1);
    }

    #[tokio::test]
    pub async fn edge_validate_uses_the_configured_max_tokens_per_validate() {
        let limits = TokenLimits {
            max_tokens_per_validate: 5,
            ..TokenLimits::default()
        };
        // Already-validated tokens, so the request under the limit is answered
        // from the cache without contacting upstream.
        let tokens: Vec<String> = (0..6).map(|i| format!("*:development.token{i}")).collect();
        let token_cache: Arc<DashMap<String, EdgeToken>> = Arc::new(DashMap::default());
        for token in &tokens {
            token_cache.insert(token.clone(), validated_token(token));
        }
        let server = validation_server_with_limits(token_cache, limits).await;

        let response = server
            .post("/edge/validate")
            .json(&serde_json::json!({ "tokens": tokens[..5] }))
            .await;
        response.assert_status_ok();
        let body: serde_json::Value = response.json();
        assert_eq!(body["tokens"].as_array().unwrap().len(), 5);

        let response = server
            .post("/edge/validate")
            .json(&serde_json::json!({ "tokens": tokens }))
            .await;
        response.assert_status_bad_request();
        let body: serde_json::Value = response.json();
        assert_eq!(body["max"], 5);
        assert_eq!(body["received"], 6);
    }

    #[tokio::test]
    pub async fn tokens_longer_than_the_configured_max_token_length_are_never_sent_upstream() {
        let (srv, upstream_calls) = counting_validation_server();
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));
        let validator = TokenValidator::new(unleash_client, Arc::new(DashMap::default()), None)
            .with_limits(TokenLimits {
                max_token_length: 20,
                ..TokenLimits::default()
            });
        let token = format!("a:b.{}", "x".repeat(20));
        assert!(token.len() < DEFAULT_MAX_TOKEN_LENGTH);

        let result = validator
            .register_tokens(vec![token])
            .await
            .expect("Couldn't register tokens");

        assert!(result.is_empty());
        assert_eq!(upstream_calls.load(Ordering::SeqCst), 0);
        assert!(validator.invalid_tokens.is_empty());
    }

    #[tokio::test]
    pub async fn tokens_within_the_configured_max_token_length_are_sent_upstream() {
        let (srv, upstream_calls) = counting_validation_server();
        let unleash_client =
            build_unleash_client(srv.server_url("/").expect("Couldn't build client"));
        let validator = TokenValidator::new(unleash_client, Arc::new(DashMap::default()), None)
            .with_limits(TokenLimits {
                max_token_length: 20,
                ..TokenLimits::default()
            });
        let token = format!("a:b.{}", "x".repeat(16));
        assert_eq!(token.len(), 20);

        validator
            .register_tokens(vec![token])
            .await
            .expect("Couldn't register tokens");

        assert_eq!(upstream_calls.load(Ordering::SeqCst), 1);
    }
}
