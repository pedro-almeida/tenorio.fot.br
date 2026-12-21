/*
[PT-BR]: Rotas HTTP Axum públicas de leitura do catálogo (JSON e CSV Meta) e rotas protegidas exclusivas de owner para escrita e auditoria.
[EN-GB]: Axum HTTP routes for public catalog reads (JSON and Meta CSV) and owner-only protected writes and audit history.
[AI-CTX]:
@llm-context: Catalog HTTP routing layer at backend/src/catalog/routes.rs.
@llm-invariant: Public routes require no cookie, gallery token, or CSRF header and return short cache headers plus versioned ETag; Meta CSV fails closed with 503 if CATALOG_META_IMAGE_URL is unset or invalid.
@llm-security: Protected write and audit endpoints require authenticated owner role (401 unauthenticated, 403 member/viewer or missing CSRF header).
*/

use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;

use crate::auth::models::AuthenticatedSession;
use crate::catalog::models::{
    render_meta_catalog_csv, CatalogActor, CatalogAuditResponse, PublicCatalogResponse,
    UpdateCatalogItemRequest, UpdateCatalogProfileRequest,
};
use crate::error::ApiError;
use crate::routes::AppState;

pub const PUBLIC_CATALOG_JSON_PATH: &str = "/api/publico/catalogo";
pub const PUBLIC_CATALOG_META_CSV_PATH: &str = "/api/publico/catalogo-meta.csv";
pub const PUBLIC_CATALOG_CACHE_CONTROL: &str = "public, max-age=60, stale-while-revalidate=300";

#[derive(Debug, Default, Deserialize)]
struct AuditQuery {
    #[serde(default)]
    limit: Option<i64>,
}

pub fn public_catalog_routes() -> Router<AppState> {
    Router::new()
        .route(PUBLIC_CATALOG_JSON_PATH, get(get_public_catalog))
        .route(
            PUBLIC_CATALOG_META_CSV_PATH,
            get(get_public_catalog_meta_csv),
        )
}

pub fn protected_catalog_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/catalogo/itens/{item_id}", put(update_catalog_item))
        .route("/api/v1/catalogo/perfil", put(update_catalog_profile))
        .route("/api/v1/catalogo/auditoria", get(list_catalog_audit))
}

async fn get_public_catalog(
    State(state): State<AppState>,
) -> Result<(HeaderMap, Json<PublicCatalogResponse>), ApiError> {
    let catalog = state.catalog.get_public_catalog().await?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(PUBLIC_CATALOG_CACHE_CONTROL),
    );
    if let Ok(etag) = HeaderValue::from_str(&format!("\"catalogo-v{}\"", catalog.version)) {
        headers.insert(header::ETAG, etag);
    }
    Ok((headers, Json(catalog)))
}

async fn get_public_catalog_meta_csv(State(state): State<AppState>) -> Result<Response, ApiError> {
    let image_url = state.catalog_config.validated_meta_image_url()?;
    let catalog = state.catalog.get_public_catalog().await?;
    let csv_body = render_meta_catalog_csv(&catalog, image_url);

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(PUBLIC_CATALOG_CACHE_CONTROL),
    );
    if let Ok(etag) = HeaderValue::from_str(&format!("\"catalogo-meta-v{}\"", catalog.version)) {
        headers.insert(header::ETAG, etag);
    }

    Ok((StatusCode::OK, headers, csv_body).into_response())
}

async fn update_catalog_item(
    State(state): State<AppState>,
    Path(item_id): Path<String>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<UpdateCatalogItemRequest>,
) -> Result<Json<PublicCatalogResponse>, ApiError> {
    let actor = CatalogActor {
        user_id: session.user.user_id,
        username: session.user.username,
    };
    let updated = state.catalog.update_item(&item_id, req, &actor).await?;
    Ok(Json(updated))
}

async fn update_catalog_profile(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<UpdateCatalogProfileRequest>,
) -> Result<Json<PublicCatalogResponse>, ApiError> {
    let actor = CatalogActor {
        user_id: session.user.user_id,
        username: session.user.username,
    };
    let updated = state.catalog.update_profile(req, &actor).await?;
    Ok(Json(updated))
}

async fn list_catalog_audit(
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<CatalogAuditResponse>, ApiError> {
    let limit = query.limit.unwrap_or(50);
    let entries = state.catalog.list_audit(limit).await?;
    Ok(Json(CatalogAuditResponse { entries }))
}
