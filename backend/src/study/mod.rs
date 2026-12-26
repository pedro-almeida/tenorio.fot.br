/*
[PT-BR]: Módulo da primeira fatia de estudos do Svitlo (notas, cartões, agendamento FSRS-like explicável, fila de hoje e busca).
[EN-GB]: Module for the first Svitlo study slice (notes, cards, explainable FSRS-like scheduler, today's queue, and search).
[AI-CTX]:
@llm-context: Study module root at backend/src/study/mod.rs.
@llm-invariant: Zero third-party copied code; zero personal, client, or work data; AI suggestions strictly disabled by default.
@llm-workflow: Exports models, scheduler, storage trait/in-memory adapter, PostgreSQL adapter, and Axum routes.
*/

pub mod grounding;
pub mod models;
pub mod postgres;
pub mod routes;
pub mod scheduler;
pub mod store;
pub mod synthesis;
