use crate::errors::EdgeError;
use crate::{ClientTokenRequest, EdgeResult, TokenRefresh, TokenType, TokenValidationStatus};
use ahash::HashSet;
use axum::http::HeaderValue;
use chrono::{DateTime, Duration, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::str::FromStr;
use utoipa::ToSchema;

#[derive(Clone, Default, Serialize, Deserialize, Eq, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EdgeToken {
    pub token: String,
    #[serde(rename = "type")]
    pub token_type: Option<TokenType>,
    pub environment: Option<String>,
    pub projects: Vec<String>,
    #[serde(default = "valid_status")]
    pub status: TokenValidationStatus,
}

pub fn cache_key(token: &EdgeToken) -> String {
    token
        .environment
        .clone()
        .unwrap_or_else(|| token.token.clone())
}

impl Debug for EdgeToken {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("EdgeToken")
            .field(
                "token",
                &format!(
                    "{}.[redacted]",
                    self.token
                        .chars()
                        .take_while(|p| p != &'.')
                        .collect::<String>()
                ),
            )
            .field("token_type", &self.token_type)
            .field("environment", &self.environment)
            .field("projects", &self.projects)
            .field("status", &self.status)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ServiceAccountToken {
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientTokenResponse {
    pub secret: String,
    pub token_name: String,
    #[serde(rename = "type")]
    pub token_type: Option<TokenType>,
    pub environment: Option<String>,
    pub project: Option<String>,
    pub projects: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: Option<DateTime<Utc>>,
    pub seen_at: Option<DateTime<Utc>>,
    pub alias: Option<String>,
}

impl From<ClientTokenResponse> for EdgeToken {
    fn from(value: ClientTokenResponse) -> Self {
        Self {
            token: value.secret,
            token_type: value.token_type,
            environment: value.environment,
            projects: value.projects,
            status: TokenValidationStatus::Validated,
        }
    }
}

fn valid_status() -> TokenValidationStatus {
    TokenValidationStatus::Validated
}

impl PartialEq for EdgeToken {
    fn eq(&self, other: &EdgeToken) -> bool {
        self.token == other.token
    }
}

impl Hash for EdgeToken {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.token.hash(state);
    }
}

impl EdgeToken {
    pub fn to_client_token_request(&self) -> ClientTokenRequest {
        ClientTokenRequest {
            token_name: format!(
                "edge_data_token_{}",
                self.environment.clone().unwrap_or("default".into())
            ),
            token_type: TokenType::Backend,
            projects: self.projects.clone(),
            environment: self.environment.clone().unwrap_or("default".into()),
            expires_at: Utc::now() + Duration::weeks(4),
        }
    }
    pub fn admin_token(secret: &str) -> Self {
        Self {
            token: format!("*:*.{}", secret),
            status: TokenValidationStatus::Validated,
            token_type: Some(TokenType::Admin),
            environment: None,
            projects: vec!["*".into()],
        }
    }

    #[cfg(test)]
    pub fn validated_client_token(token: &str) -> Self {
        EdgeToken::from_str(token)
            .map(|mut t| {
                t.status = TokenValidationStatus::Validated;
                t.token_type = Some(TokenType::Backend);
                t
            })
            .unwrap()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct TokenStrings {
    pub tokens: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct ValidatedTokens {
    pub tokens: Vec<EdgeToken>,
}

impl TryFrom<HeaderValue> for EdgeToken {
    type Error = EdgeError;

    fn try_from(value: HeaderValue) -> Result<Self, Self::Error> {
        value
            .to_str()
            .map_err(|_| EdgeError::AuthorizationDenied)
            .and_then(EdgeToken::from_str)
    }
}

impl TryFrom<String> for EdgeToken {
    type Error = EdgeError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        EdgeToken::from_str(value.as_str())
    }
}

impl FromStr for EdgeToken {
    type Err = EdgeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        EdgeToken::from_trimmed_str(s.trim())
    }
}

impl EdgeToken {
    pub fn no_project_or_environment(s: &str) -> Self {
        EdgeToken {
            token: s.into(),
            token_type: None,
            environment: None,
            projects: vec![],
            status: TokenValidationStatus::default(),
        }
    }

    pub fn subsumes(&self, other: &EdgeToken) -> bool {
        self.token_type == other.token_type
            && self.same_environment_and_broader_or_equal_project_access(other)
    }

    pub fn same_environment_and_broader_or_equal_project_access(&self, other: &EdgeToken) -> bool {
        self.environment == other.environment
            && (self.projects.contains(&"*".into())
                || (self.projects.len() >= other.projects.len()
                    && other.projects.iter().all(|p| self.projects.contains(p))))
    }
    pub fn offline_token(s: &str) -> Self {
        let mut token = EdgeToken::try_from(s.to_string())
            .ok()
            .unwrap_or_else(|| EdgeToken::no_project_or_environment(s));
        token.status = TokenValidationStatus::Trusted;
        token
    }
    pub fn from_trimmed_str(s: &str) -> Result<Self, EdgeError> {
        if s.contains(':') && s.contains('.') {
            let token_parts: Vec<String> = s.split(':').take(2).map(|s| s.to_string()).collect();
            let token_projects = if let Some(projects) = token_parts.first() {
                if projects == "[]" {
                    vec![]
                } else {
                    vec![projects.clone()]
                }
            } else {
                return Err(EdgeError::TokenParseError(s.into()));
            };
            if let Some(env_and_key) = token_parts.get(1) {
                let e_a_k: Vec<String> = env_and_key
                    .split('.')
                    .take(2)
                    .map(|s| s.to_string())
                    .collect();
                if e_a_k.len() != 2 {
                    return Err(EdgeError::TokenParseError(s.into()));
                }
                Ok(EdgeToken {
                    environment: e_a_k.first().cloned(),
                    projects: token_projects,
                    token_type: None,
                    token: s.into(),
                    status: TokenValidationStatus::Unknown,
                })
            } else {
                Err(EdgeError::TokenParseError(s.into()))
            }
        } else {
            Err(EdgeError::TokenParseError(s.into()))
        }
    }
}

pub fn parse_trusted_token_pair(token_string: &str) -> EdgeResult<(String, EdgeToken)> {
    match EdgeToken::from_str(token_string) {
        Ok(token) => Ok((
            token_string.into(),
            EdgeToken {
                token: token.token.clone(),
                environment: token.environment.clone(),
                projects: token.projects.clone(),
                token_type: Some(TokenType::Frontend),
                status: TokenValidationStatus::Trusted,
            },
        )),
        Err(EdgeError::TokenParseError(_)) => parse_legacy_token(token_string),
        Err(e) => Err(e),
    }
}

fn parse_legacy_token(token_string: &str) -> EdgeResult<(String, EdgeToken)> {
    let parts: Vec<&str> = token_string.split('@').collect();
    if parts.len() != 2 {
        Err(EdgeError::TokenParseError("Trusted tokens must either match the existing Unleash token format or they must be {string}@{environment}".into()))
    } else {
        Ok((
            parts[0].into(),
            EdgeToken {
                token: format!("*.{}:{}", parts[1], parts[0]),
                environment: Some(parts[1].to_string()),
                projects: vec!["*".into()],
                token_type: Some(TokenType::Frontend),
                status: TokenValidationStatus::Trusted,
            },
        ))
    }
}

pub fn simplify(tokens: &[TokenRefresh]) -> Vec<TokenRefresh> {
    let uniques = filter_unique_tokens(tokens);
    uniques
        .iter()
        .filter_map(|token| {
            uniques.iter().try_fold(token, |acc, current| {
                if current.token.token != acc.token.token && current.token.subsumes(&acc.token) {
                    None
                } else {
                    Some(acc)
                }
            })
        })
        .cloned()
        .collect()
}

fn filter_unique_tokens(tokens: &[TokenRefresh]) -> Vec<TokenRefresh> {
    let mut unique_tokens = Vec::new();
    let mut unique_keys = HashSet::default();

    for token in tokens {
        let key = (
            token.token.projects.clone(),
            token.token.environment.clone(),
        );
        if !unique_keys.contains(&key) {
            unique_tokens.push(token.clone());
            unique_keys.insert(key);
        }
    }

    unique_tokens
}

pub fn anonymize_token(edge_token: &EdgeToken) -> EdgeToken {
    EdgeToken {
        token: redacted_token(&edge_token.token).unwrap_or_else(|| "[redacted]".into()),
        ..edge_token.clone()
    }
}

pub fn redacted_token(token: &str) -> Option<String> {
    let (projects, rest) = token.split_once(':')?;
    let (environment, credential) = rest.split_once('.')?;
    if projects.is_empty() || environment.is_empty() || environment.contains(':') {
        return None;
    }

    let is_base64url = |part: &str| {
        part.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    };
    if let Some(v2) = credential.strip_prefix("v2_") {
        // The selector is 22 bytes and can itself contain underscores.
        let (selector, suffix) = v2.split_at_checked(22)?;
        let secret = suffix.strip_prefix('_')?;
        return (secret.len() == 43 && is_base64url(selector) && is_base64url(secret))
            .then(|| format!("{projects}:{environment}.v2_{selector}"));
    }

    (credential.len() > 12 && is_base64url(credential)).then(|| {
        format!(
            "{projects}:{environment}.{}****{}",
            &credential[..6],
            &credential[credential.len() - 6..]
        )
    })
}

pub struct RequestTokensArg {
    pub client: reqwest::Client,
    pub environments: Vec<String>,
    pub client_secret: String,
    pub issue_token_url: Url,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EdgeTokens;
    use serde_json::json;

    #[test]
    pub fn edge_tokens_parsed_defaults_to_validated_status() {
        let f = "*:development.abcdefghijklmnopqrstuvwxyz123456";
        let body = json!({
            "tokens": [
                {
                    "token": f,
                    "environment": "development",
                    "projects": ["*"],
                    "type": "backend"
                }
            ]
        });
        let edge_tokens: EdgeTokens =
            serde_json::from_value(body).expect("Failed to parse example response");
        assert_eq!(
            edge_tokens.tokens.first().unwrap().status,
            TokenValidationStatus::Validated
        );
    }

    #[test]
    fn anonymize_token_strips_legacy_token_secret() {
        let token = crate::EdgeToken {
            token: "*:development.abcdefghijklmnopqrstuvwxyz123456".to_string(),
            ..Default::default()
        };
        let anonymized = anonymize_token(&token);
        assert_eq!(
            anonymized.token,
            "*:development.abcdef****123456".to_string()
        );
    }

    #[test]
    fn anonymize_token_strips_new_token_secret() {
        let token = crate::EdgeToken {
            token: "*:development.v2_selector_abcdefghijklm_abcdefghijklmnopqrstuvwxyz123456_ABCDEFGHIJ".to_string(),
            ..Default::default()
        };
        let anonymized = anonymize_token(&token);
        assert_eq!(anonymized.token, "*:development.v2_selector_abcdefghijklm");
    }

    #[test]
    fn anonymize_token_handles_dots_and_underscores_in_legacy_scope() {
        let token = EdgeToken::no_project_or_environment(
            "my_project.eu:dev_env.abcdefghijklmnopqrstuvwxyz123456",
        );
        assert_eq!(
            anonymize_token(&token).token,
            "my_project.eu:dev_env.abcdef****123456"
        );
    }

    #[test]
    fn anonymize_token_fully_redacts_unrecognized_tokens() {
        for token in [
            "opaque-secret",
            "*.development:trusted-secret",
            "*:development.short",
            "*:development.123456789012",
            "*:development.秘密秘密秘密秘密",
            "*:development.v2_selector_abcdefghijklmnopqrstuvwxyz123456",
        ] {
            let token = EdgeToken::no_project_or_environment(token);
            assert_eq!(anonymize_token(&token).token, "[redacted]");
        }
    }
}
