/*
[PT-BR]: Tipos de erro da API HTTP garantindo respostas JSON seguras sem vazamento de segredos ou detalhes internos.
[EN-GB]: HTTP API error types ensuring safe JSON responses without leaking secrets or internal details.
[AI-CTX]:
@llm-context: Error mapping module at backend/src/error.rs.
@llm-invariant: Never expose credentials, tokens, or raw database connection strings in HTTP error payloads.
@llm-security: Converts internal errors into sanitized JSON responses.
*/

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("resource not found: {0}")]
    NotFound(String),
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("too many requests: {0}")]
    TooManyRequests(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("database error")]
    Database(#[from] sqlx::Error),
    #[error("ai provider error: {0}")]
    AiProvider(String),
    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),
    #[error("internal server error")]
    Internal(String),
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            ApiError::NotFound(msg) => (StatusCode::NOT_FOUND, msg),
            ApiError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg),
            ApiError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg),
            ApiError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg),
            ApiError::TooManyRequests(msg) => (StatusCode::TOO_MANY_REQUESTS, msg),
            ApiError::Conflict(msg) => (StatusCode::CONFLICT, msg),
            ApiError::Database(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "database operation failed".to_string(),
            ),
            ApiError::AiProvider(_) => (
                StatusCode::BAD_GATEWAY,
                "ai provider request failed".to_string(),
            ),
            ApiError::ServiceUnavailable(msg) => (StatusCode::SERVICE_UNAVAILABLE, msg),
            ApiError::Internal(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal server error".to_string(),
            ),
        };
        (status, Json(ErrorBody { error: message })).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[tokio::test]
    async fn internal_database_and_provider_errors_never_leak_secrets_or_details() {
        let cases = [
            ApiError::Internal(
                "postgres://syn_user:syn_secret_pass_99@db.internal:5432/prod".to_string(),
            ),
            ApiError::AiProvider(
                "Bearer syn_sk_live_999 failed against https://internal.example.invalid"
                    .to_string(),
            ),
        ];

        for err in cases {
            let response = err.into_response();
            assert!(response.status().is_server_error());
            let body = to_bytes(response.into_body(), 4096)
                .await
                .expect("read error body");
            let text = String::from_utf8_lossy(&body);
            assert!(!text.contains("syn_secret_pass_99"));
            assert!(!text.contains("syn_sk_live_999"));
            assert!(!text.contains("internal.example.invalid"));
            assert!(!text.contains("db.internal"));
        }
    }
}
