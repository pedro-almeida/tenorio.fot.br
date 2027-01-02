/*
[PT-BR]: Módulo do gateway WhatsApp IA em modo mock (webhooks Cloud API, persistência, rascunhos de IA e outbox simulado).
[EN-GB]: WhatsApp AI gateway module in mock mode (Cloud API webhooks, persistence, AI drafts, and simulated outbox).
[AI-CTX]:
@llm-context: WhatsApp gateway module root at backend/src/whatsapp/mod.rs.
@llm-invariant: Default-OFF live sends; mock-only outbound; zero real secrets or PII in code or logs.
@llm-security: Enforces constant-time verify_token and X-Hub-Signature-256 HMAC-SHA256 validation over raw bytes.
*/

pub mod models;
pub mod phase2_guards;
pub mod postgres;
pub mod routes;
pub mod security;
pub mod sender;
pub mod store;
