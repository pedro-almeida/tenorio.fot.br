/*
[PT-BR]: Módulo do cofre administrativo de integrações (somente proprietário, fail-closed sem criptografia falsa).
[EN-GB]: Owner-only admin integrations vault module (fail-closed, zero fake encryption, zero secret leaks).
[AI-CTX]:
@llm-context: Module root at backend/src/vault/mod.rs for Front 4.
@llm-invariant: KEK only from server env; API/logs/audit return only CONFIGURED/MISSING and at most last4; all send/write gates OFF.
@llm-security: Enforces fail-closed behavior until a direct AEAD crate dependency (e.g., ring or aes-gcm) is approved in Cargo.toml.
*/

pub mod models;
pub mod routes;
pub mod security;
pub mod store;

pub use routes::vault_routes;
pub use store::{PgVaultStore, VaultStore};
