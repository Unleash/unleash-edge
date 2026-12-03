use std::fmt;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

const V2_SELECTOR_LENGTH: usize = 22;

/// A v1 key is the selector Unleash stores in `api_tokens.selector`, so the
/// server can match it without Edge sending the secret.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TokenKey(Arc<str>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSelector;

impl fmt::Display for InvalidSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a v2 token selector is {V2_SELECTOR_LENGTH} base64url characters"
        )
    }
}

impl std::error::Error for InvalidSelector {}

impl TokenKey {
    pub fn from_v1_secret(secret: &str) -> Self {
        let selector = URL_SAFE_NO_PAD.encode(Sha256::digest(secret.as_bytes()));
        Self(format!("v1:{selector}").into())
    }

    pub fn from_v2_selector(selector: &str) -> Result<Self, InvalidSelector> {
        let is_base64url = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if selector.len() != V2_SELECTOR_LENGTH || !selector.chars().all(is_base64url) {
            return Err(InvalidSelector);
        }
        Ok(Self(format!("v2:{selector}").into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_key_matches_unleash_selector_for_the_same_secret() {
        // Node: createHash('sha256').update(secret).digest('base64url')
        let key = TokenKey::from_v1_secret("default:development.unleash-insecure-api-token");

        assert_eq!(
            key.as_str(),
            "v1:zhXJuOjgHZYuIq5hOJj6ACVMHxY9DKhE2xzBrL0epCE"
        );
    }

    #[test]
    fn v1_key_hashes_backslashes_and_non_ascii_without_escaping() {
        // Same Node call as above.
        let key = TokenKey::from_v1_secret("*:production.back\\slash-\\x00-ñ");

        assert_eq!(
            key.as_str(),
            "v1:GrZaR1PGHJkIMdRpBZqruBiIhRReWQ_qp9nuT58Yxg4"
        );
    }

    #[test]
    fn v2_key_prefixes_a_valid_selector() {
        let key = TokenKey::from_v2_selector("Q2hhbmdlTWVQbGVhc2VYWQ").unwrap();

        assert_eq!(key.as_str(), "v2:Q2hhbmdlTWVQbGVhc2VYWQ");
    }

    #[test]
    fn v2_key_rejects_wrong_length_and_non_base64url_characters() {
        assert_eq!(TokenKey::from_v2_selector(""), Err(InvalidSelector));
        assert_eq!(
            TokenKey::from_v2_selector("Q2hhbmdlTWVQbGVhc2VYW"),
            Err(InvalidSelector)
        );
        assert_eq!(
            TokenKey::from_v2_selector("Q2hhbmdlTWVQbGVhc2VYWQQ"),
            Err(InvalidSelector)
        );
        assert_eq!(
            TokenKey::from_v2_selector("Q2hhbmdlTWVQbGVhc2VYW+"),
            Err(InvalidSelector)
        );
        assert_eq!(
            TokenKey::from_v2_selector("Q2hhbmdlTWVQbGVhc2VYW="),
            Err(InvalidSelector)
        );
    }
}
