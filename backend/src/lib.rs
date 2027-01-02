/*
[PT-BR]: Ponto de biblioteca do crate tenorio-zorya-backend expondo módulos de armazenamento, IA, rotas e modelos.
[EN-GB]: Library entrypoint for tenorio-zorya-backend exposing store, AI, routes, and models modules.
[AI-CTX]:
@llm-context: Crate library root at backend/src/lib.rs.
@llm-invariant: Exposes pure library API so acceptance tests can run with in-memory or PostgreSQL backends.
@llm-workflow: Re-exports core backend modules.
*/

pub mod ai;
pub mod autentique;
pub mod auth;
pub mod booking;
pub mod catalog;
pub mod db;
pub mod error;
pub mod finance;
pub mod inbound;
pub mod jobs;
pub mod mailflow;
pub mod models;
pub mod public_booking;
pub mod routes;
pub mod security;
pub mod store;
pub mod study;
pub mod vault;
pub mod whatsapp;
