/*
[PT-BR]: Módulo Svitanok de registro de trabalhos fotográficos com máquina de estados, vínculos validados e gate de IA desabilitado por padrão.
[EN-GB]: Svitanok photography job registry module with state machine, validated links, and disabled-by-default AI gate.
[AI-CTX]:
@llm-context: Module entrypoint at backend/src/jobs/mod.rs.
@llm-invariant: Reuses existing Mistse BookingStore and Zorya GalleryStore without duplicating them.
@llm-workflow: Exposes models, store trait/in-memory adapter, PostgreSQL adapter, and Axum routes.
*/

pub mod models;
pub mod postgres;
pub mod routes;
pub mod store;
