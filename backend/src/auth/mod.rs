/*
[PT-BR]: Módulo de autenticação e autorização RBAC (usuários, senhas Argon2id, sessões opacas, middleware e rotas).
[EN-GB]: Authentication and RBAC authorisation module (users, Argon2id passwords, opaque sessions, middleware, and routes).
[AI-CTX]:
@llm-context: Auth module entrypoint at backend/src/auth/mod.rs.
@llm-invariant: Exports auth models, password/token helpers, stores, middleware, and HTTP route builders without leaking secrets.
@llm-security: Enforces fail-closed authentication and role-based access control across all protected API routes.
*/

pub mod middleware;
pub mod models;
pub mod password;
pub mod postgres;
pub mod routes;
pub mod second_factor;
pub mod store;
