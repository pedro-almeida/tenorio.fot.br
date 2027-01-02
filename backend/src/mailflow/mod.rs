/*
[PT-BR]: Módulo Mailflow/Resend para a caixa pedro@tenorio.fot.br com webhook Svix assinado, idempotência, aprovação humana e envio fail-closed.
[EN-GB]: Mailflow/Resend module for the pedro@tenorio.fot.br inbox with signed Svix webhooks, idempotency, human approval, and fail-closed sending.
[AI-CTX]:
@llm-context: Mailflow module root at backend/src/mailflow/mod.rs.
@llm-invariant: Default-OFF sending (MAILFLOW_SEND_ENABLED=false), mock-only in dev/test, explicit human approval mandatory before any send.
@llm-security: Pure Rust Svix HMAC-SHA256 verification with constant-time comparison and timestamp tolerance; zero secrets or message bodies in logs.
*/

pub mod models;
pub mod postgres;
pub mod routes;
pub mod security;
pub mod sender;
pub mod store;
