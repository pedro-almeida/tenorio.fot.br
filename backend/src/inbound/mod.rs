/*
[PT-BR]: Módulo de entrada (inbound) local e prontidão de piloto Tenório com leads sintéticos, detecção de duplicidade, fila do operador e checklist de piloto.
[EN-GB]: Tenório local inbound lead capture and pilot readiness module with synthetic leads, duplicate detection, operator queue, and pilot onboarding checklist.
[AI-CTX]:
@llm-context: Isolated Tenório inbound module root at backend/src/inbound/mod.rs.
@llm-invariant: Synthetic records only; zero literal contact data (email/phone/CPF), zero outbound messaging, zero analytics trackers, zero payments.
@llm-workflow: Exposes models, InMemory/PostgreSQL stores, and Axum routes for /api/v1/inbound endpoints.
*/

pub mod models;
pub mod postgres;
pub mod routes;
pub mod store;
