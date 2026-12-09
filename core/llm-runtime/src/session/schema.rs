//! Strict Session, Message, Tool & Subagent Schema Contracts — mirrors `packages/schema/src/`.
//! Provides strongly-typed Rust structs and validation helpers for session state, tool payloads,
//! subagent envelopes, and provider protocols.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Idle,
    Running,
    Completed,
    Incomplete,
    Error,
    Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderProtocol {
    OpenAiCompatible,
    AnthropicMessages,
    GeminiGenerateContent,
    LocalCliBridge,
}

impl ProviderProtocol {
    /// Detects the native wire protocol from a base URL or provider identifier.
    pub fn detect(base_url: &str, provider_id: &str) -> Self {
        let lower_url = base_url.to_lowercase();
        let lower_id = provider_id.to_lowercase();
        if lower_url.contains("api.anthropic.com") && !lower_url.contains("/v1/chat") {
            Self::AnthropicMessages
        } else if lower_url.contains("generativelanguage.googleapis.com")
            && !lower_url.contains("/openai")
        {
            Self::GeminiGenerateContent
        } else if lower_id == "local-cli" || lower_id == "antigravity" {
            Self::LocalCliBridge
        } else {
            Self::OpenAiCompatible
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_provider_protocol() {
        assert_eq!(
            ProviderProtocol::detect("https://api.anthropic.com/v1", "anthropic"),
            ProviderProtocol::AnthropicMessages
        );
        assert_eq!(
            ProviderProtocol::detect("https://generativelanguage.googleapis.com/v1beta", "google"),
            ProviderProtocol::GeminiGenerateContent
        );
        assert_eq!(
            ProviderProtocol::detect("https://api.openai.com/v1", "openai"),
            ProviderProtocol::OpenAiCompatible
        );
    }
}
