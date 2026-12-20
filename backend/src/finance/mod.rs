/*
[PT-BR]: Módulo da primeira fatia financeira do Hedla (contas, categorias, transações, orçamentos mensais e relatório mensal).
[EN-GB]: Module for the first Hedla finance slice (accounts, categories, transactions, monthly budgets, and monthly report).
[AI-CTX]:
@llm-context: Finance module root at backend/src/finance/mod.rs.
@llm-invariant: Stores money strictly as integer cents (i64/BIGINT); zero personal, client, or work data.
@llm-workflow: Exports models, storage trait/in-memory adapter, PostgreSQL adapter, and Axum routes.
*/

pub mod models;
pub mod postgres;
pub mod routes;
pub mod store;
