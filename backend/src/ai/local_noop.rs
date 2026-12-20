/*
[PT-BR]: Provedor de IA local determinístico (offline, zero chave, zero chamada de rede) para desenvolvimento e testes sintéticos.
[EN-GB]: Deterministic local AI provider (offline, zero keys, zero network calls) for development and synthetic tests.
[AI-CTX]:
@llm-context: Default local AI adapter at backend/src/ai/local_noop.rs.
@llm-invariant: Performs zero outbound requests and requires zero credentials.
@llm-security: Safe default avoiding unintended external API spend or data egress.
*/

use async_trait::async_trait;

use crate::ai::{AiError, AiProvider, AiRequest, AiResponse};

#[derive(Debug, Default, Clone)]
pub struct LocalDeterministicProvider;

#[async_trait]
impl AiProvider for LocalDeterministicProvider {
    fn name(&self) -> &str {
        "local"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        let prompt = req.prompt.trim();
        if prompt.is_empty() {
            return Err(AiError::Config("prompt must not be empty".to_string()));
        }
        let preview: String = prompt.chars().take(120).collect();
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "local-deterministic-v1".to_string(),
            output: format!(
                "[local-ai] accepted prompt ({} chars): {preview}",
                prompt.len()
            ),
        })
    }
}
