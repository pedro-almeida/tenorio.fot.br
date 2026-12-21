/*
[PT-BR]: Módulo do catálogo público como fonte única (perfil, pacotes e foto extra em centavos inteiros, CSV Meta e auditoria de alterações).
[EN-GB]: Public catalog single-source-of-truth module (profile, integer-cent packages and extra photo, Meta CSV feed, and change audit log).
[AI-CTX]:
@llm-context: Catalog module root at backend/src/catalog/mod.rs.
@llm-invariant: Stores all prices strictly as positive i64 integer cents; public read endpoints never expose private or audit fields; writes require owner role.
@llm-workflow: Exports models, storage trait/in-memory adapter, PostgreSQL adapter, and Axum routes.
*/

pub mod models;
pub mod postgres;
pub mod routes;
pub mod store;
