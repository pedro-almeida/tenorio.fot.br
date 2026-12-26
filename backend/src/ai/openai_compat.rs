/*
[PT-BR]: Adaptador OpenAI-compatível sem lock-in de fornecedor (Ollama, vLLM, LM Studio, OpenRouter, OpenAI ou Gemini compatível).
[EN-GB]: Vendor-neutral OpenAI-compatible AI adapter (works with Ollama, vLLM, LM Studio, OpenRouter, OpenAI, or Gemini-compat endpoints).
[AI-CTX]:
@llm-context: HTTP AI adapter at backend/src/ai/openai_compat.rs.
@llm-invariant: API key is optional (for local engines) and always wrapped in SecretValue.
@llm-security: Never logs authorization headers or secret values.
*/

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::ai::{AiError, AiProvider, AiRequest, AiResponse, SecretValue};

const DEFAULT_AI_CONNECT_TIMEOUT_SECS: u64 = 5;
const DEFAULT_AI_REQUEST_TIMEOUT_SECS: u64 = 15;

pub struct OpenAiCompatibleProvider {
    client: reqwest::Client,
    endpoint: String,
    model: String,
    api_key: Option<SecretValue>,
}

impl OpenAiCompatibleProvider {
    pub fn new(
        base_url: String,
        model: String,
        api_key: Option<SecretValue>,
    ) -> Result<Self, AiError> {
        let trimmed_base = base_url.trim().trim_end_matches('/');
        if trimmed_base.is_empty() {
            return Err(AiError::Config("base_url must not be empty".to_string()));
        }
        if model.trim().is_empty() {
            return Err(AiError::Config("model must not be empty".to_string()));
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(DEFAULT_AI_CONNECT_TIMEOUT_SECS))
            .timeout(Duration::from_secs(DEFAULT_AI_REQUEST_TIMEOUT_SECS))
            .build()
            .map_err(|_| AiError::Config("failed to initialize AI HTTP client".to_string()))?;
        Ok(Self {
            client,
            endpoint: format!("{trimmed_base}/chat/completions"),
            model,
            api_key,
        })
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: String,
}

#[async_trait]
impl AiProvider for OpenAiCompatibleProvider {
    fn name(&self) -> &str {
        "openai-compatible"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        let payload = ChatRequest {
            model: &self.model,
            messages: vec![ChatMessage {
                role: "user",
                content: &req.prompt,
            }],
            max_tokens: req.max_tokens,
        };
        let mut request = self.client.post(&self.endpoint).json(&payload);
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key.expose());
        }
        let resp = request
            .send()
            .await
            .map_err(|e| AiError::Provider(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(AiError::Provider(format!(
                "upstream returned status {}",
                resp.status()
            )));
        }
        let body: ChatResponse = resp
            .json()
            .await
            .map_err(|e| AiError::Provider(format!("invalid provider JSON: {e}")))?;
        let output = body
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .ok_or_else(|| AiError::Provider("empty choices array".to_string()))?;
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: self.model.clone(),
            output,
        })
    }
}
