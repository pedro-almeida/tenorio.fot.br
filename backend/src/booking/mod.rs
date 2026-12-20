/*
[PT-BR]: Módulo da primeira fatia de reservas do Mistse (recursos, janelas de disponibilidade, reservas com conflito e IA desabilitada por padrão).
[EN-GB]: Module for the first Mistse booking slice (resources, availability windows, conflict-checked reservations, and disabled-by-default AI).
[AI-CTX]:
@llm-context: Booking module root at backend/src/booking/mod.rs.
@llm-invariant: Zero third-party copied code; zero payments; zero personal, client, or work data; AI suggestions strictly disabled by default.
@llm-workflow: Exports models, storage trait/in-memory adapter, PostgreSQL adapter, and Axum routes.
*/

pub mod models;
pub mod postgres;
pub mod routes;
pub mod store;
