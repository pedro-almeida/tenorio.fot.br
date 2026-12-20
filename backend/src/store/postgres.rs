/*
[PT-BR]: Implementação PostgreSQL (SQLx) do GalleryStore para persistir metadados de galerias e seleções no fluxo Zorya Photo.
[EN-GB]: PostgreSQL (SQLx) implementation of GalleryStore persisting gallery metadata and selections for the Zorya Photo flow.
[AI-CTX]:
@llm-context: PostgreSQL store adapter at backend/src/store/postgres.rs.
@llm-invariant: Uses parameterized runtime queries (zero SQL injection, zero compile-time DB requirement).
@llm-security: Stores metadata only and never logs connection strings or client data.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::models::{
    GalleryItem, GalleryMetadata, SelectionRecord, SelectionsDocument, SubmitSelectionRequest,
    UpsertGalleryRequest, SELECTIONS_SCHEMA_VERSION,
};
use crate::store::{validate_and_normalize_selection, validate_gallery_request, GalleryStore};

#[derive(Clone)]
pub struct PgGalleryStore {
    pool: PgPool,
}

impl PgGalleryStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn migrate(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("./migrations").run(&self.pool).await
    }
}

#[async_trait]
impl GalleryStore for PgGalleryStore {
    async fn upsert_gallery(&self, req: UpsertGalleryRequest) -> Result<GalleryMetadata, ApiError> {
        validate_gallery_request(&req)?;
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO galleries (gallery_id, title, package_limit, items, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $5)
            ON CONFLICT (gallery_id) DO UPDATE SET
                title = EXCLUDED.title,
                package_limit = EXCLUDED.package_limit,
                items = EXCLUDED.items,
                updated_at = EXCLUDED.updated_at
            RETURNING gallery_id, title, package_limit, items, created_at, updated_at
            "#,
        )
        .bind(&req.gallery_id)
        .bind(&req.title)
        .bind(req.package_limit)
        .bind(Json(&req.items))
        .bind(now)
        .fetch_one(&self.pool)
        .await?;

        let items: Json<Vec<GalleryItem>> = row.try_get("items")?;
        Ok(GalleryMetadata {
            gallery_id: row.try_get("gallery_id")?,
            title: row.try_get("title")?,
            package_limit: row.try_get("package_limit")?,
            items: items.0,
            created_at: row.try_get::<DateTime<Utc>, _>("created_at")?,
            updated_at: row.try_get::<DateTime<Utc>, _>("updated_at")?,
        })
    }

    async fn get_gallery(&self, gallery_id: &str) -> Result<Option<GalleryMetadata>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT gallery_id, title, package_limit, items, created_at, updated_at
            FROM galleries
            WHERE gallery_id = $1
            "#,
        )
        .bind(gallery_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let items: Json<Vec<GalleryItem>> = row.try_get("items")?;
        Ok(Some(GalleryMetadata {
            gallery_id: row.try_get("gallery_id")?,
            title: row.try_get("title")?,
            package_limit: row.try_get("package_limit")?,
            items: items.0,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        }))
    }

    async fn submit_selection(
        &self,
        gallery_id: &str,
        req: SubmitSelectionRequest,
    ) -> Result<SelectionRecord, ApiError> {
        let gallery = self
            .get_gallery(gallery_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        let (selected_ids, selected_count, extra_count) =
            validate_and_normalize_selection(&gallery, &req)?;

        let selection_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO selections (
                selection_id, gallery_id, client_ref, selected_ids,
                selected_count, extra_count, notes, submitted_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING selection_id, gallery_id, client_ref, selected_ids,
                      selected_count, extra_count, notes, submitted_at
            "#,
        )
        .bind(selection_id)
        .bind(gallery_id)
        .bind(&req.client_ref)
        .bind(Json(&selected_ids))
        .bind(selected_count)
        .bind(extra_count)
        .bind(&req.notes)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;

        let stored_ids: Json<Vec<String>> = row.try_get("selected_ids")?;
        Ok(SelectionRecord {
            selection_id: row.try_get("selection_id")?,
            gallery_id: row.try_get("gallery_id")?,
            client_ref: row.try_get("client_ref")?,
            selected_ids: stored_ids.0,
            selected_count: row.try_get("selected_count")?,
            extra_count: row.try_get("extra_count")?,
            notes: row.try_get("notes")?,
            submitted_at: row.try_get("submitted_at")?,
        })
    }

    async fn get_selections_document(
        &self,
        gallery_id: &str,
    ) -> Result<Option<SelectionsDocument>, ApiError> {
        let Some(gallery) = self.get_gallery(gallery_id).await? else {
            return Ok(None);
        };

        let rows = sqlx::query(
            r#"
            SELECT selection_id, gallery_id, client_ref, selected_ids,
                   selected_count, extra_count, notes, submitted_at
            FROM selections
            WHERE gallery_id = $1
            ORDER BY submitted_at DESC
            "#,
        )
        .bind(gallery_id)
        .fetch_all(&self.pool)
        .await?;

        let mut history = Vec::with_capacity(rows.len());
        for row in rows {
            let stored_ids: Json<Vec<String>> = row.try_get("selected_ids")?;
            history.push(SelectionRecord {
                selection_id: row.try_get("selection_id")?,
                gallery_id: row.try_get("gallery_id")?,
                client_ref: row.try_get("client_ref")?,
                selected_ids: stored_ids.0,
                selected_count: row.try_get("selected_count")?,
                extra_count: row.try_get("extra_count")?,
                notes: row.try_get("notes")?,
                submitted_at: row.try_get("submitted_at")?,
            });
        }
        let latest_selection = history.first().cloned();
        Ok(Some(SelectionsDocument {
            schema_version: SELECTIONS_SCHEMA_VERSION.to_string(),
            gallery_id: gallery.gallery_id,
            title: gallery.title,
            package_limit: gallery.package_limit,
            latest_selection,
            history,
        }))
    }
}
