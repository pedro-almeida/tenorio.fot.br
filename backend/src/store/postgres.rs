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

use std::collections::HashSet;

use crate::error::ApiError;
use crate::models::{
    CreatePrintReleaseRequest, CreateSyntheticMediaRequest, DecidePublicationApprovalRequest,
    DownloadFormat, DownloadRecord, EditQueueStatus, GalleryItem, GalleryMetadata,
    PrintReleaseRecord, PublicationApprovalRecord, PublicationApprovalStatus,
    RecordDownloadRequest, RequestPublicationApprovalRequest, SelectionRecord, SelectionsDocument,
    SubmitSelectionRequest, SyntheticMediaRecord, UpdateEditQueueRequest, UpsertGalleryRequest,
    SELECTIONS_SCHEMA_VERSION,
};
use crate::store::{
    reject_literal_pii, validate_and_normalize_selection, validate_gallery_request,
    validate_print_release_request, validate_publication_approval_request,
    validate_publication_decision_request, validate_synthetic_media_request, GalleryStore,
};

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

    async fn create_synthetic_media(
        &self,
        gallery_id: &str,
        req: CreateSyntheticMediaRequest,
    ) -> Result<SyntheticMediaRecord, ApiError> {
        let gallery = self
            .get_gallery(gallery_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        validate_synthetic_media_request(&gallery, &req)?;

        let media_id = Uuid::new_v4();
        let now = Utc::now();
        let watermark = req
            .watermark_profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("proof_grid");
        let editor_notes = req
            .editor_notes
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let assigned_editor = req
            .assigned_editor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let row = sqlx::query(
            r#"
            INSERT INTO zorya_media_records (
                media_id, gallery_id, item_id, synthetic_ref, filename, mime_type,
                width_px, height_px, checksum_sha256, watermark_profile, edit_status,
                editor_notes, assigned_editor, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'queued', $11, $12, $13, $13)
            RETURNING media_id, gallery_id, item_id, synthetic_ref, filename, mime_type,
                      width_px, height_px, checksum_sha256, watermark_profile, edit_status,
                      editor_notes, assigned_editor, created_at, updated_at
            "#,
        )
        .bind(media_id)
        .bind(gallery_id)
        .bind(&req.item_id)
        .bind(req.synthetic_ref.trim())
        .bind(req.filename.trim())
        .bind(req.mime_type.trim())
        .bind(req.width_px)
        .bind(req.height_px)
        .bind(req.checksum_sha256.trim().to_ascii_lowercase())
        .bind(watermark)
        .bind(editor_notes)
        .bind(assigned_editor)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(|err| {
            if let sqlx::Error::Database(db_err) = &err {
                if db_err.code().as_deref() == Some("23505") {
                    return ApiError::Conflict(format!(
                        "synthetic media record already exists for item_id '{}'",
                        req.item_id
                    ));
                }
            }
            ApiError::Database(err)
        })?;

        row_to_synthetic_media(&row)
    }

    async fn list_synthetic_media(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<SyntheticMediaRecord>, ApiError> {
        if self.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT media_id, gallery_id, item_id, synthetic_ref, filename, mime_type,
                   width_px, height_px, checksum_sha256, watermark_profile, edit_status,
                   editor_notes, assigned_editor, created_at, updated_at
            FROM zorya_media_records
            WHERE gallery_id = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(gallery_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_synthetic_media).collect()
    }

    async fn update_edit_queue(
        &self,
        gallery_id: &str,
        media_id: Uuid,
        req: UpdateEditQueueRequest,
    ) -> Result<SyntheticMediaRecord, ApiError> {
        if let Some(ref notes) = req.editor_notes {
            reject_literal_pii("editor_notes", notes)?;
        }
        if let Some(ref editor) = req.assigned_editor {
            reject_literal_pii("assigned_editor", editor)?;
        }
        let now = Utc::now();
        let notes_opt = req
            .editor_notes
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let editor_opt = req
            .assigned_editor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let row = sqlx::query(
            r#"
            UPDATE zorya_media_records
            SET edit_status = $1,
                editor_notes = COALESCE($2, editor_notes),
                assigned_editor = COALESCE($3, assigned_editor),
                updated_at = $4
            WHERE gallery_id = $5 AND media_id = $6
            RETURNING media_id, gallery_id, item_id, synthetic_ref, filename, mime_type,
                      width_px, height_px, checksum_sha256, watermark_profile, edit_status,
                      editor_notes, assigned_editor, created_at, updated_at
            "#,
        )
        .bind(req.edit_status.as_str())
        .bind(notes_opt)
        .bind(editor_opt)
        .bind(now)
        .bind(gallery_id)
        .bind(media_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("synthetic media record not found".to_string()))?;

        row_to_synthetic_media(&row)
    }

    async fn record_download(
        &self,
        gallery_id: &str,
        actor_role: &str,
        actor_ref: &str,
        req: RecordDownloadRequest,
    ) -> Result<DownloadRecord, ApiError> {
        let exists: Option<Uuid> = sqlx::query_scalar(
            "SELECT media_id FROM zorya_media_records WHERE gallery_id = $1 AND media_id = $2",
        )
        .bind(gallery_id)
        .bind(req.media_id)
        .fetch_optional(&self.pool)
        .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound(
                "synthetic media record not found in gallery".to_string(),
            ));
        }

        let download_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO zorya_download_records (
                download_id, gallery_id, media_id, actor_role, actor_ref, format, recorded_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING download_id, gallery_id, media_id, actor_role, actor_ref, format, recorded_at
            "#,
        )
        .bind(download_id)
        .bind(gallery_id)
        .bind(req.media_id)
        .bind(actor_role)
        .bind(actor_ref)
        .bind(req.format.as_str())
        .bind(now)
        .fetch_one(&self.pool)
        .await?;

        row_to_download(&row)
    }

    async fn list_downloads(&self, gallery_id: &str) -> Result<Vec<DownloadRecord>, ApiError> {
        if self.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT download_id, gallery_id, media_id, actor_role, actor_ref, format, recorded_at
            FROM zorya_download_records
            WHERE gallery_id = $1
            ORDER BY recorded_at DESC
            "#,
        )
        .bind(gallery_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_download).collect()
    }

    async fn create_print_release(
        &self,
        gallery_id: &str,
        issued_by: &str,
        req: CreatePrintReleaseRequest,
    ) -> Result<PrintReleaseRecord, ApiError> {
        validate_print_release_request(&req)?;
        let media = self.list_synthetic_media(gallery_id).await?;
        let known_ids: HashSet<Uuid> = media.iter().map(|m| m.media_id).collect();
        for id in &req.allowed_media_ids {
            if !known_ids.contains(id) {
                return Err(ApiError::BadRequest(format!(
                    "unknown media_id '{id}' in print release"
                )));
            }
        }

        let release_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO zorya_print_releases (
                release_id, gallery_id, recipient_ref, allowed_media_ids,
                max_print_size, personal_use_only, issued_by, issued_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING release_id, gallery_id, recipient_ref, allowed_media_ids,
                      max_print_size, personal_use_only, issued_by, issued_at, revoked_at
            "#,
        )
        .bind(release_id)
        .bind(gallery_id)
        .bind(req.recipient_ref.trim())
        .bind(Json(&req.allowed_media_ids))
        .bind(req.max_print_size.trim())
        .bind(req.personal_use_only)
        .bind(issued_by)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;

        row_to_print_release(&row)
    }

    async fn list_print_releases(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<PrintReleaseRecord>, ApiError> {
        if self.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT release_id, gallery_id, recipient_ref, allowed_media_ids,
                   max_print_size, personal_use_only, issued_by, issued_at, revoked_at
            FROM zorya_print_releases
            WHERE gallery_id = $1
            ORDER BY issued_at DESC
            "#,
        )
        .bind(gallery_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_print_release).collect()
    }

    async fn revoke_print_release(
        &self,
        gallery_id: &str,
        release_id: Uuid,
    ) -> Result<PrintReleaseRecord, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE zorya_print_releases
            SET revoked_at = COALESCE(revoked_at, NOW())
            WHERE gallery_id = $1 AND release_id = $2
            RETURNING release_id, gallery_id, recipient_ref, allowed_media_ids,
                      max_print_size, personal_use_only, issued_by, issued_at, revoked_at
            "#,
        )
        .bind(gallery_id)
        .bind(release_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("print release not found".to_string()))?;

        row_to_print_release(&row)
    }

    async fn request_publication_approval(
        &self,
        gallery_id: &str,
        requested_by: &str,
        req: RequestPublicationApprovalRequest,
    ) -> Result<PublicationApprovalRecord, ApiError> {
        validate_publication_approval_request(&req)?;
        let media = self.list_synthetic_media(gallery_id).await?;
        let known_ids: HashSet<Uuid> = media.iter().map(|m| m.media_id).collect();
        for id in &req.media_ids {
            if !known_ids.contains(id) {
                return Err(ApiError::BadRequest(format!(
                    "unknown media_id '{id}' in publication approval request"
                )));
            }
        }

        let approval_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO zorya_publication_approvals (
                approval_id, gallery_id, media_ids, status, auto_publish,
                requested_by, requested_at, explicit_human_confirmation
            )
            VALUES ($1, $2, $3, 'pending_human_approval', FALSE, $4, $5, FALSE)
            RETURNING approval_id, gallery_id, media_ids, status, auto_publish,
                      requested_by, requested_at, decided_by, decided_at,
                      human_decision_note, explicit_human_confirmation
            "#,
        )
        .bind(approval_id)
        .bind(gallery_id)
        .bind(Json(&req.media_ids))
        .bind(requested_by)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;

        row_to_publication_approval(&row)
    }

    async fn list_publication_approvals(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<PublicationApprovalRecord>, ApiError> {
        if self.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT approval_id, gallery_id, media_ids, status, auto_publish,
                   requested_by, requested_at, decided_by, decided_at,
                   human_decision_note, explicit_human_confirmation
            FROM zorya_publication_approvals
            WHERE gallery_id = $1
            ORDER BY requested_at DESC
            "#,
        )
        .bind(gallery_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_publication_approval).collect()
    }

    async fn decide_publication_approval(
        &self,
        gallery_id: &str,
        approval_id: Uuid,
        decided_by: &str,
        req: DecidePublicationApprovalRequest,
    ) -> Result<PublicationApprovalRecord, ApiError> {
        validate_publication_decision_request(&req)?;
        let next_status = if req.approve {
            PublicationApprovalStatus::ApprovedForManualPublish
        } else {
            PublicationApprovalStatus::Rejected
        };
        let now = Utc::now();

        let mut tx = self.pool.begin().await?;
        let existing_status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM zorya_publication_approvals WHERE gallery_id = $1 AND approval_id = $2 FOR UPDATE",
        )
        .bind(gallery_id)
        .bind(approval_id)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(current) = existing_status else {
            return Err(ApiError::NotFound(
                "publication approval not found".to_string(),
            ));
        };
        if current != PublicationApprovalStatus::PendingHumanApproval.as_str() {
            return Err(ApiError::Conflict(
                "publication approval has already been decided".to_string(),
            ));
        }

        let row = sqlx::query(
            r#"
            UPDATE zorya_publication_approvals
            SET status = $1,
                auto_publish = FALSE,
                decided_by = $2,
                decided_at = $3,
                human_decision_note = $4,
                explicit_human_confirmation = $5
            WHERE gallery_id = $6 AND approval_id = $7 AND status = 'pending_human_approval'
            RETURNING approval_id, gallery_id, media_ids, status, auto_publish,
                      requested_by, requested_at, decided_by, decided_at,
                      human_decision_note, explicit_human_confirmation
            "#,
        )
        .bind(next_status.as_str())
        .bind(decided_by)
        .bind(now)
        .bind(req.human_decision_note.trim())
        .bind(req.explicit_human_confirmation)
        .bind(gallery_id)
        .bind(approval_id)
        .fetch_one(&mut *tx)
        .await?;

        let approval = row_to_publication_approval(&row)?;
        tx.commit().await?;
        Ok(approval)
    }
}

fn row_to_synthetic_media(row: &sqlx::postgres::PgRow) -> Result<SyntheticMediaRecord, ApiError> {
    let raw_status: String = row.try_get("edit_status")?;
    let edit_status = EditQueueStatus::parse(&raw_status).unwrap_or(EditQueueStatus::Queued);
    Ok(SyntheticMediaRecord {
        media_id: row.try_get("media_id")?,
        gallery_id: row.try_get("gallery_id")?,
        item_id: row.try_get("item_id")?,
        synthetic_ref: row.try_get("synthetic_ref")?,
        filename: row.try_get("filename")?,
        mime_type: row.try_get("mime_type")?,
        width_px: row.try_get("width_px")?,
        height_px: row.try_get("height_px")?,
        checksum_sha256: row.try_get("checksum_sha256")?,
        watermark_profile: row.try_get("watermark_profile")?,
        edit_status,
        editor_notes: row.try_get("editor_notes")?,
        assigned_editor: row.try_get("assigned_editor")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn row_to_download(row: &sqlx::postgres::PgRow) -> Result<DownloadRecord, ApiError> {
    let raw_fmt: String = row.try_get("format")?;
    let format = DownloadFormat::parse(&raw_fmt).unwrap_or(DownloadFormat::WebProof);
    Ok(DownloadRecord {
        download_id: row.try_get("download_id")?,
        gallery_id: row.try_get("gallery_id")?,
        media_id: row.try_get("media_id")?,
        actor_role: row.try_get("actor_role")?,
        actor_ref: row.try_get("actor_ref")?,
        format,
        recorded_at: row.try_get("recorded_at")?,
    })
}

fn row_to_print_release(row: &sqlx::postgres::PgRow) -> Result<PrintReleaseRecord, ApiError> {
    let ids: Json<Vec<Uuid>> = row.try_get("allowed_media_ids")?;
    Ok(PrintReleaseRecord {
        release_id: row.try_get("release_id")?,
        gallery_id: row.try_get("gallery_id")?,
        recipient_ref: row.try_get("recipient_ref")?,
        allowed_media_ids: ids.0,
        max_print_size: row.try_get("max_print_size")?,
        personal_use_only: row.try_get("personal_use_only")?,
        issued_by: row.try_get("issued_by")?,
        issued_at: row.try_get("issued_at")?,
        revoked_at: row.try_get("revoked_at")?,
    })
}

fn row_to_publication_approval(
    row: &sqlx::postgres::PgRow,
) -> Result<PublicationApprovalRecord, ApiError> {
    let ids: Json<Vec<Uuid>> = row.try_get("media_ids")?;
    let raw_status: String = row.try_get("status")?;
    let status = PublicationApprovalStatus::parse(&raw_status)
        .unwrap_or(PublicationApprovalStatus::PendingHumanApproval);
    Ok(PublicationApprovalRecord {
        approval_id: row.try_get("approval_id")?,
        gallery_id: row.try_get("gallery_id")?,
        media_ids: ids.0,
        status,
        auto_publish: row.try_get("auto_publish")?,
        requested_by: row.try_get("requested_by")?,
        requested_at: row.try_get("requested_at")?,
        decided_by: row.try_get("decided_by")?,
        decided_at: row.try_get("decided_at")?,
        human_decision_note: row.try_get("human_decision_note")?,
        explicit_human_confirmation: row.try_get("explicit_human_confirmation")?,
    })
}
