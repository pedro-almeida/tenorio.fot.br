/*
[PT-BR]: Camada de IA agnóstica a provedor com suporte a chaves via variável de ambiente, cofre local ou IA local (sem lock-in).
[EN-GB]: Provider-agnostic AI layer supporting user-supplied keys via environment variables, local vault files, or local AI (no vendor lock-in).
[AI-CTX]:
@llm-context: AI provider abstraction at backend/src/ai/mod.rs.
@llm-invariant: Secrets are never committed, never logged, and always redacted in Debug output.
@llm-security: Supports env-var or local-vault key resolution and defaults to offline LocalDeterministicProvider.
*/

pub mod local_noop;
pub mod openai_compat;

use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ai::local_noop::LocalDeterministicProvider;
use crate::ai::openai_compat::OpenAiCompatibleProvider;

#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Debug, Clone)]
pub enum SecretSource {
    EnvVar(String),
    LocalVaultFile { path: PathBuf, key: String },
    None,
}

#[derive(Debug, Error)]
pub enum AiError {
    #[error("missing secret environment variable: {0}")]
    MissingEnvVar(String),
    #[error("failed to read local vault file")]
    VaultRead(#[from] std::io::Error),
    #[error("missing key '{0}' in local vault file")]
    MissingVaultKey(String),
    #[error("invalid ai configuration: {0}")]
    Config(String),
    #[error("provider request failed: {0}")]
    Provider(String),
}

pub fn resolve_secret(source: &SecretSource) -> Result<Option<SecretValue>, AiError> {
    match source {
        SecretSource::None => Ok(None),
        SecretSource::EnvVar(name) => {
            let val = std::env::var(name).map_err(|_| AiError::MissingEnvVar(name.clone()))?;
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Err(AiError::MissingEnvVar(name.clone()));
            }
            Ok(Some(SecretValue::new(trimmed.to_string())))
        }
        SecretSource::LocalVaultFile { path, key } => {
            let raw = fs::read_to_string(path)?;
            if raw.trim_start().starts_with('{') {
                let parsed: serde_json::Value = serde_json::from_str(&raw)
                    .map_err(|e| AiError::Config(format!("invalid JSON vault: {e}")))?;
                if let Some(value) = parsed.get(key).and_then(|v| v.as_str()) {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        return Ok(Some(SecretValue::new(trimmed.to_string())));
                    }
                }
                return Err(AiError::MissingVaultKey(key.clone()));
            }
            for line in raw.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = trimmed.split_once('=') {
                    if k.trim() == key {
                        let val = v.trim().trim_matches('"').trim_matches('\'');
                        if !val.is_empty() {
                            return Ok(Some(SecretValue::new(val.to_string())));
                        }
                    }
                }
            }
            Err(AiError::MissingVaultKey(key.clone()))
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AiRequest {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AiResponse {
    pub provider: String,
    pub model: String,
    pub output: String,
}

#[async_trait]
pub trait AiProvider: Send + Sync {
    fn name(&self) -> &str;
    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError>;
}

#[derive(Debug, Clone)]
pub enum AiProviderConfig {
    Local,
    OpenAiCompatible {
        base_url: String,
        model: String,
        api_key_source: SecretSource,
    },
}

pub fn build_provider(config: AiProviderConfig) -> Result<Arc<dyn AiProvider>, AiError> {
    match config {
        AiProviderConfig::Local => Ok(Arc::new(LocalDeterministicProvider)),
        AiProviderConfig::OpenAiCompatible {
            base_url,
            model,
            api_key_source,
        } => {
            let api_key = resolve_secret(&api_key_source)?;
            Ok(Arc::new(OpenAiCompatibleProvider::new(
                base_url, model, api_key,
            )?))
        }
    }
}

pub fn build_provider_from_env() -> Result<Arc<dyn AiProvider>, AiError> {
    let provider = std::env::var("AI_PROVIDER")
        .unwrap_or_else(|_| "local".to_string())
        .to_lowercase();
    match provider.as_str() {
        "local" | "" => build_provider(AiProviderConfig::Local),
        "openai-compatible" => {
            let base_url = std::env::var("AI_BASE_URL")
                .map_err(|_| AiError::Config("AI_BASE_URL is required".to_string()))?;
            let model = std::env::var("AI_MODEL")
                .map_err(|_| AiError::Config("AI_MODEL is required".to_string()))?;
            let api_key_source = if let Ok(env_name) = std::env::var("AI_API_KEY_ENV") {
                SecretSource::EnvVar(env_name)
            } else if let (Ok(path), Ok(key)) = (
                std::env::var("AI_VAULT_FILE"),
                std::env::var("AI_VAULT_KEY"),
            ) {
                SecretSource::LocalVaultFile {
                    path: PathBuf::from(path),
                    key,
                }
            } else {
                SecretSource::None
            };
            build_provider(AiProviderConfig::OpenAiCompatible {
                base_url,
                model,
                api_key_source,
            })
        }
        other => Err(AiError::Config(format!("unsupported AI_PROVIDER: {other}"))),
    }
}

pub fn ai_enabled_from_env() -> bool {
    match std::env::var("AI_ASSIST_ENABLED") {
        Ok(value) => matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        Err(_) => false,
    }
}
