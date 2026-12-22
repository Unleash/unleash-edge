use crate::EdgeMode::Edge;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method};
use base64::Engine;
use cidr::{Ipv4Cidr, Ipv6Cidr};
use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};
use ipnet::IpNet;
use reqwest::Client;
use std::fmt::{Display, Formatter};
use std::net::IpAddr;
#[cfg(feature = "enterprise")]
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer, ExposeHeaders, MaxAge};
use unleash_edge_types::errors::{EdgeError, TRUST_PROXY_PARSE_ERROR};
use unleash_edge_types::metrics::instance_data::Hosting;
use unleash_edge_types::tokens::RequestTokensArg;
use unleash_edge_types::{
    DEFAULT_MAX_TOKEN_LENGTH, DEFAULT_MAX_TOKENS_PER_VALIDATE, TokenLimits, tokens::EdgeToken,
    tokens::parse_trusted_token_pair,
};
use url::Url;

#[derive(Subcommand, Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum EdgeMode {
    /// Run in edge mode
    Edge(EdgeArgs),
    /// Run in offline mode
    Offline(OfflineArgs),
    /// Perform a health check against a running edge instance
    Health(HealthCheckArgs),
    /// Perform a ready check against a running edge instance
    Ready(ReadyCheckArgs),
}

impl Default for EdgeMode {
    fn default() -> Self {
        Edge(EdgeArgs::default())
    }
}

#[derive(ValueEnum, Debug, Clone)]
pub enum RedisScheme {
    Tcp,
    Tls,
    Redis,
    Rediss,
    RedisUnix,
    Unix,
}

impl Display for RedisScheme {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            RedisScheme::Redis => write!(f, "redis"),
            RedisScheme::Rediss => write!(f, "rediss"),
            RedisScheme::RedisUnix => write!(f, "redis+unix"),
            RedisScheme::Unix => write!(f, "unix"),
            RedisScheme::Tcp => write!(f, "redis"),
            RedisScheme::Tls => write!(f, "rediss"),
        }
    }
}

#[derive(Args, Debug, Clone)]
pub struct S3Args {
    /// Bucket name to use for storing feature and token data
    #[clap(long, env)]
    pub s3_bucket_name: Option<String>,
    /// Force path-style addressing when using S3 persistence
    #[clap(long, env, default_value_t = false, requires = "s3_bucket_name")]
    pub s3_force_path_style: bool,
}

#[derive(Copy, Debug, Clone, Eq, PartialEq, PartialOrd, Ord, ValueEnum)]
pub enum RedisMode {
    Single,
    Cluster,
}

#[derive(Args, Debug, Clone)]
pub struct RedisArgs {
    #[clap(long, env, value_delimiter = ',')]
    pub redis_url: Option<Vec<String>>,
    #[clap(long, env, value_enum, default_value_t = RedisMode::Single)]
    pub redis_mode: RedisMode,
    #[clap(long, env)]
    pub redis_password: Option<String>,
    #[clap(long, env)]
    pub redis_username: Option<String>,
    #[clap(long, env)]
    pub redis_port: Option<u16>,
    #[clap(long, env)]
    pub redis_host: Option<String>,
    #[clap(long, env, default_value_t = false)]
    pub redis_secure: bool,
    #[clap(long, env, default_value_t = RedisScheme::Redis, value_enum)]
    pub redis_scheme: RedisScheme,
    /// Timeout (in milliseconds) for waiting for a successful connection to redis, when restoring
    #[clap(long, env, default_value_t = 2000)]
    pub redis_read_connection_timeout_milliseconds: u64,
    /// Timeout (in milliseconds) for waiting for a successful connection to redis when persisting
    #[clap(long, env, default_value_t = 2000)]
    pub redis_write_connection_timeout_milliseconds: u64,
}

impl RedisArgs {
    pub fn to_url(&self) -> Option<String> {
        self.redis_url
            .clone()
            .map(|url| {
                reqwest::Url::parse(&url[0]).unwrap_or_else(|_| panic!("Failed to create url from REDIS_URL: {:?}, REDIS_USERNAME: {} and REDIS_PASSWORD: {}", self.redis_url.clone().unwrap_or(vec!["NO_URL".into()]), self.redis_username.clone().unwrap_or("NO_USERNAME_SET".into()), self.redis_password.is_some()))
            })
            .or_else(|| self.redis_host.clone().map(|host| {
                reqwest::Url::parse(format!("{}://{}", self.redis_scheme, host).as_str()).expect("Failed to parse hostname from REDIS_HOSTNAME or --redis-hostname parameters")
            }))
            .map(|base| {
                let mut base_url = base;
                if self.redis_password.is_some() {
                    base_url.set_password(Some(&self.redis_password.clone().unwrap())).expect("Failed to set password");
                }
                if self.redis_username.is_some() {
                    base_url.set_username(&self.redis_username.clone().unwrap()).expect("Failed to set username");
                }
                base_url.set_port(self.redis_port).expect("Failed to set port");
                base_url
            }).map(|almost_finished_url| {
            let mut base_url = almost_finished_url;
            if self.redis_secure {
                base_url.set_scheme("rediss").expect("Failed to set redis scheme");
            }
            base_url
        }).map(|f| f.to_string())
    }
    pub fn read_timeout(&self) -> std::time::Duration {
        Duration::from_millis(self.redis_read_connection_timeout_milliseconds)
    }
    pub fn write_timeout(&self) -> std::time::Duration {
        Duration::from_millis(self.redis_write_connection_timeout_milliseconds)
    }
}
#[derive(Args, Debug, Clone)]
pub struct ClientIdentity {
    /// Client certificate chain in PEM encoded X509 format with the leaf certificate first.
    /// The certificate chain should contain any intermediate certificates that should be sent to clients to allow them to build a chain to a trusted root
    #[clap(long, env)]
    pub pkcs8_client_certificate_file: Option<PathBuf>,
    /// Client key is a PEM encoded PKCS#8 formatted private key for the leaf certificate
    #[clap(long, env)]
    pub pkcs8_client_key_file: Option<PathBuf>,
    /// Identity file in pkcs12 format. Typically, this file has a pfx extension
    #[clap(long, env)]
    pub pkcs12_identity_file: Option<PathBuf>,
    #[clap(long, env)]
    /// Passphrase used to unlock the pkcs12 file
    pub pkcs12_passphrase: Option<String>,
    #[clap(long, env)]
    pub pem_cert_file: Option<PathBuf>,
}

pub enum PromAuth {
    None,
    Basic(String, String),
}

const DEFAULT_USAGE_PENDING_MAX_BYTES: usize = 64 * 1024 * 1024;

/// Limits on token input from unauthenticated clients.
#[derive(Args, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenLimitArgs {
    /// Tokens longer than this many characters are dropped without being validated upstream or cached
    #[clap(long, env, default_value_t = DEFAULT_MAX_TOKEN_LENGTH, value_parser = positive_usize)]
    pub max_token_length: usize,

    /// The most tokens a single request to /edge/validate may contain. Larger requests are rejected with 400 Bad Request
    #[clap(long, env, default_value_t = DEFAULT_MAX_TOKENS_PER_VALIDATE, value_parser = positive_usize)]
    pub max_tokens_per_validate: usize,
}

impl Default for TokenLimitArgs {
    fn default() -> Self {
        TokenLimits::default().into()
    }
}

impl From<TokenLimits> for TokenLimitArgs {
    fn from(limits: TokenLimits) -> Self {
        TokenLimitArgs {
            max_token_length: limits.max_token_length,
            max_tokens_per_validate: limits.max_tokens_per_validate,
        }
    }
}

impl From<TokenLimitArgs> for TokenLimits {
    fn from(args: TokenLimitArgs) -> Self {
        TokenLimits {
            max_token_length: args.max_token_length,
            max_tokens_per_validate: args.max_tokens_per_validate,
        }
    }
}

fn positive_usize(value: &str) -> Result<usize, String> {
    match value.parse::<usize>() {
        Ok(0) => Err("must be greater than 0".into()),
        Ok(n) => Ok(n),
        Err(e) => Err(e.to_string()),
    }
}

#[derive(Args, Debug, Clone, Default)]
#[command(group(
    ArgGroup::new("data-provider")
        .args(["redis_url", "backup_folder", "s3_bucket_name"]),
))]
pub struct EdgeArgs {
    /// Where is your upstream URL. Remember, this is the URL to your instance, without any trailing /api suffix
    #[clap(short, long, env)]
    pub upstream_url: String,

    /// A path to a local folder. Edge will write feature and token data to disk in this folder and read this back after restart. Mutually exclusive with the --redis-url option
    #[clap(short, long, env)]
    pub backup_folder: Option<PathBuf>,
    /// How often should we post metrics upstream?
    #[clap(short, long, env, default_value_t = 60)]
    pub metrics_interval_seconds: u64,
    /// How long between each refresh for a token
    #[clap(short, long, env, default_value_t = 15)]
    pub features_refresh_interval_seconds: u64,

    /// How long between each revalidation of a token
    #[clap(long, env, default_value_t = 3600)]
    pub token_revalidation_interval_seconds: u64,

    #[clap(flatten)]
    pub token_limits: TokenLimitArgs,

    /// Get data for these client tokens at startup. Accepts comma-separated list of tokens. Hot starts your feature cache
    #[clap(short, long, env, value_delimiter = ',', value_parser = EdgeToken::from_str)]
    pub tokens: Vec<EdgeToken>,

    /// Set a list of frontend tokens that Edge will always trust. These need to either match the Unleash token format, or they're an arbitrary string followed by an @ and then an environment, e.g. secret-123@development
    #[clap(short, long, env, value_delimiter = ',', value_parser = parse_trusted_token_pair)]
    pub pretrusted_tokens: Option<Vec<(String, EdgeToken)>>,

    /// Expects curl header format (`-H <HEADERNAME>: <HEADERVALUE>`)
    /// for instance `-H X-Api-Key: mysecretapikey`
    #[clap(short = 'H', long, env, value_delimiter = ',', value_parser = string_to_header_tuple)]
    pub custom_client_headers: Vec<(String, String)>,

    /// If set to true, we will skip SSL verification when connecting to the upstream Unleash server
    #[clap(short, long, env, default_value_t = false)]
    pub skip_ssl_verification: bool,

    #[clap(flatten)]
    pub client_identity: Option<ClientIdentity>,

    /// Extra certificate passed to the client for building its trust chain. Needs to be in PEM format (crt or pem extensions usually are)
    #[clap(long, env)]
    pub upstream_certificate_file: Option<PathBuf>,

    /// Timeout for requests to the upstream server
    #[clap(long, env, default_value_t = 5)]
    pub upstream_request_timeout: i64,

    /// Socket timeout for requests to upstream
    #[clap(long, env, default_value_t = 5)]
    pub upstream_socket_timeout: i64,

    /// A URL pointing to a running Redis instance. Edge will use this instance to persist feature and token data and read this back after restart. Mutually exclusive with the --backup-folder and --s3-bucket options
    #[clap(flatten)]
    pub redis: Option<RedisArgs>,

    /// Configuration for S3 storage. Edge will use this instance to persist feature and token data and read this back after restart. Mutually exclusive with the --redis-url and --backup-folder options
    #[clap(flatten)]
    pub s3: Option<S3Args>,

    #[cfg(feature = "enterprise")]
    /// If set to true, Edge connects to upstream using streaming instead of polling. This is an experimental feature and may change.
    #[clap(long, env, default_value_t = false)]
    pub streaming: bool,

    #[cfg(feature = "enterprise")]
    /// If set to true, Edge connects to upstream using delta polling instead of normal polling. This is an experimental feature and may change.
    #[clap(long, env, default_value_t = false)]
    pub delta: bool,

    /// If set to true, Edge will track and report consumption metrics. This is an experimental feature and may change. Changes to this feature may not follow semantic versioning.
    #[clap(long, env, default_value_t = false, hide = true)]
    pub consumption: bool,

    /// If set to true, Edge counts billable requests per token and reports them to upstream's usage endpoint. This is an experimental feature and may change. Changes to this feature may not follow semantic versioning.
    #[clap(long, env, default_value_t = false, hide = true)]
    pub usage_reports: bool,

    /// The most bytes of usage reports Edge keeps in memory while it waits for upstream to store them. When a new report does not fit, Edge drops the oldest ones, and their usage is lost. Only used with --usage-reports. This is an experimental feature and may change. Changes to this feature may not follow semantic versioning.
    #[clap(long, env, default_value_t = DEFAULT_USAGE_PENDING_MAX_BYTES, value_parser = positive_usize, hide = true)]
    pub usage_pending_max_bytes: usize,

    /// Sets the keep-alive timeout for connections from Edge to upstream
    #[clap(long, env, default_value_t = 15)]
    pub client_keepalive_timeout: i64,

    /// Sets a remote write url for prometheus metrics, if this is set, prometheus metrics will be written upstream
    #[clap(long, env)]
    pub prometheus_remote_write_url: Option<String>,

    /// Sets the interval for prometheus push metrics, only relevant if `prometheus_remote_write_url` is set. Defaults to 60 seconds
    #[clap(long, env, default_value_t = 60)]
    pub prometheus_push_interval: u64,

    #[clap(long, env)]
    pub prometheus_username: Option<String>,

    #[clap(long, env)]
    pub prometheus_password: Option<String>,

    /// Sends prometheus remote write headers in `<HEADERNAME>: <HEADERVALUE>` format.
    #[clap(long, env, value_delimiter = ',', value_parser = string_to_header)]
    pub prometheus_header: Vec<(HeaderName, HeaderValue)>,

    #[clap(long, env)]
    pub prometheus_user_id: Option<String>,

    #[clap(long, env, hide = true)]
    pub hostname: Option<String>,

    #[clap(long, env, hide = true)]
    pub ec2_instance_id: Option<String>,

    #[cfg(feature = "enterprise")]
    #[clap(flatten)]
    pub context_enricher: ContextEnricherArgs,

    #[clap(flatten)]
    pub hmac_config: HmacConfig,
}

impl EdgeArgs {
    pub fn parsed_prometheus_headers(&self) -> HeaderMap {
        let mut headers: HeaderMap = self.prometheus_header.iter().cloned().collect();
        if let Some(username) = &self.prometheus_username {
            let credentials = format!(
                "{}:{}",
                username,
                self.prometheus_password.as_deref().unwrap_or_default()
            );
            let mut value = HeaderValue::from_str(&format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(credentials)
            ))
            .expect("Base64 credentials are a valid header value");
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        headers
    }
}

#[cfg(feature = "enterprise")]
#[derive(Args, Debug, Clone, Default)]
pub struct ContextEnricherArgs {
    #[clap(long, env, hide = true)]
    pub context_enricher_script: Option<PathBuf>,

    #[clap(long, env, hide = true, requires = "context_enricher_script")]
    pub context_enricher_workers: Option<NonZeroU32>,

    #[clap(long, env, hide = true, requires = "context_enricher_script")]
    pub context_enricher_fail_on_error: bool,
}

fn string_to_header(s: &str) -> Result<(HeaderName, HeaderValue), String> {
    let (name, value) = string_to_header_tuple(s)?;
    let name = HeaderName::from_str(&name).map_err(|err| format!("Invalid header name: {err}"))?;
    let mut value =
        HeaderValue::from_str(&value).map_err(|err| format!("Invalid header value: {err}"))?;
    value.set_sensitive(true);
    Ok((name, value))
}

fn string_to_header_tuple(s: &str) -> Result<(String, String), String> {
    s.split_once(':')
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .ok_or_else(|| "Please pass headers in the format <headername>:<headervalue>".to_owned())
}

#[derive(Args, Debug, Clone)]
pub struct OfflineArgs {
    /// The file to load our features from. This data will be loaded at startup
    #[clap(short, long, env)]
    pub bootstrap_file: Option<PathBuf>,
    /// Client tokens that should be allowed to connect to Edge. Supports a comma separated list or multiple instances of the `--client-tokens` argument
    #[clap(short, long, env, value_delimiter = ',')]
    pub client_tokens: Vec<String>,
    /// Frontend tokens that should be allowed to connect to Edge. Supports a comma separated list or multiple instances of the `--frontend-tokens` argument
    #[clap(short, long, env, value_delimiter = ',')]
    pub frontend_tokens: Vec<String>,
    /// The interval in seconds between reloading the bootstrap file. Disabled if unset or 0
    #[clap(short, long, env, default_value_t = 0)]
    pub reload_interval: u64,
}

#[derive(Args, Debug, Clone)]
pub struct HealthCheckArgs {
    /// Where the instance you want to health check is running
    #[clap(short, long, env, default_value = "http://localhost:3063")]
    pub edge_url: String,

    /// If you're hosting Edge using a self-signed TLS certificate use this to tell healthcheck about your CA
    #[clap(short, long, env)]
    pub ca_certificate_file: Option<PathBuf>,
}

#[derive(Args, Debug, Clone)]
pub struct InternalBackstageArgs {
    /// Disables /internal-backstage/metricsbatch endpoint
    ///
    /// This endpoint shows the current cached client metrics
    #[clap(long, env, global = true)]
    pub disable_metrics_batch_endpoint: bool,
    /// Disables /internal-backstage/metrics endpoint
    ///
    /// Typically used for prometheus scraping metrics.
    #[clap(long, env, global = true)]
    pub disable_metrics_endpoint: bool,
    /// Disables /internal-backstage/features endpoint
    ///
    /// Used to show current cached features across environments
    #[clap(long, env, global = true)]
    pub disable_features_endpoint: bool,
    /// Disables /internal-backstage/tokens endpoint
    ///
    /// Used to show tokens used to refresh feature caches, but also tokens already validated/invalidated against upstream
    #[clap(long, env, global = true)]
    pub disable_tokens_endpoint: bool,

    /// Disables /internal-backstage/instancedata endpoint
    ///
    /// Used to show instance data for the edge instance.
    #[clap(long, env, global = true)]
    pub disable_instance_data_endpoint: bool,
}

#[derive(Debug, Clone, Args)]
pub struct AuthHeaders {
    /// Header to use for edge authorization
    #[clap(long, env, global = true, conflicts_with = "token_header")]
    pub edge_auth_header: Option<String>,
    /// Header to use for upstream authorization
    #[clap(long, env, global = true, conflicts_with = "token_header")]
    pub upstream_auth_header: Option<String>,
}

impl Default for AuthHeaders {
    fn default() -> Self {
        Self {
            edge_auth_header: Some("Authorization".to_string()),
            upstream_auth_header: Some("Authorization".to_string()),
        }
    }
}

impl FromStr for AuthHeaders {
    type Err = EdgeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::from_token_header(s))
    }
}

impl From<&CliArgs> for AuthHeaders {
    fn from(value: &CliArgs) -> Self {
        match value.token_header.clone() {
            Some(header) => AuthHeaders::from_token_header(&header),
            None => value.auth_headers.clone(),
        }
    }
}

impl AuthHeaders {
    pub fn from_token_header(header: &str) -> Self {
        Self {
            edge_auth_header: Some(header.to_string()),
            upstream_auth_header: Some(header.to_string()),
        }
    }

    pub fn custom_upstream_header(header: &str) -> Self {
        Self {
            upstream_auth_header: Some(header.to_string()),
            ..Default::default()
        }
    }

    pub fn custom_edge_authorization_header(header: &str) -> Self {
        Self {
            edge_auth_header: Some(header.to_string()),
            ..Default::default()
        }
    }

    pub fn edge_header_name(&self) -> HeaderName {
        self.edge_auth_header
            .clone()
            .and_then(|h| HeaderName::from_bytes(h.as_bytes()).ok())
            .unwrap_or(AUTHORIZATION)
    }

    pub fn upstream_header_name(&self) -> HeaderName {
        self.upstream_auth_header
            .clone()
            .and_then(|h| HeaderName::from_bytes(h.as_bytes()).ok())
            .unwrap_or(AUTHORIZATION)
    }
}

#[derive(Args, Debug, Clone)]
pub struct ReadyCheckArgs {
    /// Where the instance you want to health check is running
    #[clap(short, long, env, default_value = "http://localhost:3063")]
    pub edge_url: String,

    /// If you're hosting Edge using a self-signed TLS certificate use this to tell the readychecker about your CA
    #[clap(short, long, env)]
    pub ca_certificate_file: Option<PathBuf>,
}

#[derive(Debug, Clone, ValueEnum)]
pub enum LogFormat {
    Plain,
    Json,
    Pretty,
}

#[derive(Args, Debug, Clone, Default)]
pub struct HmacConfig {
    #[clap(env, long, hide = true)]
    pub unleash_client_secret: Option<String>,

    #[clap(env, long, hide = true, value_delimiter = ',')]
    pub desired_environments: Option<Vec<String>>,

    #[clap(env, long, hide = true, value_delimiter = ',', default_value = "*")]
    pub desired_projects: Vec<String>,
}

impl HmacConfig {
    pub fn is_configurable(&self) -> bool {
        self.unleash_client_secret.is_some()
            && self
                .desired_environments
                .as_ref()
                .is_some_and(|envs| !envs.is_empty())
    }

    pub fn possible_token_request(
        &self,
        client: Client,
        issue_token_url: Url,
    ) -> Option<RequestTokensArg> {
        if let (Some(client_secret), Some(envs)) = (
            self.unleash_client_secret.clone(),
            self.desired_environments.clone(),
        ) {
            Some(RequestTokensArg {
                client,
                environments: envs,
                client_secret,
                issue_token_url,
            })
        } else {
            None
        }
    }
}

#[derive(Parser, Debug, Clone)]
#[clap(name = "unleash-edge")]
pub struct CliArgs {
    #[clap(flatten)]
    pub http: HttpServerArgs,

    #[command(subcommand)]
    pub mode: EdgeMode,

    /// Instance id. Used for metrics reporting.
    #[clap(
        long,
        env,
        global = true,
        default_value_t = format!("unleash-edge@{}", ulid::Ulid::generate())
    )]
    pub instance_id: String,

    /// Client id. Used for prometheus label.
    #[clap(long, env, global = true, hide = true)]
    pub client_id: Option<String>,

    /// App name. Used for metrics reporting.
    #[clap(short, long, env, global = true, default_value = "unleash-edge")]
    pub app_name: String,

    #[arg(long, hide = true, global = true)]
    pub markdown_help: bool,

    #[clap(flatten)]
    pub trust_proxy: TrustProxy,

    /// Set this flag to true if you want to disable /api/proxy/all and /api/frontend/all
    /// Because returning all toggles regardless of their state is a potential security vulnerability, these endpoints can be disabled
    #[clap(long, env, default_value_t = false, global = true)]
    pub disable_all_endpoint: bool,

    /// Timeout for requests to Edge
    #[clap(long, env, default_value_t = 5)]
    pub edge_request_timeout: u64,

    /// Keepalive timeout in seconds for client connections to Edge. Idle HTTP/1 connections are closed after this long; HTTP/2 connections are pinged at this interval and closed if a ping isn't acknowledged within it
    #[clap(long, env, default_value_t = 15)]
    pub edge_keepalive_timeout: u64,

    /// Which log format should Edge use
    #[clap(short, long, env, global = true, value_enum, default_value_t = LogFormat::Plain)]
    pub log_format: LogFormat,

    #[clap(flatten)]
    pub auth_headers: AuthHeaders,

    /// token header to use for edge authorization.
    #[clap(long, env, global = true)]
    pub token_header: Option<String>,

    #[clap(flatten)]
    pub internal_backstage: InternalBackstageArgs,

    #[clap(flatten)]
    pub sentry_config: SentryConfig,

    #[clap(flatten)]
    pub datadog_config: DatadogConfig,

    #[clap(flatten)]
    pub otel_config: OpenTelemetryConfig,

    // Internal usage only. Do not set this
    #[clap(env = "EDGE_HOSTING", value_parser = hosting_type, hide = true)]
    pub hosting_type: Option<Hosting>,
}

pub fn hosting_type(value: &str) -> Result<Hosting, String> {
    if value.trim().eq_ignore_ascii_case("hosted") {
        Ok(Hosting::Hosted)
    } else {
        Err("Value should be 'hosted'. However, this is for internal use only and you should not set this".to_string())
    }
}

#[derive(Args, Debug, Clone)]
pub struct TlsOptions {
    /// Should we bind TLS
    #[clap(env, long, default_value_t = false)]
    pub tls_enable: bool,
    /// Server key to use for TLS - Needs to be a path to a file
    #[clap(env, long)]
    pub tls_server_key: Option<PathBuf>,
    #[clap(env, long)]
    /// Server Cert to use for TLS - Needs to be a path to a file
    pub tls_server_cert: Option<PathBuf>,
    /// Port to listen for https connection on (will use the interfaces already defined)
    #[clap(env, long, default_value_t = 3043)]
    pub tls_server_port: u16,
    /// Redirect http traffic to https
    #[clap(env, long, default_value_t = false)]
    pub redirect_http_to_https: bool,
}

pub fn parse_http_method(value: &str) -> Result<Method, String> {
    Method::from_bytes(value.as_bytes()).map_err(|f| format!("Failed to format method: {f:?}"))
}

#[derive(Args, Debug, Clone)]
pub struct CorsOptions {
    /// Sets the [Access-Control-Allow-Origin](https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Access-Control-Allow-Origin) header to this value
    #[clap(env, long, value_delimiter = ',', global = true)]
    pub cors_origin: Option<Vec<String>>,
    /// Sets the [Access-Control-Allow-Headers](https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Access-Control-Allow-Headers) header to this value
    #[clap(env, long, value_delimiter = ',', global = true)]
    pub cors_allowed_headers: Option<Vec<String>>,
    /// Sets the [Access-Control-Max-Age](https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Access-Control-Max-Age) header to this value
    #[clap(env, long, default_value_t = 172800, global = true)]
    pub cors_max_age: u64,
    /// Sets the [Access-Control-Expose-Headers](https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Access-Control-Expose-Headers) header to this value
    #[clap(env, long, value_delimiter = ',', global = true)]
    pub cors_exposed_headers: Option<Vec<String>>,
    /// Sets the [Access-Control-Allow-Methods](https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Access-Control-Allow-Methods) header to this value
    #[clap(env, long, value_delimiter = ',', value_parser = parse_http_method, global = true)]
    pub cors_methods: Option<Vec<Method>>,
}

impl CorsOptions {
    pub fn middleware(&self) -> CorsLayer {
        CorsLayer::new()
            .max_age(MaxAge::exact(Duration::from_secs(self.cors_max_age)))
            .allow_origin(self.origins())
            .allow_methods(self.methods())
            .allow_headers(self.allowed_headers())
            .expose_headers(self.exposed_headers())
    }

    fn origins(&self) -> AllowOrigin {
        let Some(origins) = &self.cors_origin else {
            return AllowOrigin::any();
        };

        if origins.iter().any(|o| o.trim() == "*") {
            return AllowOrigin::any();
        }

        let list = origins
            .iter()
            .map(|s| s.trim())
            .filter_map(|origin| HeaderValue::from_str(origin).ok());
        AllowOrigin::list(list)
    }

    fn methods(&self) -> AllowMethods {
        match &self.cors_methods {
            Some(methods) => AllowMethods::list(methods.iter().cloned()),
            None => AllowMethods::any(),
        }
    }

    fn allowed_headers(&self) -> AllowHeaders {
        match &self.cors_allowed_headers {
            Some(headers) => {
                let list = headers
                    .iter()
                    .map(|s| s.trim())
                    .filter_map(|header| HeaderName::from_str(header).ok());
                AllowHeaders::list(list)
            }
            None => AllowHeaders::any(),
        }
    }

    fn exposed_headers(&self) -> ExposeHeaders {
        match &self.cors_exposed_headers {
            Some(headers) => {
                let list = headers
                    .iter()
                    .map(|s| s.trim())
                    .filter_map(|header| HeaderName::from_str(header).ok());
                ExposeHeaders::list(list)
            }
            None => ExposeHeaders::any(),
        }
    }
}

#[derive(Args, Debug, Clone)]
pub struct HttpServerArgs {
    /// Which port should this server listen for HTTP traffic on
    #[clap(short, long, env, default_value_t = 3063)]
    pub port: u16,
    /// Which interface should this server listen for HTTP traffic on. Listens on "::" by default for dual-stack
    #[clap(short, long, env, default_value = "::")]
    pub interface: String,
    /// Which base path should this server listen for HTTP traffic on
    #[clap(long, env, default_value = "", global = true)]
    pub base_path: String,

    #[clap(flatten)]
    pub tls: TlsOptions,

    #[clap(flatten)]
    pub cors: CorsOptions,

    /// Configures the AllowList middleware to only accept requests from IPs that belong to the CIDRs configured here. Defaults to 0.0.0.0/0, ::/0 (ALL Ips v4 and v6)
    #[clap(long, env, global=true, value_delimiter = ',', value_parser = ip_net_parser)]
    pub allow_list: Option<Vec<IpNet>>,

    /// Configures the DenyList middleware to deny requests from IPs that belong to the CIDRs configured here. Defaults to denying no IPs.
    #[clap(long, env, global=true, value_parser = ip_net_parser, value_delimiter = ',')]
    pub deny_list: Option<Vec<IpNet>>,

    /// Deprecated in 20.0.0
    /// This no longer has any effect.
    #[clap(short, long, env, global = true)]
    pub workers: Option<usize>,
}

#[derive(Args, Debug, Clone)]
pub struct SentryConfig {
    #[arg(long, env, global = true)]
    pub sentry_dsn: Option<String>,

    #[arg(long, env, global = true, default_value_t = 0.1)]
    pub sentry_tracing_rate: f32,

    #[arg(long, env, global = true)]
    pub sentry_debug: bool,

    #[arg(long, env, global = true)]
    pub sentry_enable_logs: bool,
}

#[derive(Args, Debug, Clone)]
pub struct DatadogConfig {
    #[arg(long, env, global = true)]
    pub datadog_url: Option<String>,
}

#[derive(Debug, Clone, ValueEnum)]
pub enum OtelExporterProtocol {
    Grpc,
    Http,
}
#[derive(Args, Debug, Clone)]
pub struct OpenTelemetryConfig {
    #[arg(long, env, global = true)]
    pub otel_exporter_otlp_endpoint: Option<String>,
    #[arg(long, env, global = true, value_enum, default_value_t = OtelExporterProtocol::Grpc)]
    pub otel_exporter_otlp_protocol: OtelExporterProtocol,
}

fn ip_net_parser(arg: &str) -> Result<IpNet, String> {
    IpNet::from_str(arg).map_err(|e| format!("{e}"))
}

#[derive(Debug, Clone)]
pub enum NetworkAddr {
    Ip(IpAddr),
    CidrIpv4(Ipv4Cidr),
    CidrIpv6(Ipv6Cidr),
}

#[derive(Args, Debug, Clone)]
pub struct TrustProxy {
    /// By enabling the trust proxy option. Unleash Edge will have knowledge that it's sitting behind a proxy and that the X-Forward-\* header fields may be trusted, which otherwise may be easily spoofed.
    /// Edge will use this to populate its context's  remoteAddress field
    /// If you need to only trust specific ips or CIDR, enable this flag and then set `--proxy-trusted-servers`
    #[clap(long, env, global = true)]
    pub trust_proxy: bool,

    /// Tells Unleash Edge which servers to trust the X-Forwarded-For. Accepts explicit Ip addresses or Cidrs (127.0.0.1/16). Accepts a comma separated list or multiple instances of the flag.
    /// E.g `--proxy-trusted-servers "127.0.0.1,192.168.0.1"` and `--proxy-trusted-servers 127.0.0.1 --proxy-trusted-servers 192.168.0.1` are equivalent
    #[clap(long, env, value_delimiter = ',', global = true, value_parser = ip_or_cidr)]
    pub proxy_trusted_servers: Vec<NetworkAddr>,
}

pub fn ip_or_cidr(s: &str) -> Result<NetworkAddr, String> {
    match IpAddr::from_str(s) {
        Ok(ipaddr) => Ok(NetworkAddr::Ip(ipaddr)),
        Err(_e) => match Ipv4Cidr::from_str(s) {
            Ok(ipv4cidr) => Ok(NetworkAddr::CidrIpv4(ipv4cidr)),
            Err(_e) => match Ipv6Cidr::from_str(s) {
                Ok(ipv6cidr) => Ok(NetworkAddr::CidrIpv6(ipv6cidr)),
                Err(_e) => Err(TRUST_PROXY_PARSE_ERROR.into()),
            },
        },
    }
}

impl HttpServerArgs {
    pub fn http_server_tuple(&self) -> (String, u16) {
        (self.interface.clone(), self.port)
    }

    pub fn http_server_addr(&self) -> String {
        format!("{}:{}", self.interface.clone(), self.port)
    }
    pub fn https_server_tuple(&self) -> (String, u16) {
        (self.interface.clone(), self.tls.tls_server_port)
    }

    pub fn https_server_addr(&self) -> String {
        format!("{}:{}", self.interface.clone(), self.tls.tls_server_port)
    }

    pub fn ip_addr(&self) -> Result<IpAddr, String> {
        self.interface
            .parse()
            .map_err(|e| format!("Invalid IP address '{}': {}", self.interface, e))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CliArgs, EdgeArgs, EdgeMode, NetworkAddr, TokenLimitArgs, TokenLimits, string_to_header,
    };
    use axum::http;
    use axum::http::header::AUTHORIZATION;
    use clap::{CommandFactory, Parser};
    use ipnet::IpNet;
    use std::net::IpAddr;
    use std::str::FromStr;
    use tracing::info;
    use tracing_test::traced_test;
    use unleash_edge_types::errors::TRUST_PROXY_PARSE_ERROR;

    #[test]
    pub fn can_parse_multiple_client_headers() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            r#"-H Authorization: abc123"#,
            r#"-H X-Api-Key: mysecret"#,
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let client_headers = args.custom_client_headers;
                assert_eq!(client_headers.len(), 2);
                let auth = client_headers.first().unwrap();
                assert_eq!(auth.0, "Authorization");
                assert_eq!(auth.1, "abc123");
                let api_key = client_headers.get(1).unwrap();
                assert_eq!(api_key.0, "X-Api-Key");
                assert_eq!(api_key.1, "mysecret")
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn can_parse_comma_separated_client_headers() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            r#"-H Authorization: abc123,X-Api-Key: mysecret"#,
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let client_headers = args.custom_client_headers;
                assert_eq!(client_headers.len(), 2);
                let auth = client_headers.first().unwrap();
                assert_eq!(auth.0, "Authorization");
                assert_eq!(auth.1, "abc123");
                let api_key = client_headers.get(1).unwrap();
                assert_eq!(api_key.0, "X-Api-Key");
                assert_eq!(api_key.1, "mysecret")
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn can_handle_colons_in_header_value() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            r#"-H Authorization: test:test.secret"#,
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let client_headers = args.custom_client_headers;
                assert_eq!(client_headers.len(), 1);
                let auth = client_headers.first().unwrap();
                assert_eq!(auth.0, "Authorization");
                assert_eq!(auth.1, "test:test.secret");
            }
            _ => unreachable!(),
        }
    }

    fn parse_token_limits(extra_args: &[&str]) -> Result<TokenLimitArgs, clap::Error> {
        let mut args = vec!["unleash-edge", "edge", "-u", "http://localhost:4242"];
        args.extend_from_slice(extra_args);
        let args = CliArgs::try_parse_from(args)?;
        let EdgeMode::Edge(args) = args.mode else {
            unreachable!();
        };
        Ok(args.token_limits)
    }

    #[test]
    fn token_limits_default_to_512_characters_and_100_tokens_per_validate() {
        let limits = parse_token_limits(&[]).unwrap();
        assert_eq!(limits.max_token_length, 512);
        assert_eq!(limits.max_tokens_per_validate, 100);
        assert_eq!(limits, TokenLimitArgs::default());
    }

    #[test]
    fn token_limits_can_be_set_via_cli() {
        let limits = parse_token_limits(&[
            "--max-token-length",
            "256",
            "--max-tokens-per-validate",
            "50",
        ])
        .unwrap();
        assert_eq!(
            TokenLimits::from(limits),
            TokenLimits {
                max_token_length: 256,
                max_tokens_per_validate: 50,
            }
        );
    }

    #[test]
    fn token_limits_must_be_positive_numbers() {
        for args in [
            ["--max-token-length", "0"],
            ["--max-tokens-per-validate", "0"],
            ["--max-token-length", "-1"],
            ["--max-tokens-per-validate", "lots"],
        ] {
            assert!(parse_token_limits(&args).is_err(), "{args:?} was accepted");
        }
    }

    #[test]
    fn token_limits_can_be_set_via_environment() {
        const CHILD_MARKER: &str = "EDGE_TEST_TOKEN_LIMITS_ENV";
        if std::env::var_os(CHILD_MARKER).is_none() {
            // Use a child process to avoid changing the environment of parallel tests.
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::token_limits_can_be_set_via_environment"])
                .env(CHILD_MARKER, "1")
                .env("MAX_TOKEN_LENGTH", "1024")
                .env("MAX_TOKENS_PER_VALIDATE", "250")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }

        let limits = parse_token_limits(&[]).unwrap();
        assert_eq!(limits.max_token_length, 1024);
        assert_eq!(limits.max_tokens_per_validate, 250);
    }

    fn parse_usage_reports(extra_args: &[&str]) -> bool {
        let mut args = vec!["unleash-edge", "edge", "-u", "http://localhost:4242"];
        args.extend_from_slice(extra_args);
        let EdgeMode::Edge(args) = CliArgs::parse_from(args).mode else {
            unreachable!();
        };
        args.usage_reports
    }

    #[test]
    fn usage_reports_are_off_by_default() {
        assert!(!parse_usage_reports(&[]));
    }

    #[test]
    fn usage_reports_can_be_turned_on_via_cli() {
        assert!(parse_usage_reports(&["--usage-reports"]));
    }

    #[test]
    fn usage_reports_can_be_turned_on_via_environment() {
        const CHILD_MARKER: &str = "EDGE_TEST_USAGE_REPORTS_ENV";
        if std::env::var_os(CHILD_MARKER).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::usage_reports_can_be_turned_on_via_environment",
                ])
                .env(CHILD_MARKER, "1")
                .env("USAGE_REPORTS", "true")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }

        assert!(parse_usage_reports(&[]));
    }

    fn parse_usage_pending_max_bytes(extra_args: &[&str]) -> Result<usize, clap::Error> {
        let mut args = vec!["unleash-edge", "edge", "-u", "http://localhost:4242"];
        args.extend_from_slice(extra_args);
        let EdgeMode::Edge(args) = CliArgs::try_parse_from(args)?.mode else {
            unreachable!();
        };
        Ok(args.usage_pending_max_bytes)
    }

    #[test]
    fn usage_pending_max_bytes_defaults_to_64_mebibytes() {
        assert_eq!(parse_usage_pending_max_bytes(&[]).unwrap(), 67_108_864);
    }

    #[test]
    fn usage_pending_max_bytes_can_be_set_via_cli() {
        assert_eq!(
            parse_usage_pending_max_bytes(&["--usage-pending-max-bytes", "134217728"]).unwrap(),
            134_217_728
        );
    }

    #[test]
    fn usage_pending_max_bytes_must_be_a_positive_number() {
        for value in ["0", "-1", "64MiB"] {
            assert!(
                parse_usage_pending_max_bytes(&["--usage-pending-max-bytes", value]).is_err(),
                "{value} was accepted"
            );
        }
    }

    #[test]
    fn usage_pending_max_bytes_can_be_set_via_environment() {
        const CHILD_MARKER: &str = "EDGE_TEST_USAGE_PENDING_MAX_BYTES_ENV";
        if std::env::var_os(CHILD_MARKER).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::usage_pending_max_bytes_can_be_set_via_environment",
                ])
                .env(CHILD_MARKER, "1")
                .env("USAGE_PENDING_MAX_BYTES", "134217728")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }

        assert_eq!(parse_usage_pending_max_bytes(&[]).unwrap(), 134_217_728);
    }

    #[test]
    fn parses_prometheus_headers_from_environment() {
        const CHILD_MARKER: &str = "EDGE_TEST_PROMETHEUS_HEADER_ENV";
        if std::env::var_os(CHILD_MARKER).is_none() {
            // Use a child process to avoid changing the environment of parallel tests.
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::parses_prometheus_headers_from_environment",
                ])
                .env(CHILD_MARKER, "1")
                .env(
                    "PROMETHEUS_HEADER",
                    "X-Scope-OrgID: tenant-one,X-Other: https://example.com",
                )
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }

        let args = CliArgs::try_parse_from([
            "unleash-edge",
            "edge",
            "--upstream-url",
            "http://localhost:4242",
        ])
        .unwrap();
        let EdgeMode::Edge(args) = args.mode else {
            unreachable!();
        };
        let headers = args.parsed_prometheus_headers();
        assert_eq!(headers.len(), 2);
        assert_eq!(headers["x-scope-orgid"], "tenant-one");
        assert_eq!(headers["x-other"], "https://example.com");

        let args = CliArgs::try_parse_from([
            "unleash-edge",
            "edge",
            "--upstream-url",
            "http://localhost:4242",
            "--prometheus-header",
            "X-Custom: first,X-Extra: second",
            "--prometheus-header",
            "X-Other: https://example.com",
        ])
        .unwrap();
        let EdgeMode::Edge(args) = args.mode else {
            unreachable!();
        };
        let headers = args.parsed_prometheus_headers();
        assert_eq!(headers.len(), 3);
        assert_eq!(headers["x-custom"], "first");
        assert_eq!(headers["x-extra"], "second");
        assert_eq!(headers["x-other"], "https://example.com");
    }

    #[test]
    fn parses_prometheus_basic_auth_headers() {
        for (password, expected) in [
            (Some("password"), "Basic dXNlcm5hbWU6cGFzc3dvcmQ="),
            (None, "Basic dXNlcm5hbWU6"),
        ] {
            let args = EdgeArgs {
                prometheus_username: Some("username".into()),
                prometheus_password: password.map(String::from),
                prometheus_header: vec![
                    string_to_header("Authorization: Bearer custom").unwrap(),
                    string_to_header("X-Scope-OrgID: tenant-one").unwrap(),
                ],
                ..Default::default()
            };
            let headers = args.parsed_prometheus_headers();
            assert_eq!(headers[AUTHORIZATION], expected);
            assert!(headers[AUTHORIZATION].is_sensitive());
            assert_eq!(headers["x-scope-orgid"], "tenant-one");
        }
    }

    #[test]
    fn rejects_invalid_prometheus_headers() {
        for header in [
            "MissingColon",
            "Invalid Name: value",
            "X-Custom: invalid\nvalue",
        ] {
            assert!(
                CliArgs::try_parse_from([
                    "unleash-edge",
                    "edge",
                    "--upstream-url",
                    "http://localhost:4242",
                    "--prometheus-header",
                    header,
                ])
                .is_err(),
                "Expected invalid header to be rejected: {header:?}"
            );
        }
    }

    #[test]
    pub fn can_create_redis_url_from_redis_url_argument() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-url",
            "redis://localhost/redis",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "redis://localhost/redis");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn can_create_redis_url_from_more_specific_redis_arguments() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-host",
            "localhost",
            "--redis-username",
            "redis",
            "--redis-password",
            "password",
            "--redis-port",
            "6389",
            "--redis-scheme",
            "rediss",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "rediss://redis:password@localhost:6389");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn can_combine_redis_url_with_username_and_password() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-url",
            "redis://localhost",
            "--redis-username",
            "redis",
            "--redis-password",
            "password",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "redis://redis:password@localhost");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn setting_redis_secure_to_true_overrides_set_scheme() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-url",
            "redis://localhost",
            "--redis-username",
            "redis",
            "--redis-password",
            "password",
            "--redis-secure",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "rediss://redis:password@localhost");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn setting_secure_to_true_overrides_the_scheme_for_detailed_arguments_as_well() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-host",
            "localhost",
            "--redis-username",
            "redis",
            "--redis-password",
            "password",
            "--redis-port",
            "6389",
            "--redis-secure",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "rediss://redis:password@localhost:6389");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn setting_scheme_to_tls_uses_the_rediss_protocol() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-host",
            "localhost",
            "--redis-username",
            "redis",
            "--redis-password",
            "password",
            "--redis-port",
            "6389",
            "--redis-scheme",
            "tls",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "rediss://redis:password@localhost:6389");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    pub fn setting_scheme_to_tcp_uses_the_redis_protocol() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--redis-host",
            "localhost",
            "--redis-username",
            "redis",
            "--redis-password",
            "password",
            "--redis-port",
            "6389",
            "--redis-scheme",
            "tcp",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                let redis_url = args.redis.unwrap().to_url();
                assert!(redis_url.is_some());
                assert_eq!(redis_url.unwrap(), "redis://redis:password@localhost:6389");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    #[traced_test]
    pub fn proxy_trusted_servers_accept_both_ipv4_and_ipv6() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--trust-proxy",
            "--proxy-trusted-servers",
            "192.168.0.1",
            "--proxy-trusted-servers",
            "::1",
        ];
        let args = CliArgs::parse_from(args);
        assert!(args.trust_proxy.trust_proxy);
        info!("{:?}", args.trust_proxy.proxy_trusted_servers);
        assert_eq!(args.trust_proxy.proxy_trusted_servers.len(), 2);
        let first = args.trust_proxy.proxy_trusted_servers.first().unwrap();
        if let NetworkAddr::Ip(ip_addr) = first {
            assert!(ip_addr.is_ipv4());
        } else {
            unreachable!()
        }
        let second = args.trust_proxy.proxy_trusted_servers.get(1).unwrap();
        if let NetworkAddr::Ip(ip_addr) = second {
            assert!(ip_addr.is_ipv6());
        } else {
            unreachable!()
        }
    }

    #[test]
    pub fn cors_origin_can_be_set_via_cli() {
        let args = vec![
            "unleash-edge",
            "--cors-origin",
            "example.com",
            "--cors-origin",
            "otherexample.com",
            "--cors-origin",
            "one.com,two.com",
            "edge",
            "-u http://localhost:4242",
        ];
        let args = CliArgs::parse_from(args);
        assert_eq!(args.http.cors.cors_origin.clone().unwrap().len(), 4);
        let _middleware = args.http.cors.middleware();
    }

    #[test]
    pub fn cors_origin_star_means_any() {
        let args = vec![
            "unleash-edge",
            "--cors-origin",
            "*",
            "edge",
            "-u http://localhost:4242",
        ];
        let args = CliArgs::parse_from(args);
        assert_eq!(args.http.cors.cors_origin.clone().unwrap(), vec!["*"]);
        let _middleware = args.http.cors.middleware();
    }

    #[test]
    pub fn can_set_custom_cors_method() {
        let args = vec![
            "unleash-edge",
            "--cors-methods",
            "GET",
            "--cors-methods",
            "PATCH",
            "edge",
            "-u http://localhost:4242",
        ];
        let cli = CliArgs::parse_from(args);
        assert_eq!(
            cli.http.cors.cors_methods,
            Some(vec![http::Method::GET, http::Method::PATCH])
        );
    }

    #[test]
    pub fn proxy_trusted_servers_accept_both_ipv4_and_ipv6_cidr_addresses() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--trust-proxy",
            "--proxy-trusted-servers",
            "192.168.0.0/16",
            "--proxy-trusted-servers",
            "2001:db8:1234::/48",
        ];
        let args = CliArgs::parse_from(args);
        info!("{:?}", args.trust_proxy.proxy_trusted_servers);
        assert_eq!(args.trust_proxy.proxy_trusted_servers.len(), 2);
        let first = args.trust_proxy.proxy_trusted_servers.first().unwrap();
        if let NetworkAddr::CidrIpv4(cidr) = first {
            assert_eq!(cidr.network_length(), 16);
        } else {
            unreachable!()
        }
        let second = args.trust_proxy.proxy_trusted_servers.get(1).unwrap();
        if let NetworkAddr::CidrIpv6(ip_addr) = second {
            assert_eq!(ip_addr.network_length(), 48);
        } else {
            unreachable!()
        }
    }

    #[test]
    pub fn incorrect_trusted_servers_format_yields_error_message() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u http://localhost:4242",
            "--trust-proxy",
            "--proxy-trusted-servers",
            "192.168.0.0/125",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_err());
        assert!(
            args.err()
                .unwrap()
                .to_string()
                .contains(TRUST_PROXY_PARSE_ERROR)
        );
    }

    #[test]
    pub fn can_parse_allow_list_cidrs() {
        let args = vec![
            "unleash-edge",
            "--allow-list",
            "192.168.0.0/16",
            "edge",
            "-u http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
        assert_eq!(
            args.unwrap().http.allow_list.unwrap().first(),
            IpNet::from_str("192.168.0.0/16").ok().as_ref()
        );
    }
    #[test]
    pub fn default_allow_list_is_empty() {
        let args = vec!["unleash-edge", "edge", "-u http://localhost:4242"];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
        assert!(args.unwrap().http.allow_list.is_none());
    }

    #[test]
    pub fn errors_if_allow_list_is_not_a_valid_cidr() {
        let args = vec![
            "unleash-edge",
            "--allow-list",
            "192.168.0.1",
            "edge",
            "-u http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_err());
        if let Err(e) = args {
            assert!(e.to_string().contains("invalid IP address syntax"));
        }
    }

    #[test]
    pub fn no_default_deny_list() {
        let args = vec!["unleash-edge", "edge", "-u http://localhost:4242"];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
        assert!(args.unwrap().http.deny_list.is_none())
    }

    #[test]
    pub fn can_parse_deny_list_cidrs() {
        let args = vec![
            "unleash-edge",
            "--deny-list",
            "192.168.0.0/16",
            "edge",
            "-u http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
        assert_eq!(
            args.unwrap().http.deny_list.unwrap().first(),
            IpNet::from_str("192.168.0.0/16").ok().as_ref()
        );
    }

    #[test]
    pub fn token_header_is_mutually_exclusive_with_edge_auth_header() {
        let args = vec![
            "unleash-edge",
            "--token-header",
            "My-Auth",
            "--edge-auth-header",
            "X-Edge-Auth",
            "edge",
            "-u",
            "http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_err());
    }

    #[test]
    pub fn token_header_is_mutually_exclusive_with_upstream_auth_header() {
        let args = vec![
            "unleash-edge",
            "--token-header",
            "My-Auth",
            "--upstream-auth-header",
            "X-Edge-Auth",
            "edge",
            "-u",
            "http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_err());
    }

    #[test]
    pub fn can_pass_edge_auth_header_and_upstream_auth_header() {
        let args = vec![
            "unleash-edge",
            "--upstream-auth-header",
            "My-Auth",
            "--edge-auth-header",
            "X-Edge-Auth",
            "edge",
            "-u",
            "http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
    }

    #[test]
    pub fn can_pass_edge_auth_header() {
        let args = vec![
            "unleash-edge",
            "--edge-auth-header",
            "X-Edge-Auth",
            "edge",
            "-u",
            "http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
    }

    #[test]
    pub fn can_pass_upstream_auth_header() {
        let args = vec![
            "unleash-edge",
            "--upstream-auth-header",
            "My-Auth",
            "edge",
            "-u",
            "http://localhost:4242",
        ];
        let args = CliArgs::try_parse_from(args);
        assert!(args.is_ok());
    }

    #[cfg(feature = "enterprise")]
    #[test]
    pub fn can_parse_hidden_context_enricher_args() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u",
            "http://localhost:4242",
            "--context-enricher-script",
            "/tmp/enricher.js",
            "--context-enricher-workers",
            "2",
        ];
        let args = CliArgs::parse_from(args);
        match args.mode {
            EdgeMode::Edge(args) => {
                assert_eq!(
                    args.context_enricher.context_enricher_script.as_deref(),
                    Some(std::path::Path::new("/tmp/enricher.js"))
                );
                assert_eq!(
                    args.context_enricher
                        .context_enricher_workers
                        .map(|count| count.get()),
                    Some(2)
                );
            }
            _ => unreachable!(),
        }
    }

    #[cfg(feature = "enterprise")]
    #[test]
    pub fn context_enricher_args_are_hidden_from_help() {
        let mut command = CliArgs::command();
        let help = command
            .find_subcommand_mut("edge")
            .expect("edge subcommand should exist")
            .render_long_help()
            .to_string();

        assert!(!help.contains("context-enricher-script"));
        assert!(!help.contains("context-enricher-workers"));
    }

    #[cfg(feature = "enterprise")]
    #[test]
    pub fn context_enricher_workers_requires_context_enricher_script() {
        let args = vec![
            "unleash-edge",
            "edge",
            "-u",
            "http://localhost:4242",
            "--context-enricher-workers",
            "2",
        ];

        assert!(CliArgs::try_parse_from(args).is_err());
    }

    #[test]
    pub fn understand_ip_addr() {
        let dual: IpAddr = "::".parse().unwrap();
        let ipv4: IpAddr = "0.0.0.0".parse().unwrap();
        let specific_ipv4: IpAddr = "127.0.0.1".parse().unwrap();
        let ipv6: IpAddr = "::1".parse().unwrap();
        assert!(dual.is_unspecified());
        assert!(dual.is_ipv6());
        assert!(ipv4.is_ipv4());
        assert!(ipv4.is_unspecified());
        assert!(!ipv4.is_ipv6());
        assert!(ipv6.is_ipv6());
        assert!(!ipv6.is_ipv4());
        assert!(!ipv6.is_unspecified());
        assert!(!specific_ipv4.is_unspecified());
    }
}
