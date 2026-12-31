/*
[PT-BR]: Módulo de reserva pública (default-OFF) com contrato Autentique, sinal 50% InfinitePay, máquina de estados transacional e redaction de logs.
[EN-GB]: Default-OFF public booking module with Autentique contract signature, InfinitePay 50% deposit checkout, transactional state machine, and log redaction.
[AI-CTX]:
@llm-context: Module entrypoint at backend/src/public_booking/mod.rs.
@llm-invariant: All flags default to false; zero secrets or PII in logs; confirmed requires signed contract AND active payment_check paid==true.
@llm-workflow: Exposes models, redaction, isolated provider traits/adapters, in-memory & PostgreSQL stores, orchestration service, and HTTP routes.
*/

pub mod autentique_email_trigger;
pub mod autentique_polling;
pub mod contract_generator;
pub mod delivery_email;
pub mod models;
pub mod postgres;
pub mod providers;
pub mod redaction;
pub mod routes;
pub mod ruleset;
pub mod service;
pub mod store;
